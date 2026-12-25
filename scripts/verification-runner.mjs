import { closeSync, openSync, writeSync } from "node:fs";
import { mkdir, mkdtemp, rename, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createNativeSession } from "./native-session.mjs";
import { createScratchDirectory } from "./scratch-root.mjs";
import { shaderCacheDirectory } from "./shader-cache.mjs";
import {
  processCancellation,
  startMonitoredProcess,
  stopProcess,
  waitForProcessExit,
} from "./process-harness.mjs";

export async function runVerification({
  root,
  commands,
  designRequested = false,
}) {
  let exitCode = 0;
  const review = await createScratchDirectory("review.");
  console.log(`Review directory: ${review}`);
  const cancellation = processCancellation();
  const report = {
    startedAt: new Date().toISOString(),
    outcome: "incomplete",
    commands: [],
    designRequested,
  };
  let session;
  let runtime;
  // Keep tool/cache locations across the native session's private HOME. Never
  // serialize the inherited environment or inspect authorization/config files.
  const environment = {
    ...process.env,
    CARGO_HOME: process.env.CARGO_HOME ?? path.join(os.homedir(), ".cargo"),
    RUSTUP_HOME: process.env.RUSTUP_HOME ?? path.join(os.homedir(), ".rustup"),
    npm_config_cache:
      process.env.npm_config_cache ?? path.join(os.homedir(), ".npm"),
    CARGO_TARGET_DIR: path.join(root, "target"),
    CARGO_BUILD_TARGET_DIR: path.join(root, "target"),
    CARGO_BUILD_BUILD_DIR: path.join(root, "target"),
    RUSTUP_AUTO_INSTALL: "0",
    // Compiled shaders are the only state native sessions share.
    MESA_SHADER_CACHE_DIR: shaderCacheDirectory(root),
  };
  try {
    await save();
    runtime = await mkdtemp(path.join(os.tmpdir(), "rs-v."));
    report.commandRuntimeDirectory = runtime;
    environment.TMPDIR = runtime;
    await mkdir(environment.MESA_SHADER_CACHE_DIR, { recursive: true });
    await runCommand(
      {
        command: "npm",
        arguments: ["run", "dev:diagnose", "--", "--evidence", review],
      },
      environment,
    );
    session = await createNativeSession({
      width: 1600,
      height: 900,
      environment,
      signal: cancellation.signal,
    });
    report.runtimeDirectory = session.runtimeDirectory;
    await save();
    for (const command of commands)
      await runCommand(command, session.environment);
    report.outcome = "complete";
  } catch (error) {
    report.outcome = cancellation.signal.aborted ? "cancelled" : "failed";
    report.error = error.message;
    console.error(error.message);
    exitCode = cancellation.signal.aborted ? 130 : 1;
  } finally {
    try {
      await session?.close();
      if (runtime) await rm(runtime, { recursive: true, force: true });
    } catch (error) {
      report.cleanupError = error.message;
      console.error(error.message);
      report.outcome = "incomplete";
      exitCode = 1;
    }
    report.finishedAt = new Date().toISOString();
    if (cancellation.signal.aborted) {
      report.outcome = "cancelled";
      exitCode = 130;
    }
    try {
      if (report.outcome === "complete") await rm(review, { recursive: true });
      else await save();
    } finally {
      cancellation.dispose();
    }
  }
  console.log(
    `Verification: ${report.outcome}${report.outcome === "complete" ? "" : `; diagnostics: ${review}`}`,
  );

  return exitCode;

  async function runCommand(
    { command, arguments: arguments_ },
    commandEnvironment,
  ) {
    cancellation.signal.throwIfAborted();
    const number = report.commands.length + 1;
    const entry = {
      command,
      supervisor: "python3 scripts/verification-process.py",
      arguments: arguments_,
      startedAt: new Date().toISOString(),
      outcome: "incomplete",
      stdout: `${number}.stdout.log`,
      stderr: `${number}.stderr.log`,
    };
    report.commands.push(entry);
    await save();
    console.log(`Running ${command} ${arguments_.join(" ")}`);
    const stdout = openSync(path.join(review, entry.stdout), "wx", 0o600);
    const stderr = openSync(path.join(review, entry.stderr), "wx", 0o600);
    let child;
    const commandCancellation = new AbortController();
    const abort = () => commandCancellation.abort(cancellation.signal.reason);
    cancellation.signal.addEventListener("abort", abort, { once: true });
    if (cancellation.signal.aborted) abort();
    const capture = (descriptor, output) => (data) => {
      if (commandCancellation.signal.aborted) return;
      try {
        writeSync(descriptor, data);
        output.write(data);
      } catch (error) {
        commandCancellation.abort(error);
      }
    };
    try {
      child = startMonitoredProcess(
        "python3",
        [
          path.join(root, "scripts/verification-process.py"),
          command,
          ...arguments_,
        ],
        {
          cwd: root,
          environment: commandEnvironment,
        },
      );
      child.stdout.on("data", capture(stdout, process.stdout));
      child.stderr.on("data", capture(stderr, process.stderr));
      await child.spawned;
      const [exitCode, signal] = await waitForProcessExit(child, {
        signal: commandCancellation.signal,
      });
      entry.exitCode = exitCode;
      entry.signal = signal;
      entry.outcome = exitCode === 0 ? "complete" : "failed";
      if (exitCode !== 0)
        throw new Error(
          `${command} ${arguments_.join(" ")} failed (${signal ?? exitCode}); see ${entry.stderr}`,
        );
    } catch (error) {
      entry.outcome = cancellation.signal.aborted ? "cancelled" : "failed";
      entry.error = error.message;
      throw error;
    } finally {
      try {
        await stopProcess(child);
        if (child) {
          entry.exitCode = child.exitCode;
          entry.signal = child.signalCode;
        }
      } finally {
        cancellation.signal.removeEventListener("abort", abort);
        child?.stdout.removeAllListeners("data");
        child?.stderr.removeAllListeners("data");
        closeSync(stdout);
        closeSync(stderr);
        entry.finishedAt = new Date().toISOString();
        await save();
      }
    }
  }

  async function save() {
    const file = path.join(review, "verification.json");
    await writeFile(`${file}.tmp`, `${JSON.stringify(report, null, 2)}\n`, {
      mode: 0o600,
    });
    await rename(`${file}.tmp`, file);
  }
}
