import assert from "node:assert/strict";
import { once } from "node:events";
import { access, mkdtemp, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { tmpdir } from "node:os";
import { spawn } from "node:child_process";
import { createServer } from "node:net";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { installFixtureWorktree } from "./native-session-test-fixtures.mjs";
import { waitFor } from "./process-harness.mjs";

const repositoryRoot = fileURLToPath(new URL("..", import.meta.url));

test(
  "the renderer waits for complete Fixture Mode startup after both sockets appear",
  { timeout: 45_000 },
  async () => {
    await withTaskDirectory(async (taskDirectory) => {
      const controlPath = path.join(taskDirectory, "startup.sock");
      let startupControl;
      const server = createServer((socket) => {
        startupControl = socket;
      });
      server.listen(controlPath);
      await once(server, "listening");
      try {
        await launchFixture(
          taskDirectory,
          {
            NODE_OPTIONS: `--import=${new URL("../src/bridge/dist/test/fixture-startup-pause.js", import.meta.url).href}`,
            ROONSCAPE_TEST_STARTUP_CONTROL: controlPath,
          },
          [],
          async ({ launcher, environmentRecord }) => {
            await waitFor(
              () => {
                assert.ok(startupControl);
              },
              launcher,
              "paused Fixture Mode startup",
              { timeoutMilliseconds: 30_000 },
            );
            try {
              await assert.rejects(
                waitFor(
                  () => access(environmentRecord),
                  launcher,
                  "renderer startup",
                  { timeoutMilliseconds: 200 },
                ),
                /timed out waiting for renderer startup/,
              );
            } finally {
              startupControl.end();
            }
          },
        );
      } finally {
        startupControl?.destroy();
        await new Promise((resolve, reject) =>
          server.close((error) => (error ? reject(error) : resolve())),
        );
      }
    });
  },
);

test("a clean renderer exit stops the fixture publisher and removes runtime state", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath, processId, staticFixture } =
      await launchFixture(taskDirectory);
    const runtimeDirectory = path.dirname(socketPath);

    assert.equal(path.dirname(controlSocketPath), runtimeDirectory);
    assert.equal(path.basename(controlSocketPath), "fixture-navigation.sock");
    assert.equal(staticFixture, "unset");
    await assert.rejects(access(runtimeDirectory), { code: "ENOENT" });
    assert.throws(() => process.kill(-processId, 0), { code: "ESRCH" });
  });
});

test("an explicit single-fixture session does not activate navigation", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath } = await launchFixture(
      taskDirectory,
      {
        ROONSCAPE_FIXTURE: "src/shared/fixtures/paused.json",
        ROONSCAPE_FIXTURE_CONTROL: path.join(taskDirectory, "inherited.sock"),
      },
    );

    assert.equal(controlSocketPath, "unset");
    await assert.rejects(access(path.dirname(socketPath)), { code: "ENOENT" });
  });
});

test("the release option runs the optimized renderer profile", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { rendererArguments } = await launchFixture(taskDirectory, {}, [
      "--release",
    ]);

    assert.match(rendererArguments[0], /target\/release\/roonscape-renderer$/);
  });
});

test("the static option preserves navigation and enables static renderer behavior", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { controlSocketPath, staticFixture } = await launchFixture(
      taskDirectory,
      {},
      ["--static"],
    );

    assert.notEqual(controlSocketPath, "unset");
    assert.equal(staticFixture, "1");
  });
});

async function withTaskDirectory(run) {
  const taskDirectory = await mkdtemp(
    path.join(tmpdir(), "roonscape-fixture-test."),
  );
  try {
    await run(taskDirectory);
  } finally {
    await rm(taskDirectory, { recursive: true });
  }
}

async function launchFixture(
  taskDirectory,
  environmentOverrides = {},
  launcherArguments = [],
  beforeExit = async () => {},
) {
  const environmentRecord = path.join(taskDirectory, "renderer-environment");
  await installFixtureWorktree(
    taskDirectory,
    '#!/bin/sh\nprintf "%s\\n%s\\n%s\\n%s\\n" "$ROONSCAPE_SOCKET" "${ROONSCAPE_FIXTURE_CONTROL-unset}" "$0 $*" "${ROONSCAPE_STATIC_FIXTURE-unset}" > "$ROONSCAPE_FIXTURE_TEST_ENVIRONMENT"\n',
  );

  const launcher = spawn(
    process.execPath,
    [path.join(taskDirectory, "scripts/run-fixture.mjs"), ...launcherArguments],
    {
      cwd: repositoryRoot,
      detached: true,
      env: {
        ...process.env,
        ...environmentOverrides,
        ROONSCAPE_FIXTURE_TEST_ENVIRONMENT: environmentRecord,
      },
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  assert.notEqual(launcher.pid, undefined);
  const exited = once(launcher, "close");

  let standardOutput = "";
  let standardError = "";
  launcher.stdout.setEncoding("utf8");
  launcher.stderr.setEncoding("utf8");
  launcher.stdout.on("data", (chunk) => {
    standardOutput += chunk;
  });
  launcher.stderr.on("data", (chunk) => {
    standardError += chunk;
  });

  try {
    await beforeExit({ launcher, environmentRecord });
    const [exitCode, signal] = await exited;
    assert.equal(
      exitCode,
      0,
      `fixture launcher exited via ${signal ?? "no signal"}\n${standardOutput}${standardError}`,
    );

    const [socketPath, controlSocketPath, rendererArguments, staticFixture] = (
      await readFile(environmentRecord, "utf8")
    )
      .trimEnd()
      .split("\n");
    assert.ok(socketPath);
    assert.ok(controlSocketPath);
    return {
      socketPath,
      controlSocketPath,
      rendererArguments: rendererArguments.split(" "),
      staticFixture,
      processId: launcher.pid,
    };
  } finally {
    stopProcessGroup(launcher.pid);
    await exited;
  }
}

function stopProcessGroup(processId) {
  try {
    process.kill(-processId, "SIGKILL");
  } catch (error) {
    if (error.code !== "ESRCH") {
      throw error;
    }
  }
}
