import assert from "node:assert/strict";
import { cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import test, { after } from "node:test";
import {
  compareFixture,
  driver,
  execute,
  fixture,
  root,
} from "./compare-renderer-test-fixtures.mjs";
import { createScratchDirectory } from "./scratch-root.mjs";

// Tests in one file run in sequence. Keep every comparison that launches the
// real Renderer here so that they do not compete for software rendering time.

// Every native session starts with an empty private cache. On a busy host,
// compiling the shaders of a frame can take longer than these short comparisons
// last, and the Renderer finishes a started frame before it exits. Share one
// cache. The first test fills it: that test waits for each scene to be drawn and
// for a clean exit, however long they take.
const shaderCache = await createScratchDirectory("shaders.");
after(() => rm(shaderCache, { recursive: true, force: true }));

// Stand in for compilation with the native executable that verification already
// built, started through a launcher that selects the shared shader cache.
async function installNativeRendererCargo(f) {
  const launcher = path.join(f.directory, "launcher");
  await writeFile(
    `${launcher}.cpp`,
    `#include <stdlib.h>
#include <unistd.h>
int main(int, char **arguments) {
    setenv("MESA_SHADER_CACHE_DIR", ${JSON.stringify(shaderCache)}, 1);
    execv(${JSON.stringify(path.join(root, "target/debug/roonscape-renderer"))}, arguments);
    return 127;
}
`,
  );
  // Preloaded observers belong to the Renderer: a static launcher ignores them.
  await execute("c++", ["-static", "-o", launcher, `${launcher}.cpp`]);
  await writeFile(
    path.join(f.bin, "cargo"),
    `#!/usr/bin/env node
import fs from 'node:fs';
if(process.argv.includes('--version')) console.log('controlled native integration build');
else if(process.argv[2]!=='clean') {
  const release=process.env.CARGO_TARGET_DIR+'/release';
  fs.mkdirSync(release,{recursive:true});
  fs.copyFileSync(${JSON.stringify(launcher)},release+'/roonscape-renderer');
}
`,
  );
}

test(
  "native slow preparation continues drawing and discards superseded content",
  { timeout: 60000 },
  async (t) => {
    const { createNativeSession } = await import("./native-session.mjs");
    const { createServer } = await import("node:net");
    const { open } = await import("node:fs/promises");
    const { constants } = await import("node:fs");
    const { waitFor, waitForProcessExit } =
      await import("./process-harness.mjs");
    const f = await fixture(t);
    const fifo = path.join(f.directory, "slow.png");
    const png = path.join(f.directory, "pixels.png");
    await execute("ffmpeg", [
      "-v",
      "error",
      "-i",
      path.join(root, "src/shared/fixtures/artwork/light.jpg"),
      "-vf",
      "scale=32:32",
      png,
    ]);
    await execute("mkfifo", [fifo]);
    const writer = await open(fifo, constants.O_RDWR);
    const session = await createNativeSession({ width: 1280, height: 720 });
    const evidence = path.join(f.directory, "native.jsonl");
    let connection, control;
    const server = createServer((socket) => {
      connection = socket;
      socket.on("error", () => {});
    });
    const controls = createServer((socket) => {
      control = socket;
      socket.on("error", () => {});
    });
    const socketPath = path.join(session.runtimeDirectory, "snapshots.sock");
    const controlPath = path.join(session.runtimeDirectory, "content.sock");
    await new Promise((resolve) => server.listen(socketPath, resolve));
    await new Promise((resolve) => controls.listen(controlPath, resolve));
    let released = false;
    t.after(async () => {
      if (!released) await writer.close();
      connection?.destroy();
      control?.destroy();
      await session.close();
      await Promise.all([
        new Promise((resolve) => server.close(resolve)),
        new Promise((resolve) => controls.close(resolve)),
      ]);
    });
    const renderer = session.startProcess(
      path.join(root, "target/debug/roonscape-renderer"),
      ["--config", session.configurationPath],
      {
        ROONSCAPE_SOCKET: socketPath,
        ROONSCAPE_CONTENT_EVIDENCE: evidence,
        ROONSCAPE_CONTENT_EVIDENCE_CONTROL: controlPath,
        ROONSCAPE_CAPTURE_VIEWPORT: "1280x720",
        MESA_SHADER_CACHE_DISABLE: "false",
        MESA_SHADER_CACHE_DIR: shaderCache,
      },
    );
    await renderer.spawned;
    const observe = async (predicate) =>
      waitFor(
        async () => {
          const rows = (await readFile(evidence, "utf8"))
            .trim()
            .split("\n")
            .filter(Boolean)
            .map((line) => JSON.parse(line));
          const result = predicate(rows);
          assert.ok(result, "waiting for native observation");
          return result;
        },
        renderer,
        "native content observations",
        { timeoutMilliseconds: 15000 },
      );
    await waitFor(
      () => assert.ok(connection && control),
      renderer,
      "native connections",
      { timeoutMilliseconds: 30_000 },
    );
    const snapshot = JSON.parse(
      await readFile(
        path.join(root, "src/shared/fixtures/playing.json"),
        "utf8",
      ),
    );
    snapshot.artwork.path = path.join(root, snapshot.artwork.path);
    snapshot.revision = 1;
    snapshot.timing.position.sampledAt = new Date().toISOString();
    connection.write(JSON.stringify(snapshot) + "\n");
    await observe((rows) =>
      rows.find(
        (row) =>
          row.event === "native-draw" &&
          row.revision === 1 &&
          row.drawing.ready,
      ),
    );
    snapshot.revision = 2;
    snapshot.artwork = { path: fifo, revision: 2 };
    snapshot.nowPlaying.title = "Slow incoming content";
    connection.write(JSON.stringify(snapshot) + "\n");
    const blocked = await observe((rows) =>
      rows.find((row) => row.event === "artwork-started" && row.path === fifo),
    );
    const waiting = await observe((rows) => {
      const draws = rows.filter(
        (row) =>
          row.event === "native-draw" &&
          row.observedMicros >= blocked.observedMicros &&
          !row.drawing.ready,
      );
      return (
        new Set(
          draws.map((row) => row.drawing.progress).filter(Number.isFinite),
        ).size >= 2 && draws
      );
    });
    assert.ok(waiting.every((draw) => draw.drawing.artwork.length > 0));
    snapshot.revision = 3;
    snapshot.artwork = {
      path: path.join(root, "src/shared/fixtures/artwork/dark-teal.jpg"),
      revision: 3,
    };
    snapshot.nowPlaying.title = "Current replacement";
    connection.write(JSON.stringify(snapshot) + "\n");
    await observe((rows) =>
      rows.find(
        (row) => row.event === "preparation-requested" && row.revision === 3,
      ),
    );
    await writer.writeFile(await readFile(png));
    await writer.close();
    released = true;
    await observe((rows) =>
      rows.find(
        (row) =>
          row.event === "native-draw" &&
          row.revision === 3 &&
          row.drawing.ready,
      ),
    );
    const original = await observe((rows) =>
      rows.find(
        (row) => row.event === "preparation-completed" && row.revision === 1,
      ),
    );
    for (let revision = 4; revision <= 9; revision++) {
      const replacement = path.join(f.directory, `replacement-${revision}.png`);
      await cp(png, replacement);
      snapshot.revision = revision;
      snapshot.artwork = { path: replacement, revision };
      snapshot.nowPlaying.title = `Replacement ${revision}`;
      connection.write(JSON.stringify(snapshot) + "\n");
      await observe((rows) =>
        rows.find(
          (row) =>
            row.event === "native-draw" &&
            row.revision === revision &&
            row.drawing.ready,
        ),
      );
    }
    await observe((rows) =>
      rows.find(
        (row) =>
          row.event === "resource-released" &&
          row.resource === original.artworkResource,
      ),
    );
    control.write("F");
    const [code] = await waitForProcessExit(renderer, {
      timeoutMilliseconds: 15000,
    });
    assert.equal(code, 0, renderer.capturedStandardError);
    const rows = (await readFile(evidence, "utf8"))
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
    const stale = rows.find(
      (row) => row.event === "preparation-requested" && row.revision === 2,
    ).token;
    assert.ok(
      rows.some(
        (row) => row.event === "preparation-superseded" && row.token === stale,
      ),
    );
    assert.ok(
      !rows.some(
        (row) => row.event === "native-draw" && row.preparedToken === stale,
      ),
    );
    const retained = new Set();
    for (const row of rows) {
      if (row.event === "resource-created") retained.add(row.resource);
      if (row.event === "resource-released") retained.delete(row.resource);
    }
    assert.equal(retained.size, 0);
    assert.equal(rows.at(-1).complete, true);
  },
);

test("real Renderer consumes synthetic workloads while resources reach reports", async (t) => {
  const f = await fixture(t);
  // Control only compilation in this small integration exercise: normal verification
  // already built this native executable. Full comparisons independently build release.
  await installNativeRendererCargo(f);
  for (const name of ["Xvfb", "xwininfo", "python3"])
    await rm(path.join(f.bin, name));
  await mkdir(path.join(f.source, "src/renderer/src"), { recursive: true });
  await cp(
    path.join(root, "src/renderer/src/content_evidence.rs"),
    path.join(f.source, "src/renderer/src/content_evidence.rs"),
  );
  const { report, outcome } = await compareFixture(
    f,
    ["--measurement-seconds", "3"],
    "fresh-content",
  );
  assert.equal(report.status, "complete", outcome.stderr);
  assert.ok(
    report.runs
      .filter((run) => run.kind === "resources")
      .every((run) => run.metrics.peakRssBytes > 0),
  );
  assert.ok(
    report.runs
      .filter((run) => run.kind === "resources")
      .every((run) => run.publications.length >= 3),
  );
  const diagnostic = report.runs.find(
    (run) => run.side === "candidate" && run.kind === "content",
  );
  assert.equal(diagnostic.content.status, "complete");
  assert.ok(
    diagnostic.content.publications.some(
      (publication) =>
        ["ready", "delayed"].includes(publication.outcome) && publication.fresh,
    ),
    JSON.stringify(diagnostic.content.publications),
  );
});

test("real native diagnostic recorder connects content and scene evidence without claiming headless delivery", async (t) => {
  const { createNativeSession } = await import("./native-session.mjs");
  const owner = await createNativeSession({ width: 1280, height: 720 });
  t.after(() => owner.close());
  const f = await fixture(t);
  await mkdir(path.join(f.source, "src/renderer/src"), { recursive: true });
  await cp(
    path.join(root, "src/renderer/src/content_evidence.rs"),
    path.join(f.source, "src/renderer/src/content_evidence.rs"),
  );
  await installNativeRendererCargo(f);
  for (const name of ["Xvfb", "xwininfo", "python3"])
    await rm(path.join(f.bin, name));
  const { stdout: compilerPath } = await execute("sh", [
    "-c",
    "command -v c++",
  ]);
  // Substitute only the capability probe: Xvfb is deliberately NOT a physical
  // display. The real collector/Renderer must still refuse physical claims.
  const probe =
    '#!/bin/sh\necho \'{"supported":true,"width":1280,"height":720,"refreshMillihertz":60000,"compositor":false}\'\n';
  await writeFile(
    path.join(f.bin, "c++"),
    `#!/usr/bin/env node
import fs from 'node:fs';import {spawnSync} from 'node:child_process';
if(process.argv.some(arg=>arg.endsWith('presentation-probe.cpp'))) fs.writeFileSync(process.argv[process.argv.indexOf('-o')+1],${JSON.stringify(probe)},{mode:0o755});
else {const child=spawnSync(${JSON.stringify(compilerPath.trim())},process.argv.slice(2),{stdio:'inherit',env:{...process.env,PATH:${JSON.stringify(process.env.PATH)}}});process.exit(child.status??1);}
`,
    { mode: 0o755 },
  );
  const output = path.join(f.directory, "native-physical");
  const outcome = await execute(
    process.execPath,
    [
      ...driver("accept-presentation.mjs"),
      "--display",
      owner.environment.DISPLAY,
      "--physical-output",
      "EXAMPLE-1",
      "--baseline",
      `worktree:${f.source}`,
      "--candidate",
      `worktree:${f.source}`,
      "--profile",
      "smoke",
      // The first native frame can take over a second on a busy host. Leave time
      // for it: the recorder draws nothing once measurement and drain end.
      "--measurement-seconds",
      "3",
      "--workloads",
      "fresh-content",
      "--output",
      output,
    ],
    { env: f.env },
  ).catch((error) => error);
  assert.equal(outcome.code, 4, outcome.stderr);
  const report = JSON.parse(
    await readFile(path.join(output, "report.json"), "utf8"),
  );
  const observed = report.runs.find((run) => run.kind === "physical");
  assert.equal(observed.physical.status, "unavailable");
  assert.equal(observed.physical.cadence, null);
  assert.ok(observed.content.publications.some((p) => p.frame !== null));
  const animation = (
    await readFile(path.join(output, observed.animationEvidence), "utf8")
  )
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
  assert.equal(animation.at(-1).complete, true);
  assert.ok(animation.some((row) => row.event === "after-paint"));
  for (const run of report.runs) {
    assert.equal(run.process.ownsDisplay, false);
    await assert.rejects(
      readFile(path.join(run.process.sessionDirectory, "display.json")),
      { code: "ENOENT" },
    );
    assert.throws(() => process.kill(run.process.pid, 0), { code: "ESRCH" });
  }
  const { stdout } = await execute("xwininfo", ["-root"], {
    env: owner.environment,
  });
  assert.match(stdout, /Width: 1280/);
});
