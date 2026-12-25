import assert from "node:assert/strict";
import { mkdir, readFile, symlink, writeFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import {
  diagnosticFixture,
  driver,
  execute,
} from "./compare-renderer-test-fixtures.mjs";

for (const mode of [
  "physical",
  "physical-missing",
  "physical-stall",
  "physical-cancel",
])
  test(`physical command preserves ${mode} evidence, resource separation, and cleanup`, async (t) => {
    const f = await diagnosticFixture(t, mode);
    const compiler = `#!/usr/bin/env node
import fs from 'node:fs';
if(process.argv.includes('--version')) console.log('controlled physical fixture compiler');
else {
 const destination=process.argv[process.argv.indexOf('-o')+1];
 fs.writeFileSync(destination,destination.endsWith('.so')?'': '#!/bin/sh\\necho \\'{"supported":true,"root":1,"outputId":2,"crtc":3,"mode":4,"width":1280,"height":720,"refreshMillihertz":60000,"compositor":false}\\'\\n',{mode:0o755});
}
`;
    await writeFile(path.join(f.bin, "c++"), compiler, { mode: 0o755 });
    const output = path.join(f.directory, "physical-output");
    const operation = execute(
      process.execPath,
      [
        ...driver("accept-presentation.mjs"),
        "--display",
        ":98765",
        "--physical-output",
        "EXAMPLE-1",
        "--baseline",
        `worktree:${f.source}`,
        "--candidate",
        `worktree:${f.source}`,
        "--profile",
        "smoke",
        "--workloads",
        "fresh-content",
        ...(mode === "physical-stall" ? ["--max-missed-refreshes", "0"] : []),
        ...(mode === "physical-cancel" ? ["--measurement-seconds", "2"] : []),
        "--output",
        output,
      ],
      { env: f.env },
    );
    if (mode === "physical-cancel") {
      const { waitFor } = await import("./process-harness.mjs");
      let requested = false;
      operation.child.stdout.on("data", (chunk) => {
        if (requested || !chunk.toString().includes("Physical repeat")) return;
        requested = true;
        void waitFor(
          async () =>
            assert.ok(
              (await readFile(path.join(output, "content-3.jsonl"))).length > 0,
            ),
          operation.child,
          "partial diagnostic evidence",
          { timeoutMilliseconds: 30_000 },
        ).then(
          () => operation.child.kill("SIGTERM"),
          () => operation.child.kill("SIGTERM"),
        );
      });
    }
    const outcome = await operation
      .then((result) => ({ ...result, code: 0 }))
      .catch((error) => error);
    assert.equal(
      outcome.code,
      mode === "physical"
        ? 0
        : mode === "physical-stall"
          ? 3
          : mode === "physical-cancel"
            ? 130
            : 2,
      outcome.stderr,
    );
    const report = JSON.parse(
      await readFile(path.join(output, "report.json"), "utf8"),
    );
    assert.equal(report.executionMode, "physical-display");
    assert.equal(report.summaries["fresh-content"].cpuSeconds.baseline.n, 1);
    assert.equal(
      report.runs.filter((run) => run.kind === "resources").length,
      2,
    );
    assert.ok(report.runs.some((run) => run.kind === "physical"));
    const observed = report.runs.find((run) => run.kind === "physical");
    if (mode === "physical") {
      assert.equal(report.status, "complete");
      assert.ok(
        observed.physical.publications.some(
          (p) => p.outcome === "presented" && p.publicationToPresentedMs > 0,
        ),
      );
      assert.equal(report.physicalSummaries["fresh-content"].baseline.n, 1);
      assert.equal(report.instrumentationOverhead.length, 2);
      // A display host can run retained builds without source-build tools or Xvfb.
      const runtimeBin = path.join(f.directory, "runtime-bin");
      await mkdir(runtimeBin);
      for (const name of ["node", "sh", "sleep", "dbus-daemon", "fc-list"])
        await symlink(
          name === "node"
            ? process.execPath
            : (await execute("which", [name])).stdout.trim(),
          path.join(runtimeBin, name),
        );
      for (const name of ["c++", "xwininfo", "python3"])
        await symlink(path.join(f.bin, name), path.join(runtimeBin, name));
      const retainedOutput = path.join(f.directory, "physical-retained-output");
      await execute(
        process.execPath,
        [
          ...driver("accept-presentation.mjs"),
          "--display",
          ":98765",
          "--physical-output",
          "EXAMPLE-1",
          "--baseline",
          `build:${output}/baseline`,
          "--candidate",
          `build:${output}/candidate`,
          "--profile",
          "smoke",
          "--workloads",
          "fresh-content",
          "--output",
          retainedOutput,
        ],
        { env: { ...f.env, PATH: runtimeBin } },
      );
      const retained = JSON.parse(
        await readFile(path.join(retainedOutput, "report.json"), "utf8"),
      );
      assert.equal(retained.conditions.qt, null);
      assert.match(retained.conditions.qtVersionSource, /unavailable/);
      assert.equal(retained.conditions.executables.qmake6, undefined);
      assert.equal(retained.status, "complete");
      assert.equal(retained.conditions.executables.cargo, undefined);
      assert.equal(retained.conditions.executables.Xvfb, undefined);
    } else if (mode === "physical-cancel") {
      assert.equal(report.status, "cancelled");
      assert.equal(observed.status, "cancelled");
      assert.throws(() => process.kill(observed.process.pid, 0), {
        code: "ESRCH",
      });
      await assert.rejects(
        readFile(path.join(observed.process.sessionDirectory, "display.json")),
        { code: "ENOENT" },
      );
    } else if (mode === "physical-stall") {
      assert.equal(report.status, "behavior-failed");
      assert.equal(observed.physical.status, "complete");
      assert.equal(observed.physical.contract.status, "failed");
      assert.ok(observed.physical.cadence.missedPresentations > 0);
    } else {
      assert.equal(report.status, "invalid-evidence");
      assert.equal(observed.physical.cadence, null);
    }
    const markdown = await readFile(path.join(output, "report.md"), "utf8");
    assert.match(markdown, /not optical verification/);
    assert.match(markdown, /Instrumented CPU seconds/);
    assert.ok(markdown.split("\n").length < 200, "human report stays concise");
    assert.match(markdown, /\[JSON report\]\(report.json\)/);
    for (const run of report.runs) {
      if (run.evidence)
        assert.ok((await readFile(path.join(output, run.evidence))).length > 0);
    }
  });
