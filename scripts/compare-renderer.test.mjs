import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdir, readFile, rm, utimes, writeFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import {
  compareFixture,
  driver,
  execute,
  fixture,
} from "./compare-renderer-test-fixtures.mjs";
import { createScratchDirectory } from "./scratch-root.mjs";

test("comparison requires explicit baseline and candidate selections", () => {
  const result = spawnSync(process.execPath, ["scripts/compare-renderer.mjs"], {
    encoding: "utf8",
  });
  assert.equal(result.status, 2);
  assert.match(result.stderr, /--baseline and --candidate are required/);
});

test("compare-renderer prints usage and build source hint on --help", async () => {
  const { stdout } = await execute(process.execPath, [
    ...driver("compare-renderer.mjs"),
    "--help",
  ]);
  assert.match(stdout, /build:PATH/);
  assert.match(stdout, /Workloads:/);
});

test("compares isolated optimized sources and preserves a dirty candidate", async (t) => {
  const f = await fixture(t);
  await writeFile(path.join(f.source, "uncommitted.txt"), "candidate change");
  const output = path.join(f.directory, "evidence");
  await execute(
    process.execPath,
    [
      ...driver("compare-renderer.mjs"),
      "--baseline",
      "ref:HEAD",
      "--candidate",
      `worktree:${f.source}`,
      "--profile",
      "smoke",
      "--workloads",
      "progress",
      "--output",
      output,
    ],
    { cwd: f.source, env: f.env },
  );
  const report = JSON.parse(
    await readFile(path.join(output, "report.json"), "utf8"),
  );
  assert.equal(report.status, "complete");
  assert.equal(report.sources.baseline.dirty, false);
  assert.equal(report.sources.candidate.dirty, true);
  assert.notEqual(
    report.sources.baseline.contentDigest,
    report.sources.candidate.contentDigest,
  );
  assert.deepEqual(
    report.runs.map((r) => r.side),
    ["baseline", "candidate"],
  );
  assert.deepEqual(report.selectedCoverage, ["progress"]);
  assert.ok(report.omittedCoverage.includes("lyrics"));
  assert.ok(report.runs.every((r) => r.samples.length >= 2));
  assert.ok(report.summaries.progress.cpuSeconds.baseline.mean > 0);
  assert.equal(
    await readFile(path.join(f.source, "uncommitted.txt"), "utf8"),
    "candidate change",
  );
});

test("alternates sequential repeats with identical schedules and descriptive memory growth", async (t) => {
  const f = await fixture(t);
  const { report } = await compareFixture(f, ["--repeats", "3"]);
  assert.equal(report.status, "complete");
  assert.deepEqual(
    report.runs.map((run) => run.side),
    ["baseline", "candidate", "candidate", "baseline", "baseline", "candidate"],
  );
  assert.ok(report.runs.every((run) => run.metrics.rssChangeBytes > 0));
  assert.ok(report.runs.every((run) => run.metrics.intervalsMs.length > 0));
  assert.ok(
    report.runs.every(
      (run) =>
        run.publications.filter((p) => p.phase === "measurement").length === 1,
    ),
  );
  assert.equal(report.summaries.progress.peakRssBytes.baseline.n, 3);
  assert.ok(
    Number.isFinite(
      report.summaries.progress.cpuSeconds.baseline.standardDeviation,
    ),
  );
});

test("retains unavailable samples and marks evidence invalid", async (t) => {
  const f = await fixture(t);
  await writeFile(
    path.join(f.bin, "python3"),
    "#!/usr/bin/env node\nlet n=0; setInterval(()=>console.log(JSON.stringify({elapsedMs:n++*50,cpuSeconds:null,rssBytes:null})),50);\n",
  );
  const { report, outcome } = await compareFixture(f);
  assert.equal(outcome.code, 2);
  assert.equal(report.status, "invalid-evidence");
  assert.ok(report.runs[0].samples.length > 1);
  assert.equal(report.summaries.progress.cpuSeconds.baseline.mean, null);
});

test("zero baselines have no relative delta and increases remain advisory", async (t) => {
  const f = await fixture(t);
  await writeFile(
    path.join(f.bin, "python3"),
    `#!/usr/bin/env node\nimport fs from 'node:fs'; const candidate=fs.readFileSync('/proc/'+process.argv[3]+'/cmdline','utf8').includes('/candidate/'); let n=0; setInterval(()=>console.log(JSON.stringify({elapsedMs:n*50,cpuSeconds:candidate?n++*0.1:n++*0,rssBytes:candidate?2000:1000})),50);\n`,
  );
  const { report } = await compareFixture(f);
  assert.equal(report.status, "complete");
  assert.equal(report.summaries.progress.cpuSeconds.baseline.mean, 0);
  assert.equal(report.summaries.progress.cpuSeconds.relativeDeltaPercent, null);
  assert.ok(report.summaries.progress.cpuSeconds.absoluteDelta > 0);
  assert.equal(
    report.summaries.progress.peakRssBytes.relativeDeltaPercent,
    100,
  );
});

test("late publications invalidate evidence", async (t) => {
  const f = await fixture(t);
  const stall = path.join(f.directory, "stall.mjs");
  // Each delivery blocks the driver past the next publication, due in 100 ms.
  await writeFile(
    stall,
    `import { Socket } from "node:net";
const write = Socket.prototype.write;
Socket.prototype.write = function (...arguments_) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200);
  return write.apply(this, arguments_);
};\n`,
  );
  const { report, outcome } = await compareFixture(f, [], "fresh-content", [
    "--import",
    stall,
    ...driver("compare-renderer.mjs"),
  ]);
  assert.equal(outcome.code, 2, outcome.stderr);
  assert.equal(report.status, "invalid-evidence");
  assert.match(report.error, /missed its 50 ms delivery tolerance/);
});

test("prerequisite failure preserves a partial report without starting measurements", async (t) => {
  const f = await fixture(t);
  await writeFile(path.join(f.bin, "cargo"), "#!/bin/sh\nexit 7\n");
  const { report, outcome } = await compareFixture(f);
  assert.equal(outcome.code, 1);
  assert.equal(report.status, "execution-failed");
  assert.deepEqual(report.runs, []);
});

test("prepared builds are digest checked and can be reused without compiling", async (t) => {
  const f = await fixture(t);
  const first = await compareFixture(f);
  assert.equal(first.report.status, "complete");
  await writeFile(
    path.join(f.bin, "cargo"),
    '#!/bin/sh\nif [ "$1" = "--version" ]; then echo controlled; else exit 9; fi\n',
  );
  const output = path.join(f.directory, "reused");
  const args = [
    ...driver("compare-renderer.mjs"),
    "--baseline",
    `build:${first.output}/baseline`,
    "--candidate",
    `build:${first.output}/candidate`,
    "--profile",
    "smoke",
    "--workloads",
    "progress",
    "--output",
    output,
  ];
  await execute(process.execPath, args, { env: f.env });
  const report = JSON.parse(
    await readFile(path.join(output, "report.json"), "utf8"),
  );
  assert.equal(report.status, "complete");
  assert.equal(
    report.sources.baseline.build.binaryDigest,
    first.report.sources.baseline.build.binaryDigest,
  );
  await writeFile(
    path.join(first.output, "baseline/target/release/roonscape-renderer"),
    "tampered",
  );
  args[args.length - 1] = path.join(f.directory, "tampered");
  await assert.rejects(
    execute(process.execPath, args, { env: f.env }),
    (error) => error.code === 2,
  );
});

test("cancellation preserves samples and cleans owned processes and sockets", async (t) => {
  const { waitFor } = await import("./process-harness.mjs");
  const f = await fixture(t);
  const output = path.join(f.directory, "cancelled");
  const neighbor = spawn("sleep", ["60"]);
  t.after(() => neighbor.kill());
  const child = spawn(
    process.execPath,
    [
      ...driver("compare-renderer.mjs"),
      "--baseline",
      "ref:HEAD",
      "--candidate",
      `worktree:${f.source}`,
      "--workloads",
      "progress",
      "--warmup-seconds",
      "0.1",
      "--output",
      output,
    ],
    { cwd: f.source, env: f.env },
  );
  let interrupted = false;
  child.stdout.on("data", (chunk) => {
    if (!interrupted && chunk.toString().includes("Repeat 1")) {
      interrupted = true;
      // Startup time varies with load, so begin the wait with measurement: its
      // first snapshot follows the startup and warmup snapshots.
      void waitFor(
        async () =>
          assert.ok(
            (
              await readFile(path.join(f.directory, "snapshots.jsonl"), "utf8")
            ).split("\n").length > 3,
          ),
        child,
        "first measurement snapshot",
        { timeoutMilliseconds: 30000 },
      ).then(
        () => setTimeout(() => child.kill("SIGTERM"), 1000),
        () => child.kill("SIGTERM"),
      );
    }
  });
  let stderr = "";
  child.stderr.on("data", (chunk) => {
    stderr += chunk;
  });
  const code = await new Promise((resolve) => child.once("close", resolve));
  assert.equal(code, 130, stderr);
  const report = JSON.parse(
    await readFile(path.join(output, "report.json"), "utf8"),
  );
  assert.equal(report.status, "cancelled");
  assert.ok(report.runs[0].samples.length > 0);
  assert.equal(neighbor.exitCode, null);
  for (const line of (
    await readFile(path.join(f.directory, "processes.jsonl"), "utf8")
  )
    .trim()
    .split("\n")) {
    const process_ = JSON.parse(line);
    assert.throws(() => process.kill(process_.pid, 0), { code: "ESRCH" });
    await assert.rejects(readFile(process_.socket), { code: "ENOENT" });
    assert.equal(
      process_.shaderCache,
      undefined,
      "comparisons keep each run's shader cache private",
    );
  }
});

test("interrupted replacements keep identical elapsed-time publications on both sides", async (t) => {
  const f = await fixture(t);
  const output = path.join(f.directory, "replacements");
  await execute(
    process.execPath,
    [
      ...driver("compare-renderer.mjs"),
      "--baseline",
      "ref:HEAD",
      "--candidate",
      `worktree:${f.source}`,
      "--profile",
      "smoke",
      "--workloads",
      "replacements",
      "--measurement-seconds",
      "1.4",
      "--output",
      output,
    ],
    { cwd: f.source, env: f.env },
  );
  const report = JSON.parse(
    await readFile(path.join(output, "report.json"), "utf8"),
  );
  const schedules = report.runs.map((run) =>
    run.publications
      .filter((p) => p.phase === "measurement")
      .map((p) => p.plannedMs),
  );
  assert.deepEqual(schedules, [
    [0, 1000, 1100, 1200],
    [0, 1000, 1100, 1200],
  ]);
  assert.ok(
    report.omittedCoverage.includes("full workload cycles (short measurement)"),
  );
});

test("decreases remain descriptive and single repeats have no variation estimate", async (t) => {
  const f = await fixture(t);
  await writeFile(
    path.join(f.bin, "python3"),
    `#!/usr/bin/env node\nimport fs from 'node:fs'; const candidate=fs.readFileSync('/proc/'+process.argv[3]+'/cmdline','utf8').includes('/candidate/'); let n=0; setInterval(()=>console.log(JSON.stringify({elapsedMs:n*50,cpuSeconds:n++*(candidate?0.01:0.02),rssBytes:candidate?1000:2000})),50);\n`,
  );
  const { report } = await compareFixture(f);
  assert.equal(report.status, "complete");
  assert.equal(
    report.summaries.progress.peakRssBytes.relativeDeltaPercent,
    -50,
  );
  assert.equal(
    report.summaries.progress.peakRssBytes.baseline.standardDeviation,
    null,
  );
  assert.ok(report.summaries.progress.cpuSeconds.absoluteDelta < 0);
});

test("incompatible source contracts are rejected before measurement", async (t) => {
  const f = await fixture(t);
  await writeFile(
    path.join(f.source, "src/shared/schema/playback-snapshot.schema.json"),
    "{}",
  );
  const { report, outcome } = await compareFixture(f);
  assert.equal(outcome.code, 2);
  assert.equal(report.status, "invalid-evidence");
  assert.deepEqual(report.runs, []);
  assert.match(report.error, /incompatible candidate playback-snapshot schema/);
});

test(
  "failed evidence publication still closes the native session",
  { timeout: 15000 },
  async (t) => {
    const f = await fixture(t);
    const output = path.join(f.directory, "write-failure");
    const child = spawn(
      process.execPath,
      [
        ...driver("compare-renderer.mjs"),
        "--baseline",
        "ref:HEAD",
        "--candidate",
        `worktree:${f.source}`,
        "--profile",
        "smoke",
        "--workloads",
        "progress",
        "--output",
        output,
      ],
      { cwd: f.source, env: f.env },
    );
    t.after(() => child.kill());
    let obstructed;
    child.stdout.on("data", (chunk) => {
      if (!obstructed && chunk.toString().includes("Repeat 1"))
        obstructed = mkdir(path.join(output, "run-1.log"));
    });
    let stderr = "";
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    const code = await new Promise((resolve) => child.once("close", resolve));
    await obstructed;
    assert.equal(code, 1, stderr);
    const report = JSON.parse(
      await readFile(path.join(output, "report.json"), "utf8"),
    );
    assert.equal(report.status, "execution-failed");
    assert.match(report.error, /EISDIR/);
    for (const line of (
      await readFile(path.join(f.directory, "processes.jsonl"), "utf8")
    )
      .trim()
      .split("\n")) {
      const owned = JSON.parse(line);
      assert.throws(() => process.kill(owned.pid, 0), { code: "ESRCH" });
      await assert.rejects(readFile(owned.socket), { code: "ENOENT" });
    }
  },
);

test("release snapshots with old timestamps cannot reuse the other source's executable", async (t) => {
  const { buildSource } = await import("./renderer-comparison-sources.mjs");
  const scratch = await createScratchDirectory("task.");
  t.after(() => rm(scratch, { recursive: true, force: true }));
  for (const side of ["baseline", "candidate"]) {
    const source = path.join(scratch, side);
    const evidence = path.join(scratch, `${side}-evidence`);
    await mkdir(evidence);
    for (const relative of ["src/renderer/assets/fonts", "src/desktop/icons"])
      await mkdir(path.join(source, relative), { recursive: true });
    const files = {
      "Cargo.toml":
        '[package]\nname="roonscape-renderer"\nversion="0.1.0"\nedition="2021"\n',
      "Cargo.lock":
        'version = 4\n[[package]]\nname = "roonscape-renderer"\nversion = "0.1.0"\n',
      "src/main.rs": `fn main() { println!("${side}"); }\n`,
    };
    for (const [relative, content] of Object.entries(files)) {
      const file = path.join(source, relative);
      await writeFile(file, content);
      await utimes(file, 1000000000, 1000000000);
    }
    await buildSource(source, evidence, new AbortController().signal);
    const { stdout } = await execute(
      path.join(evidence, "target/release/roonscape-renderer"),
    );
    assert.equal(stdout.trim(), side);
  }
});
