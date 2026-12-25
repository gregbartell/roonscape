import { readdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { createScratchDirectory } from "./scratch-root.mjs";

import { chmod, stat } from "node:fs/promises";
import {
  startMonitoredProcess,
  stopProcess,
  waitFor,
  waitForProcessExit,
} from "./process-harness.mjs";

import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { describe, test } from "node:test";

const execute = promisify(execFile);
const cli = new URL("./screenshot-review.mjs", import.meta.url).pathname;

async function reviewDirectory(context) {
  const directory = await createScratchDirectory("task.review-test.");
  context.after(() => rm(directory, { recursive: true, force: true }));
  return directory;
}

async function capture(context, scope, extra = [], environment = process.env) {
  const review = await reviewDirectory(context);
  let result;
  try {
    result = await execute(
      process.execPath,
      [cli, "--output", review, "--scope", scope, ...extra],
      { env: environment },
    );
  } catch (error) {
    result = error;
  }
  const directory = result.stdout?.match(/Presentation review: (.+)/)?.[1];
  assert.ok(directory, result.stderr);
  const report = JSON.parse(
    await readFile(path.join(directory, "captures.json"), "utf8"),
  );
  return { review, directory, report, result };
}

async function failingCaptureEnvironment(context, mode) {
  const directory = await reviewDirectory(context);
  const executable = path.join(directory, "scrot");
  await writeFile(
    executable,
    `#!${process.execPath}
const fs = require('node:fs');
const marker = ${JSON.stringify(path.join(directory, "called"))};
if (!fs.existsSync(marker)) {
  fs.writeFileSync(marker, '1');
  require('node:child_process').execFileSync('/usr/bin/scrot', process.argv.slice(2));
} else {
  fs.writeFileSync(${JSON.stringify(path.join(directory, "waiting"))}, String(process.pid));
  ${mode === "fail" ? "console.error('deliberate second capture failure'); process.exitCode = 7;" : "setInterval(() => {}, 1000);"}
}
`,
  );
  await chmod(executable, 0o755);
  return {
    directory,
    environment: { ...process.env, PATH: `${directory}:${process.env.PATH}` },
  };
}

// Every review writes to its own directory and starts its own native session.
describe("screenshot review", { concurrency: 4 }, () => {
  test("review lists maintained focused, complete, and CI fallback coverage", async () => {
    const { stdout } = await execute(process.execPath, [cli, "--list"]);
    const scopes = JSON.parse(stdout);
    assert.equal(scopes.focused.viewports.length, 7);
    assert.ok(scopes.focused.scenarios.includes("paused"));
    assert.ok(scopes.complete.requested > scopes.focused.scenarios.length * 7);
    assert.equal(scopes["ci-fallback"].requested, 4);
    assert.equal(scopes["ci-fallback"].typography, "packaged fallback only");
  });

  test("focused captures run independently and publish all requested PNGs", async (context) => {
    const { directory, report, result } = await capture(context, "focused", [
      "--scenario",
      "idle",
    ]);
    assert.equal(result.code, undefined, report.error ?? result.stderr);
    assert.equal(report.outcome, "complete");
    assert.equal(report.requested.length, 7);
    assert.equal(report.completed.length, 7);
    for (const filename of report.completed)
      assert.ok((await readFile(path.join(directory, filename))).length > 1000);
    assert.deepEqual(
      (await readdir(directory))
        .filter((name) => !name.endsWith(".png"))
        .sort(),
      ["capture.log", "captures.json"],
    );
  });

  test("CI scope forces packaged fonts and publishes four captures", async (context) => {
    const fonts = new URL("../src/renderer/assets/fonts/", import.meta.url);
    const before = await readdir(fonts);
    const { report, result } = await capture(context, "ci-fallback");
    assert.deepEqual(
      await readdir(fonts),
      before,
      "source fonts remain untouched",
    );
    assert.equal(result.code, undefined, report.error ?? result.stderr);
    assert.equal(report.requested.length, 4);
    assert.equal(report.completed.length, 4);
    assert.equal(report.typography, "packaged fallback only");
    assert.ok(
      report.requested.every((capture) => capture.typography === "fallback"),
    );
  });

  test("complete scope fails explicitly without required fonts and retains requested coverage", async (context) => {
    const directory = await reviewDirectory(context);
    const config = path.join(directory, "fonts.conf");
    await writeFile(config, '<?xml version="1.0"?><fontconfig></fontconfig>');
    const { report, result } = await capture(context, "complete", [], {
      ...process.env,
      FONTCONFIG_FILE: config,
      FONTCONFIG_PATH: directory,
    });
    assert.equal(result.code, 1);
    assert.match(
      report.error,
      /Complete profile requires host fonts: Sitka Display/,
    );
    assert.equal(report.outcome, "failed");
    assert.ok(report.requested.length > 200);
    assert.equal(report.completed.length, 0);
  });

  test("partial publication leaves the first image and failure diagnostics", async (context) => {
    const { environment } = await failingCaptureEnvironment(context, "fail");
    const { directory, report, result } = await capture(
      context,
      "ci-fallback",
      [],
      environment,
    );
    assert.equal(result.code, 1);
    assert.equal(report.outcome, "failed");
    assert.equal(report.requested.length, 4);
    assert.equal(report.completed.length, 1);
    assert.match(result.stderr, /deliberate second capture failure/);
    await stat(path.join(directory, report.completed[0]));
    assert.match(
      await readFile(path.join(directory, "capture.log"), "utf8"),
      /deliberate second capture failure/,
    );
  });

  test("cancelled review preserves partial images beside a concurrent successful review", async (context) => {
    const review = await reviewDirectory(context);
    const { environment, directory: fixture } = await failingCaptureEnvironment(
      context,
      "wait",
    );
    const args = [cli, "--output", review, "--scope", "ci-fallback"];
    const child = startMonitoredProcess(process.execPath, args, {
      environment,
    });
    context.after(() => stopProcess(child));
    await child.spawned;
    const neighbor = execute(process.execPath, args);
    // Attach a rejection handler immediately while waiting for the blocked capture.
    const neighborResult = neighbor.then(
      (result) => result,
      (error) => error,
    );
    await waitFor(
      () => readFile(path.join(fixture, "waiting"), "utf8"),
      child,
      "second native capture",
      // Startup and the first PNG encoding precede the cancellation target.
      { timeoutMilliseconds: 60_000 },
    );
    child.kill("SIGTERM");
    assert.equal(
      (await waitForProcessExit(child, { timeoutMilliseconds: 10000 }))[0],
      130,
    );
    const cancelled = child.capturedStandardOutput.match(
      /Presentation review: (.+)/,
    )[1];
    const report = JSON.parse(
      await readFile(path.join(cancelled, "captures.json"), "utf8"),
    );
    assert.equal(report.outcome, "cancelled");
    assert.equal(report.completed.length, 1);
    await stat(path.join(cancelled, report.completed[0]));
    const successful = await neighborResult;
    assert.equal(successful.code, undefined, successful.stderr);
    const completed = successful.stdout.match(/Presentation review: (.+)/)[1];
    assert.notEqual(cancelled, completed);
    assert.equal(
      JSON.parse(await readFile(path.join(completed, "captures.json"), "utf8"))
        .completed.length,
      4,
    );
  });
});
