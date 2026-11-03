import assert from "node:assert/strict";
import { spawn, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import test from "node:test";

import { waitForFixtureReady } from "../src/fixture-readiness.js";

test("readiness requires a complete message for this socket and preserves later output", async () => {
  await withPublisherProbe(
    `
      process.stdout.write("Fixture publisher listening at other.sock\\n");
      process.stdout.write("Fixture publisher listening at fixture.sock");
      process.send("partial message");
      process.once("message", () => {
        process.stdout.write("\\n");
        process.once("message", () => {
          process.stdout.write("output after readiness\\n");
          process.disconnect();
        });
      });
    `,
    async ({ child, ready, closed, output }) => {
      let becameReady = false;
      void ready.then(
        () => {
          becameReady = true;
        },
        () => {},
      );
      await once(child, "message");
      await assert.rejects(
        waitForFixtureReady(child, "fixture.sock", {
          timeoutMilliseconds: 100,
        }),
        /Timed out waiting for Fixture Mode readiness/,
      );
      assert.equal(becameReady, false);
      child.send("complete message");
      await ready;
      child.send("finish");
      await closed;
      assert.match(output(), /output after readiness/);
    },
  );
});

test("startup failure reports the exit code and flushed stderr", async () => {
  await withPublisherProbe(
    'process.stderr.write("fixture startup failed\\n"); process.exitCode = 23;',
    async ({ ready }) => {
      await assert.rejects(
        ready,
        /exited before becoming ready \(23\).*fixture startup failed/s,
      );
    },
  );
});

test("termination before readiness reports the termination signal", async () => {
  await withPublisherProbe(
    'setInterval(() => {}, 1000); process.send("waiting");',
    async ({ child, ready }) => {
      await once(child, "message");
      child.kill("SIGTERM");
      await assert.rejects(ready, /exited before becoming ready \(SIGTERM\)/);
    },
  );
});

async function withPublisherProbe(
  source: string,
  run: (probe: {
    child: ChildProcess;
    ready: Promise<void>;
    closed: Promise<void>;
    output(): string;
  }) => Promise<void>,
): Promise<void> {
  const child = spawn(process.execPath, ["--eval", source], {
    stdio: ["ignore", "pipe", "pipe", "ipc"],
  });
  const closed = new Promise<void>((resolve) =>
    child.once("close", () => resolve()),
  );
  let output = "";
  child.stdout?.on("data", (chunk: Buffer) => {
    output += chunk.toString();
  });
  const ready = waitForFixtureReady(child, "fixture.sock");
  void ready.catch(() => {});
  try {
    await run({ child, ready, closed, output: () => output });
  } finally {
    child.kill("SIGKILL");
    await closed;
  }
}
