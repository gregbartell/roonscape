import assert from "node:assert/strict";
import { spawn, type ChildProcess } from "node:child_process";
import { getEventListeners, once } from "node:events";
import { access, readFile, stat, writeFile } from "node:fs/promises";
import { createConnection } from "node:net";
import path from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";

import { loadSnapshot, type PresentationSnapshot } from "../src/snapshot.js";
import { waitForFixtureReady } from "../src/fixture-readiness.js";
import { withTaskDirectory } from "./support.js";

const fixtureEntry = fileURLToPath(
  new URL("../src/fixture.js", import.meta.url),
);
const catalogFixture = new URL(
  "../../../../src/shared/fixtures/fixture-scenario-catalog.json",
  import.meta.url,
);
const subprocessWatchdogMilliseconds = 30_000;

interface CatalogFile {
  formatVersion: number;
  scenarios: Array<{
    scenario: string;
    label: string;
    fixture: string;
    palette: string;
  }>;
}

test(
  "Fixture Mode readiness waits for navigation startup after snapshot publication",
  { timeout: subprocessWatchdogMilliseconds },
  async (context) => {
    await withTaskDirectory(async (taskDirectory) => {
      const socketPath = path.join(taskDirectory, "roonscape.sock");
      const controlSocketPath = path.join(taskDirectory, "control.sock");
      const fixture = startFixture(
        {
          ROONSCAPE_SOCKET: socketPath,
          ROONSCAPE_FIXTURE_CONTROL: controlSocketPath,
          ROONSCAPE_FIXTURE: undefined,
          ROONSCAPE_FIXTURE_CATALOG: undefined,
        },
        [
          "--import",
          fileURLToPath(new URL("./fixture-startup-pause.js", import.meta.url)),
        ],
        true,
      );
      let resumed = false;
      const killOnTimeout = () => fixture.child.kill("SIGKILL");
      context.signal.addEventListener("abort", killOnTimeout, { once: true });
      try {
        const [message] = await once(fixture.child, "message");
        assert.equal(message, "Fixture startup paused");
        await access(socketPath);
        await assert.rejects(access(controlSocketPath), { code: "ENOENT" });

        const originalListeners = readinessListenerCounts(fixture.child);
        await assert.rejects(
          waitForFixtureReady(fixture.child, socketPath, {
            timeoutMilliseconds: 100,
          }),
          /Timed out waiting for Fixture Mode readiness/,
        );
        assert.deepEqual(
          readinessListenerCounts(fixture.child),
          originalListeners,
        );

        const cancellation = new AbortController();
        const cancelled = waitForFixtureReady(fixture.child, socketPath, {
          signal: cancellation.signal,
        });
        const reason = new Error("Fixture startup cancelled");
        cancellation.abort(reason);
        await assert.rejects(cancelled, (error) => error === reason);
        assert.equal(getEventListeners(cancellation.signal, "abort").length, 0);
        assert.deepEqual(
          readinessListenerCounts(fixture.child),
          originalListeners,
        );

        fixture.child.send("continue");
        resumed = true;
        await fixture.ready;
        const snapshots = await publishedSnapshots(fixture, socketPath);
        try {
          assert.equal((await snapshots.read()).revision, 1);
          await sendNavigationIntent(fixture, controlSocketPath, "Next");
          assertSelectedSnapshot(
            await snapshots.read(),
            await loadSnapshot("src/shared/fixtures/paused.json"),
            2,
          );
          assert.equal((await stat(controlSocketPath)).mode & 0o777, 0o600);
        } finally {
          snapshots.close();
        }
      } finally {
        context.signal.removeEventListener("abort", killOnTimeout);
        if (!resumed && fixture.child.connected) fixture.child.send("continue");
        await stop(fixture.child);
      }
    });
  },
);

test("ordinary Fixture Mode starts predictably at Playing", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath, fixture } =
      startOrdinaryFixture(taskDirectory);

    try {
      const published = await readPublishedSnapshot(fixture, socketPath);
      const expected = await loadSnapshot("src/shared/fixtures/playing.json");

      assert.deepEqual(published, {
        ...expected,
        revision: 1,
        timing: {
          ...expected.timing,
          position: {
            ...expected.timing?.position,
            sampledAt: published.timing?.position?.sampledAt,
          },
        },
      });
      assert.notEqual(
        published.timing?.position?.sampledAt,
        expected.timing?.position?.sampledAt,
      );
      assert.equal((await stat(controlSocketPath)).mode & 0o777, 0o600);
    } finally {
      await stop(fixture.child);
    }
  });
});

for (const signal of ["SIGINT", "SIGTERM"] as const) {
  for (const mode of ["catalog", "explicit"] as const) {
    test(
      `${signal} cleans up ${mode} Fixture Mode during startup`,
      { timeout: subprocessWatchdogMilliseconds },
      async (context) => {
        await withTaskDirectory(async (taskDirectory) => {
          const socketPath = path.join(taskDirectory, "roonscape.sock");
          const controlSocketPath = path.join(taskDirectory, "control.sock");
          const fixture = startFixture(
            {
              ROONSCAPE_SOCKET: socketPath,
              ROONSCAPE_FIXTURE_CONTROL: controlSocketPath,
              ROONSCAPE_FIXTURE:
                mode === "explicit"
                  ? "src/shared/fixtures/playing.json"
                  : undefined,
              ROONSCAPE_FIXTURE_CATALOG: undefined,
              ROONSCAPE_TEST_STARTUP_SIGNAL: signal,
              ROONSCAPE_TEST_STARTUP_SOCKET:
                mode === "catalog" ? controlSocketPath : socketPath,
            },
            [
              "--import",
              fileURLToPath(
                new URL("./fixture-startup-signal.js", import.meta.url),
              ),
            ],
          );
          const killOnTimeout = () => fixture.child.kill("SIGKILL");
          context.signal.addEventListener("abort", killOnTimeout, {
            once: true,
          });

          try {
            assert.deepEqual(await fixture.closed, {
              exitCode: 0,
              signal: null,
            });
            assert.match(fixture.standardOutput(), /Fixture startup paused/);
            await assert.rejects(access(socketPath), { code: "ENOENT" });
            await assert.rejects(access(controlSocketPath), { code: "ENOENT" });
          } finally {
            context.signal.removeEventListener("abort", killOnTimeout);
            await stop(fixture.child);
          }
        });
      },
    );
  }

  test(`${signal} cleanly closes a Fixture Mode subprocess`, async () => {
    await withTaskDirectory(async (taskDirectory) => {
      const { socketPath, controlSocketPath, fixture } =
        startOrdinaryFixture(taskDirectory);

      try {
        await readPublishedSnapshot(fixture, socketPath);
        await access(controlSocketPath);
        const closed = once(fixture.child, "close");

        fixture.child.kill(signal);

        const [exitCode, observedSignal] = (await closed) as [
          number | null,
          NodeJS.Signals | null,
        ];
        assert.deepEqual(
          { exitCode, signal: observedSignal },
          {
            exitCode: 0,
            signal: null,
          },
        );
        await assert.rejects(access(socketPath), { code: "ENOENT" });
        await assert.rejects(access(controlSocketPath), { code: "ENOENT" });
      } finally {
        await stop(fixture.child);
      }
    });
  });
}

test("static Fixture Mode preserves the Playing scenario source position", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath, fixture } = startOrdinaryFixture(
      taskDirectory,
      undefined,
      true,
    );

    try {
      const snapshots = await publishedSnapshots(fixture, socketPath);
      const expected = await loadSnapshot("src/shared/fixtures/playing.json");

      assert.deepEqual(await snapshots.read(), { ...expected, revision: 1 });
      await sendNavigationIntent(fixture, controlSocketPath, "Next");
      assertSelectedSnapshot(
        await snapshots.read(),
        await loadSnapshot("src/shared/fixtures/paused.json"),
        2,
      );
      await sendNavigationIntent(fixture, controlSocketPath, "Previous");
      assert.deepEqual(await snapshots.read(), { ...expected, revision: 3 });
      snapshots.close();
    } finally {
      await stop(fixture.child);
    }
  });
});

test("Next publishes the next Fixture Scenario as a complete snapshot", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath, fixture } =
      startOrdinaryFixture(taskDirectory);

    try {
      const snapshots = await publishedSnapshots(fixture, socketPath);
      const initial = await snapshots.read();

      await sendNavigationIntent(fixture, controlSocketPath, "Next");
      const selected = await snapshots.read();
      const expected = await loadSnapshot("src/shared/fixtures/paused.json");

      assert.equal(initial.revision, 1);
      assert.deepEqual(selected, { ...expected, revision: 2 });
      snapshots.close();
    } finally {
      await stop(fixture.child);
    }
  });
});

test("navigation publishes all Fixture Scenarios in order with wraparound revisions", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath, fixture } =
      startOrdinaryFixture(taskDirectory);

    try {
      const catalog = JSON.parse(
        await readFile(catalogFixture, "utf8"),
      ) as CatalogFile;
      const snapshots = await publishedSnapshots(fixture, socketPath);
      const observed = [await snapshots.read()];

      for (let index = 1; index < catalog.scenarios.length; index += 1) {
        await sendNavigationIntent(fixture, controlSocketPath, "Next");
        observed.push(await snapshots.read());
      }

      for (const [index, scenario] of catalog.scenarios.entries()) {
        const expected = await loadSnapshot(scenario.fixture);
        assertSelectedSnapshot(observed[index], expected, index + 1);
      }

      await new Promise((resolve) => setTimeout(resolve, 10));
      await sendNavigationIntent(fixture, controlSocketPath, "Next");
      const wrappedPlaying = await snapshots.read();
      const expectedPlaying = await loadSnapshot(
        "src/shared/fixtures/playing.json",
      );
      assertSelectedSnapshot(
        wrappedPlaying,
        expectedPlaying,
        catalog.scenarios.length + 1,
      );
      assert.notEqual(
        wrappedPlaying.timing?.position?.sampledAt,
        observed[0]?.timing?.position?.sampledAt,
      );

      await sendNavigationIntent(fixture, controlSocketPath, "Previous");
      assertSelectedSnapshot(
        await snapshots.read(),
        await loadSnapshot("src/shared/fixtures/light-artwork.json"),
        catalog.scenarios.length + 2,
      );
      snapshots.close();
    } finally {
      await stop(fixture.child);
    }
  });
});

test("rapid distinct navigation publishes the latest deliberate selection", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath, fixture } =
      startOrdinaryFixture(taskDirectory);

    try {
      const snapshots = await publishedSnapshots(fixture, socketPath);
      await snapshots.read();
      await sendNavigationIntents(fixture, controlSocketPath, [
        "Next",
        "Next",
        "Previous",
        "Next",
      ]);

      let latest = await snapshots.read();
      while (latest.revision < 5) {
        latest = await snapshots.read();
      }
      assertSelectedSnapshot(
        latest,
        await loadSnapshot("src/shared/fixtures/lyrics-one-line.json"),
        5,
      );
      snapshots.close();
    } finally {
      await stop(fixture.child);
    }
  });
});

test("ordinary Fixture Mode logs initial and selected Scenario names", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const { socketPath, controlSocketPath, fixture } =
      startOrdinaryFixture(taskDirectory);

    try {
      await readPublishedSnapshot(fixture, socketPath);
      await sendNavigationIntent(fixture, controlSocketPath, "Next");
      await waitForOutput(fixture.standardOutput, "Fixture Scenario: Paused");

      assert.match(
        fixture.standardOutput(),
        /Fixture Scenario: Playing.*Fixture Scenario: Paused/s,
      );
    } finally {
      await stop(fixture.child);
    }
  });
});

test("explicit single-fixture startup does not require the ordinary catalog", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const socketPath = path.join(taskDirectory, "roonscape.sock");
    const fixture = startFixture({
      ROONSCAPE_SOCKET: socketPath,
      ROONSCAPE_FIXTURE: "src/shared/fixtures/paused.json",
      ROONSCAPE_FIXTURE_CATALOG: path.join(taskDirectory, "missing.json"),
    });

    try {
      assert.deepEqual(
        await readPublishedSnapshot(fixture, socketPath),
        await loadSnapshot("src/shared/fixtures/paused.json"),
      );
    } finally {
      await stop(fixture.child);
    }
  });
});

test(
  "ordinary Fixture Mode validates the complete catalog before becoming available",
  { timeout: subprocessWatchdogMilliseconds },
  async (context) => {
    await withTaskDirectory(async (taskDirectory) => {
      const socketPath = path.join(taskDirectory, "roonscape.sock");
      const catalogPath = path.join(
        taskDirectory,
        "fixture-scenario-catalog.json",
      );
      const catalog = JSON.parse(
        await readFile(catalogFixture, "utf8"),
      ) as CatalogFile;
      const finalScenario = catalog.scenarios.at(-1);
      assert.ok(finalScenario);
      finalScenario.fixture = "src/shared/fixtures/invalid.json";
      await writeFile(catalogPath, `${JSON.stringify(catalog, null, 2)}\n`);

      const { fixture } = startOrdinaryFixture(taskDirectory, catalogPath);

      try {
        assert.deepEqual(
          await observeExitBeforeSocketAvailability(
            fixture,
            socketPath,
            context.signal,
          ),
          { outcome: "exit", exitCode: 1, signal: null },
        );
        assert.match(
          fixture.standardError(),
          /Light artwork.*Invalid presentation snapshot/s,
        );
        await assert.rejects(
          fixture.ready,
          /exited before becoming ready \(1\).*Light artwork.*Invalid presentation snapshot/s,
        );
        await assert.rejects(access(socketPath), { code: "ENOENT" });
      } finally {
        await stop(fixture.child);
      }
    });
  },
);

test(
  "ordinary Fixture Mode preflights every catalog snapshot against the publisher limit",
  { timeout: subprocessWatchdogMilliseconds },
  async (context) => {
    await withTaskDirectory(async (taskDirectory) => {
      const socketPath = path.join(taskDirectory, "roonscape.sock");
      const oversizedFixturePath = path.join(
        taskDirectory,
        "oversized-fixture.json",
      );
      const oversized = await loadSnapshot("src/shared/fixtures/playing.json");
      assert.ok(oversized.artwork);
      oversized.artwork.path = "x".repeat(64 * 1024);
      await writeFile(
        oversizedFixturePath,
        `${JSON.stringify(oversized, null, 2)}\n`,
      );

      const catalogPath = path.join(
        taskDirectory,
        "fixture-scenario-catalog.json",
      );
      const catalog = JSON.parse(
        await readFile(catalogFixture, "utf8"),
      ) as CatalogFile;
      const finalScenario = catalog.scenarios.at(-1);
      assert.ok(finalScenario);
      finalScenario.fixture = oversizedFixturePath;
      await writeFile(catalogPath, `${JSON.stringify(catalog, null, 2)}\n`);

      const { fixture, controlSocketPath } = startOrdinaryFixture(
        taskDirectory,
        catalogPath,
      );
      try {
        assert.deepEqual(
          await observeExitBeforeSocketAvailability(
            fixture,
            socketPath,
            context.signal,
          ),
          { outcome: "exit", exitCode: 1, signal: null },
        );
        assert.match(
          fixture.standardError(),
          /Light artwork.*Snapshot exceeds 64 KiB/s,
        );
        await assert.rejects(
          fixture.ready,
          /exited before becoming ready \(1\).*Light artwork.*Snapshot exceeds 64 KiB/s,
        );
        await assert.rejects(access(socketPath), { code: "ENOENT" });
        await assert.rejects(access(controlSocketPath), { code: "ENOENT" });
      } finally {
        await stop(fixture.child);
      }
    });
  },
);

function readinessListenerCounts(child: ChildProcess): number[] {
  return [
    child.stdout?.listenerCount("data") ?? 0,
    child.stderr?.listenerCount("data") ?? 0,
    child.listenerCount("error"),
    child.listenerCount("close"),
  ];
}

function startFixture(
  environmentOverrides: Record<string, string | undefined>,
  nodeArguments: string[] = [],
  ipc = false,
) {
  let standardOutput = "";
  let standardError = "";
  const environment = { ...process.env, ...environmentOverrides };
  for (const [name, value] of Object.entries(environment)) {
    if (value === undefined) {
      delete environment[name];
    }
  }
  const child = spawn(process.execPath, [...nodeArguments, fixtureEntry], {
    env: environment,
    stdio: ipc ? ["ignore", "pipe", "pipe", "ipc"] : ["ignore", "pipe", "pipe"],
  });
  const closed = once(child, "close").then(([exitCode, signal]) => ({
    exitCode: exitCode as number | null,
    signal: signal as NodeJS.Signals | null,
  }));
  child.stdout?.setEncoding("utf8");
  child.stdout?.on("data", (chunk: string) => {
    standardOutput += chunk;
  });
  child.stderr?.setEncoding("utf8");
  child.stderr?.on("data", (chunk: string) => {
    standardError += chunk;
  });

  const socketPath = environment.ROONSCAPE_SOCKET;
  assert.ok(socketPath);
  const ready = waitForFixtureReady(child, socketPath);
  // Failure and startup-signal tests deliberately observe exit without readiness.
  void ready.catch(() => {});

  return {
    child,
    closed,
    ready,
    standardOutput: () => standardOutput,
    standardError: () => standardError,
  };
}

function startOrdinaryFixture(
  taskDirectory: string,
  catalogPath?: string,
  staticFixture = false,
) {
  const socketPath = path.join(taskDirectory, "roonscape.sock");
  const controlSocketPath = path.join(taskDirectory, "fixture-navigation.sock");
  const fixture = startFixture({
    ROONSCAPE_SOCKET: socketPath,
    ROONSCAPE_FIXTURE_CONTROL: controlSocketPath,
    ROONSCAPE_FIXTURE: undefined,
    ROONSCAPE_FIXTURE_CATALOG: catalogPath,
    ROONSCAPE_STATIC_FIXTURE: staticFixture ? "1" : undefined,
  });
  return { socketPath, controlSocketPath, fixture };
}

async function readPublishedSnapshot(
  fixture: ReturnType<typeof startFixture>,
  socketPath: string,
): Promise<PresentationSnapshot> {
  await fixture.ready;
  const client = createConnection(socketPath);
  const lines = createInterface({ input: client });
  try {
    const [line] = (await once(lines, "line")) as [string];
    return JSON.parse(line) as PresentationSnapshot;
  } finally {
    client.destroy();
  }
}

async function publishedSnapshots(
  fixture: ReturnType<typeof startFixture>,
  socketPath: string,
) {
  await fixture.ready;
  const client = createConnection(socketPath);
  const lines = createInterface({ input: client });
  const snapshots = lines[Symbol.asyncIterator]();

  return {
    read: async (): Promise<PresentationSnapshot> => {
      const next = await snapshots.next();
      assert.equal(next.done, false);
      return JSON.parse(next.value ?? "null") as PresentationSnapshot;
    },
    close: () => client.destroy(),
  };
}

async function sendNavigationIntent(
  fixture: ReturnType<typeof startFixture>,
  controlSocketPath: string,
  intent: "Previous" | "Next",
): Promise<void> {
  await sendNavigationIntents(fixture, controlSocketPath, [intent]);
}

async function sendNavigationIntents(
  fixture: ReturnType<typeof startFixture>,
  controlSocketPath: string,
  intents: Array<"Previous" | "Next">,
): Promise<void> {
  await fixture.ready;
  const control = createConnection(controlSocketPath);
  await once(control, "connect");
  const closed = once(control, "close");
  control.end(`${intents.join("\n")}\n`);
  await closed;
}

function assertSelectedSnapshot(
  actual: PresentationSnapshot | undefined,
  expected: PresentationSnapshot,
  revision: number,
): void {
  assert.ok(actual);
  assert.deepEqual(actual, {
    ...expected,
    revision,
    timing:
      expected.playback === "playing" && expected.timing?.position != null
        ? {
            ...expected.timing,
            position: {
              ...expected.timing.position,
              sampledAt: actual.timing?.position?.sampledAt,
            },
          }
        : expected.timing,
  });
  if (expected.playback === "playing" && expected.timing?.position != null) {
    assert.notEqual(
      actual.timing?.position?.sampledAt,
      expected.timing.position.sampledAt,
    );
  }
}

async function waitForOutput(
  output: () => string,
  expected: string,
): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt += 1) {
    if (output().includes(expected)) {
      return;
    }
    await wait(5);
  }
  throw new Error(`Timed out waiting for output: ${expected}`);
}

async function observeExitBeforeSocketAvailability(
  fixture: ReturnType<typeof startFixture>,
  socketPath: string,
  testSignal: AbortSignal,
) {
  const stopAvailabilityObservation = new AbortController();
  const availabilitySignal = AbortSignal.any([
    testSignal,
    stopAvailabilityObservation.signal,
  ]);
  try {
    return await Promise.race([
      fixture.closed.then(({ exitCode, signal }) => ({
        outcome: "exit" as const,
        exitCode,
        signal,
      })),
      waitForPath(socketPath, availabilitySignal).then(() => ({
        outcome: "available" as const,
      })),
    ]);
  } finally {
    stopAvailabilityObservation.abort();
  }
}

async function waitForPath(
  filePath: string,
  signal: AbortSignal,
): Promise<void> {
  for (;;) {
    signal.throwIfAborted();
    try {
      await access(filePath);
      return;
    } catch (error) {
      if (!isMissingPathError(error)) {
        throw error;
      }
    }
    await wait(25, undefined, { signal });
  }
}

function isMissingPathError(error: unknown): boolean {
  return error instanceof Error && "code" in error && error.code === "ENOENT";
}

async function stop(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) {
    return;
  }

  const closed = once(child, "close");
  child.kill("SIGTERM");
  await closed;
}
