import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import {
  chmod,
  copyFile,
  mkdir,
  readFile,
  readdir,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import os from "node:os";
import test from "node:test";
import { promisify } from "node:util";

import { createScratchDirectory } from "./scratch-root.mjs";
import { shaderCacheDirectory } from "./shader-cache.mjs";
import { createNativeSession } from "./native-session.mjs";
import {
  startMonitoredProcess,
  stopProcess,
  waitFor,
  waitForProcessExit,
} from "./process-harness.mjs";

const execute = promisify(execFile);

test("verification suites name exactly the script test files that exist", async () => {
  const { scripts } = JSON.parse(
    await readFile(new URL("../package.json", import.meta.url), "utf8"),
  );
  const named = new Set(
    ["test:node:built", "test:design"].flatMap((suite) =>
      scripts[suite]
        .split(" ")
        .filter((argument) => argument.startsWith("scripts/")),
    ),
  );
  const existing = (await readdir(new URL(".", import.meta.url)))
    .filter((name) => name.endsWith(".test.mjs"))
    .map((name) => `scripts/${name}`);
  assert.deepEqual([...named].sort(), existing.sort());
});

for (const explicitCaches of [false, true]) {
  test(`focused native commands preserve ${explicitCaches ? "explicit" : "default"} caches across private HOME`, async (context) => {
    const fixture = await worktree(context);
    const probe = path.join(fixture.directory, "probe.mjs");
    const observation = path.join(fixture.directory, "observation.json");
    await writeFile(
      probe,
      `
import { writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
const names = [
  'HOME', 'CARGO_HOME', 'RUSTUP_HOME', 'npm_config_cache',
  'CARGO_TARGET_DIR', 'CARGO_BUILD_TARGET_DIR', 'CARGO_BUILD_BUILD_DIR',
  'RUSTUP_AUTO_INSTALL', 'MESA_SHADER_CACHE_DIR', 'XDG_CACHE_HOME', 'DISPLAY', 'DBUS_SESSION_BUS_ADDRESS',
];
writeFileSync(process.argv[2], JSON.stringify({
  environment: Object.fromEntries(names.map(name => [name, process.env[name]])),
  arguments: process.argv.slice(3),
  geometry: execFileSync('xwininfo', ['-root'], { encoding: 'utf8' }),
}));
console.log('focused stdout');
console.error('focused stderr');
`,
    );
    const environment = {
      ...fixture.environment,
      CARGO_TARGET_DIR: path.join(fixture.directory, "unwanted-build-output"),
      MESA_SHADER_CACHE_DIR: path.join(fixture.directory, "unwanted-shaders"),
    };
    const expectedCaches = {};
    for (const [name, suffix] of [
      ["CARGO_HOME", ".cargo"],
      ["RUSTUP_HOME", ".rustup"],
      ["npm_config_cache", ".npm"],
    ]) {
      expectedCaches[name] = explicitCaches
        ? path.join(fixture.directory, suffix)
        : path.join(os.homedir(), suffix);
      if (explicitCaches) environment[name] = expectedCaches[name];
      else delete environment[name];
    }
    const literalArguments = ["two words", "$HOME", "--literal"];
    const { stdout, stderr } = await execute(
      process.execPath,
      [
        path.join(fixture.directory, "scripts/test-native.mjs"),
        process.execPath,
        probe,
        observation,
        ...literalArguments,
      ],
      { env: environment },
    );
    const observed = JSON.parse(await readFile(observation, "utf8"));
    assert.notEqual(observed.environment.HOME, os.homedir());
    for (const [name, value] of Object.entries(expectedCaches))
      assert.equal(observed.environment[name], value);
    for (const name of [
      "CARGO_TARGET_DIR",
      "CARGO_BUILD_TARGET_DIR",
      "CARGO_BUILD_BUILD_DIR",
    ])
      assert.equal(
        observed.environment[name],
        path.join(fixture.directory, "target"),
      );
    assert.equal(observed.environment.RUSTUP_AUTO_INSTALL, "0");
    assert.equal(
      observed.environment.MESA_SHADER_CACHE_DIR,
      shaderCacheDirectory(fixture.directory),
    );
    assert.ok(
      (await stat(observed.environment.MESA_SHADER_CACHE_DIR)).isDirectory(),
    );
    await assert.rejects(stat(observed.environment.XDG_CACHE_HOME), {
      code: "ENOENT",
    });
    assert.match(observed.environment.DISPLAY, /^:\d+$/);
    assert.match(observed.environment.DBUS_SESSION_BUS_ADDRESS, /^unix:/);
    assert.match(observed.geometry, /Width: 1600/);
    assert.match(observed.geometry, /Height: 900/);
    assert.deepEqual(observed.arguments, literalArguments);
    assert.match(stdout, /focused stdout/);
    assert.match(stderr, /focused stderr/);
    assert.doesNotMatch(stdout, /command output: run check/);
    const review = stdout.match(/Review directory: (.+)/)?.[1];
    assert.ok(review, stdout);
    context.after(() => rm(review, { recursive: true, force: true }));
    await assert.rejects(stat(review), { code: "ENOENT" });
    await assert.rejects(stat(observed.environment.HOME), { code: "ENOENT" });
  });
}

test("a focused native command failure retains its arguments, output, and exit status", async (context) => {
  const fixture = await worktree(context);
  let failure;
  const arguments_ = [
    "--eval",
    'console.log("focused output"); console.error("focused failure"); process.exitCode = 7;',
  ];
  try {
    await execute(
      process.execPath,
      [
        path.join(fixture.directory, "scripts/test-native.mjs"),
        process.execPath,
        ...arguments_,
      ],
      { env: fixture.environment },
    );
  } catch (error) {
    failure = error;
  }
  assert.equal(failure?.code, 1);
  const review = failure.stdout.match(/Review directory: (.+)/)?.[1];
  assert.ok(review, failure.stderr);
  context.after(() => rm(review, { recursive: true, force: true }));
  const report = JSON.parse(
    await readFile(path.join(review, "verification.json"), "utf8"),
  );
  assert.equal(report.outcome, "failed");
  assert.equal(report.commands.length, 2);
  assert.equal(report.commands[1].command, process.execPath);
  assert.deepEqual(report.commands[1].arguments, arguments_);
  assert.equal(report.commands[1].exitCode, 7);
  assert.match(
    await readFile(path.join(review, report.commands[1].stdout), "utf8"),
    /focused output/,
  );
  assert.match(
    await readFile(path.join(review, report.commands[1].stderr), "utf8"),
    /focused failure/,
  );
  await assert.rejects(stat(report.runtimeDirectory), { code: "ENOENT" });
  await assert.rejects(stat(report.commandRuntimeDirectory), {
    code: "ENOENT",
  });
});

test("shader caches are separate for CPUs that Mesa keys alike", () => {
  const cpu = (model, flags = "fpu avx512f", clock = "2800.000") =>
    `processor\t: 0\nvendor_id\t: ExampleCPU\ncpu family\t: 6\nmodel\t\t: ${model}\ncpu MHz\t\t: ${clock}\nflags\t\t: ${flags}\n\nprocessor\t: 1\n`;
  const directory = shaderCacheDirectory("/example", cpu(106));
  assert.equal(path.dirname(directory), "/example/target/mesa-shader-cache");
  assert.equal(
    shaderCacheDirectory("/example", cpu(106, undefined, "3500.000")),
    directory,
  );
  assert.notEqual(shaderCacheDirectory("/example", cpu(207)), directory);
  assert.notEqual(
    shaderCacheDirectory("/example", cpu(106, "fpu avx512f avx512_fp16")),
    directory,
  );
  assert.throws(() => shaderCacheDirectory("/example", ""), /identify the CPU/);
});

async function worktree(context) {
  const directory = await createScratchDirectory("task.verify-test.");
  context.after(() => rm(directory, { recursive: true, force: true }));
  await mkdir(path.join(directory, "scripts"));
  await mkdir(path.join(directory, "bin"));
  for (const name of [
    "verify.mjs",
    "test-native.mjs",
    "verification-runner.mjs",
    "verification-process.py",
    "scratch-root.mjs",
    "shader-cache.mjs",
    "native-session.mjs",
    "process-harness.mjs",
  ]) {
    await copyFile(
      new URL(name, import.meta.url),
      path.join(directory, "scripts", name),
    );
  }
  await writeFile(path.join(directory, "tracked.txt"), "source\n");
  for (const args of [
    ["init", "-q"],
    ["add", "."],
    [
      "-c",
      "user.name=Test",
      "-c",
      "user.email=test@example.invalid",
      "commit",
      "-qm",
      "test: seed worktree",
    ],
  ]) {
    await execute("git", args, { cwd: directory });
  }
  await writeFile(path.join(directory, "tracked.txt"), "changed\n");
  const npm = path.join(directory, "bin/npm");
  await writeFile(
    npm,
    `#!${process.execPath}\nconsole.log('command output: ' + process.argv.slice(2).join(' '));\n`,
  );
  await chmod(npm, 0o755);
  return {
    directory,
    environment: {
      ...process.env,
      PATH: `${path.join(directory, "bin")}:${process.env.PATH}`,
    },
  };
}

for (const option of [undefined, "--design"]) {
  test(`successful verification cleans diagnostics (${option ?? "repository"})`, async (context) => {
    const fixture = await worktree(context);
    const { stdout } = await execute(
      process.execPath,
      [
        path.join(fixture.directory, "scripts/verify.mjs"),
        ...[option].filter(Boolean),
      ],
      { env: fixture.environment },
    );
    const review = stdout.match(/Review directory: (.+)/)?.[1];
    assert.ok(review, stdout);
    context.after(() => rm(review, { recursive: true, force: true }));
    await assert.rejects(stat(review), { code: "ENOENT" });
    assert.match(stdout, /command output: run check/);
    assert.equal(
      stdout.includes("command output: run test:design"),
      Boolean(option),
    );
    assert.doesNotMatch(stdout, /command output: run review:screenshots:built/);
  });
}

test("a failed check preserves diagnostics and a later run uses a new directory", async (context) => {
  const fixture = await worktree(context);
  await writeFile(
    path.join(fixture.directory, "bin/npm"),
    `#!${process.execPath}\nconsole.log('completed diagnostic'); if (process.argv[3] === 'check') { console.error('check failure'); process.exitCode = 7; }\n`,
  );
  const reviews = [];
  context.after(() =>
    Promise.all(
      reviews.map((review) => rm(review, { recursive: true, force: true })),
    ),
  );
  for (let index = 0; index < 2; index++) {
    let failure;
    try {
      await execute(
        process.execPath,
        [path.join(fixture.directory, "scripts/verify.mjs"), "--design"],
        { env: fixture.environment },
      );
    } catch (error) {
      failure = error;
    }
    assert.equal(failure?.code, 1);
    const review = failure.stdout.match(/Review directory: (.+)/)[1];
    reviews.push(review);
    const report = JSON.parse(
      await readFile(path.join(review, "verification.json"), "utf8"),
    );
    assert.equal(report.outcome, "failed");
    assert.equal(report.commands.length, 2);
    assert.equal(report.commands[1].exitCode, 7);
    assert.match(
      await readFile(path.join(review, report.commands[1].stderr), "utf8"),
      /check failure/,
    );
    await assert.rejects(
      readFile(path.join(report.runtimeDirectory, "display.json")),
      { code: "ENOENT" },
    );
  }
  assert.notEqual(reviews[0], reviews[1]);
  await assert.rejects(stat(path.join(reviews[0], "README.md")), {
    code: "ENOENT",
  });
});

for (const entrypoint of ["verify.mjs", "test-native.mjs"]) {
  for (const signal of ["SIGINT", "SIGTERM"]) {
    test(`${entrypoint} retains cancelled outcomes on ${signal} and leaves a neighboring session alive`, async (context) => {
      const fixture = await worktree(context);
      await writeFile(
        path.join(fixture.directory, "bin/npm"),
        `#!${process.execPath}
// A successful diagnostic can take longer than a single native readiness wait.
if (process.argv[3] === 'dev:diagnose' && ${JSON.stringify(signal)} === 'SIGINT') {
  setTimeout(() => {}, 5500);
}
if (process.argv[3] === 'check') {
  import(${JSON.stringify(path.join(fixture.directory, "scripts/native-session.mjs"))}).then(async ({ createNativeSession }) => {
    if (${JSON.stringify(signal === "SIGINT" && entrypoint === "test-native.mjs")}) await new Promise(resolve => setTimeout(resolve, 5500));
    const nested = await createNativeSession({ width: 640, height: 480 });
    const probe = nested.startProcess(process.execPath, ['-e', 'setInterval(() => {}, 1000)']);
    await probe.spawned;
    const pids = require('fs').readFileSync('/proc/self/task/' + process.pid + '/children', 'utf8').trim().split(/\\s+/).map(Number);
    console.log('nested ' + JSON.stringify({ runtime: nested.runtimeDirectory, pids }));
    console.log('waiting ' + process.pid);
    setInterval(() => {}, 1000);
  });
}
`,
      );
      const neighbor = await createNativeSession({ width: 640, height: 480 });
      context.after(() => neighbor.close());
      const neighborProcess = neighbor.startProcess(process.execPath, [
        "-e",
        "setInterval(() => {}, 1000)",
      ]);
      await neighborProcess.spawned;
      const child = startMonitoredProcess(
        process.execPath,
        [
          path.join(fixture.directory, "scripts", entrypoint),
          ...(entrypoint === "test-native.mjs" ? ["npm", "run", "check"] : []),
        ],
        { environment: fixture.environment },
      );
      context.after(() => stopProcess(child));
      await child.spawned;
      const review = await waitFor(
        () => {
          const match = child.capturedStandardOutput.match(
            /Review directory: (.+)/,
          );
          if (!match) throw new Error("waiting for review directory");
          return match[1];
        },
        child,
        "review directory",
      );
      context.after(() => rm(review, { recursive: true, force: true }));
      const pid = await waitFor(
        async () => {
          const output = await readFile(
            path.join(review, "2.stdout.log"),
            "utf8",
          );
          const match = output.match(/waiting (\d+)/);
          if (!match) throw new Error("waiting for command startup");
          return Number(match[1]);
        },
        child,
        "running check",
        // This spans diagnostics, sequential tool probes, and two native
        // sessions. Their individual five-second readiness bounds still apply.
        { timeoutMilliseconds: 30_000 },
      );
      const nested = JSON.parse(
        (await readFile(path.join(review, "2.stdout.log"), "utf8")).match(
          /nested (.+)/,
        )[1],
      );
      context.after(async () => {
        for (const pid of nested.pids) {
          try {
            process.kill(-pid, "SIGKILL");
          } catch (error) {
            if (error.code !== "ESRCH") throw error;
          }
        }
        await rm(nested.runtime, { recursive: true, force: true });
      });
      child.kill(signal);
      const [code] = await waitForProcessExit(child, {
        timeoutMilliseconds: 10000,
      });
      assert.equal(code, 130, child.capturedStandardError);
      const report = JSON.parse(
        await readFile(path.join(review, "verification.json"), "utf8"),
      );
      assert.equal(report.outcome, "cancelled");
      assert.equal(report.commands[0].outcome, "complete");
      assert.equal(report.commands[1].outcome, "cancelled");
      assert.equal(report.commands[1].exitCode, 130);
      assert.match(
        await readFile(path.join(review, "2.stdout.log"), "utf8"),
        /waiting/,
      );
      assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
      await assert.rejects(
        readFile(path.join(report.runtimeDirectory, "display.json")),
        { code: "ENOENT" },
      );
      for (const pid of nested.pids)
        assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
      await assert.rejects(
        readFile(path.join(nested.runtime, "display.json")),
        {
          code: "ENOENT",
        },
      );
      process.kill(neighborProcess.pid, 0);
      await readFile(neighbor.configurationPath);
      const probe = neighbor.startProcess("xwininfo", ["-root"]);
      await probe.spawned;
      assert.equal(
        (await waitForProcessExit(probe, { timeoutMilliseconds: 5000 }))[0],
        0,
      );
    });
  }
}

test("an evidence write failure still stops the command and removes owned runtime", async (context) => {
  const fixture = await worktree(context);
  const preload = path.join(fixture.directory, "fail-log.cjs");
  await writeFile(
    preload,
    `
const fs = require('node:fs');
const original = fs.writeSync;
fs.writeSync = function (descriptor, data, ...args) {
  if (String(data).includes('simulate evidence failure')) {
    throw Object.assign(new Error('simulated ENOSPC writing evidence'), { code: 'ENOSPC' });
  }
  return original.call(this, descriptor, data, ...args);
};
require('node:module').syncBuiltinESMExports();
`,
  );
  await writeFile(
    path.join(fixture.directory, "bin/npm"),
    `#!${process.execPath}
if (process.argv[3] === 'check') {
  console.error('command pid ' + process.pid);
  setTimeout(() => console.log('simulate evidence failure'), 100);
  setInterval(() => {}, 1000);
}
`,
  );
  let failure;
  try {
    await execute(
      process.execPath,
      [
        "--require",
        preload,
        path.join(fixture.directory, "scripts/verify.mjs"),
      ],
      { env: fixture.environment },
    );
  } catch (error) {
    failure = error;
  }
  assert.equal(failure?.code, 1);
  const review = failure.stdout.match(/Review directory: (.+)/)[1];
  context.after(() => rm(review, { recursive: true, force: true }));
  const report = JSON.parse(
    await readFile(path.join(review, "verification.json"), "utf8"),
  );
  assert.equal(report.outcome, "failed");
  assert.match(report.commands[1].error, /ENOSPC/);
  const pid = Number(
    (await readFile(path.join(review, "2.stderr.log"), "utf8")).match(
      /command pid (\d+)/,
    )[1],
  );
  assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
  await assert.rejects(
    readFile(path.join(report.runtimeDirectory, "display.json")),
    { code: "ENOENT" },
  );
  await assert.rejects(stat(report.commandRuntimeDirectory), {
    code: "ENOENT",
  });
});

test("failed design checks preserve diagnostics", async (context) => {
  const fixture = await worktree(context);
  await writeFile(
    path.join(fixture.directory, "bin/npm"),
    `#!${process.execPath}
console.log('command output: ' + process.argv.slice(2).join(' '));
if (process.argv[3] === 'test:design') {
  console.error('design assertion failed');
  process.exitCode = 9;
}
`,
  );
  let failure;
  try {
    await execute(
      process.execPath,
      [path.join(fixture.directory, "scripts/verify.mjs"), "--design"],
      { env: fixture.environment },
    );
  } catch (error) {
    failure = error;
  }
  const review = failure?.stdout.match(/Review directory: (.+)/)?.[1];
  assert.ok(review, failure?.stderr);
  context.after(() => rm(review, { recursive: true, force: true }));
  const report = JSON.parse(
    await readFile(path.join(review, "verification.json"), "utf8"),
  );
  assert.equal(report.outcome, "failed");
  assert.match(failure.stdout, /Verification: failed/);
  assert.equal(report.commands.length, 3);
  assert.deepEqual(report.commands[2].arguments, ["run", "test:design"]);
  assert.equal(report.commands[2].exitCode, 9);
  assert.match(
    await readFile(path.join(review, report.commands[2].stderr), "utf8"),
    /design assertion failed/,
  );
});
