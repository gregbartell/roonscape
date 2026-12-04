import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

import { startSnapshotPublisher } from "../src/bridge/dist/src/fixture-publisher.js";
import { createNativeSession } from "./native-session.mjs";
import { waitFor } from "./process-harness.mjs";

const repository = fileURLToPath(new URL("..", import.meta.url));
const rendererPath = path.join(repository, "target/debug/roonscape-renderer");
const progressSpriteKind = 4;

async function fixture(name, revision) {
  const source = await readFile(
    path.join(repository, `src/shared/fixtures/${name}.json`),
    "utf8",
  );
  return { ...JSON.parse(source), revision };
}

async function readEvidence(evidencePath) {
  const source = await readFile(evidencePath, "utf8");
  return source
    .split("\n")
    .slice(0, -1)
    .map((line) => JSON.parse(line));
}

function nowPlayingFrames(events) {
  const animationStates = new Map(
    events
      .filter((event) => event.source === "scheduled-update")
      .map((event) => [event.frame, event.values.animationActive]),
  );
  return events
    .filter((event) => event.source === "composition-painted")
    .flatMap((event) => {
      const sprites = event.values.sprites.map((sprite) => sprite.geometry);
      const progress = sprites.find(
        (sprite) => sprite.kind === progressSpriteKind,
      );
      if (!progress) return [];
      const identity = sprites.filter(
        (sprite) => sprite.bounds.y > progress.bounds.y + 60,
      );
      return [
        {
          time: event.frameTimeMicros,
          progressY: progress.bounds.y,
          alpha: Math.max(0, ...identity.map((sprite) => sprite.color.alpha)),
          fullIdentity:
            identity.length === 5 &&
            identity.every((sprite) => sprite.color.alpha === 1),
          animating: animationStates.get(event.frame),
        },
      ];
    });
}

function assertQuietPaints(events, from, until, phase) {
  const paints = events.filter(
    (event) =>
      event.source === "composition-painted" &&
      event.frameTimeMicros >= from &&
      event.frameTimeMicros < until,
  );
  assert.ok(paints.length <= 3, `Unexpected ${paints.length} paints ${phase}`);
}

async function checkIdentityRow(reduced) {
  const session = await createNativeSession({ width: 1280, height: 720 });
  const evidencePath = path.join(session.runtimeDirectory, "animation.jsonl");
  const socketPath = path.join(session.runtimeDirectory, "snapshot.sock");
  let publisher;
  try {
    const initial = await fixture(reduced ? "loading-empty" : "stopped", 1);
    const paused = await fixture("lyrics-reel-lift-tour-paused", 2);
    publisher = await startSnapshotPublisher(initial, socketPath);
    const renderer = session.startProcess(
      rendererPath,
      ["--config", session.configurationPath],
      {
        ROONSCAPE_SOCKET: socketPath,
        ROONSCAPE_CAPTURE_VIEWPORT: "1280x720",
        ROONSCAPE_CAPTURE_TYPOGRAPHY: "fallback",
        ROONSCAPE_CAPTURE_REDUCED_ANIMATION: reduced ? "1" : "0",
        ROONSCAPE_ANIMATION_EVIDENCE: evidencePath,
      },
    );
    await renderer.spawned;
    const observe = (description, inspect, timeoutMilliseconds) =>
      waitFor(
        async () => inspect(await readEvidence(evidencePath)),
        renderer,
        description,
        { timeoutMilliseconds },
      );

    await observe("initial Full-field Presentation", (events) => {
      const received = events.find(
        (event) => event.event === "snapshot-received" && event.revision === 1,
      );
      assert.ok(
        events.some(
          (event) =>
            event.source === "composition-painted" &&
            event.frameTimeMicros >= received?.receivedMicros,
        ),
      );
    });
    publisher.publish(paused);

    const hidden = await observe(
      "identity row to hide in a settled Paused presentation",
      (events) => {
        const frames = nowPlayingFrames(events);
        const first = frames.find((frame) => frame.alpha > 0);
        assert.ok(first);
        const settled = frames.find(
          (frame) => frame.fullIdentity && !frame.animating,
        );
        assert.ok(settled);
        const end = frames.find(
          (frame) => frame.time > settled.time && frame.alpha === 0,
        );
        assert.ok(end);
        return { first, settled, end, frames };
      },
      16_000,
    );

    const age = (frame) => (frame.time - hidden.first.time) / 1_000_000;
    const fade = hidden.frames.filter(
      (frame) =>
        frame.time >= hidden.settled.time && frame.time <= hidden.end.time,
    );
    assert.ok(
      fade.every((frame) => frame.progressY === hidden.settled.progressY),
    );
    assert.ok(
      fade.every(
        (frame) => age(frame) < 1 || age(frame) >= 9.5 || !frame.animating,
      ),
    );
    assert.ok(age(hidden.end) >= (reduced ? 9.5 : 10.5));
    assert.equal(hidden.end.animating, false);

    await delay(600);
    const events = await readEvidence(evidencePath);
    assertQuietPaints(
      events,
      hidden.first.time + 2_000_000,
      hidden.first.time + 9_500_000,
      "during the hold",
    );
    assertQuietPaints(
      events,
      hidden.end.time + 100_000,
      hidden.end.time + 500_000,
      "after the row hides",
    );

    if (reduced) {
      assert.ok(
        fade.every(
          (frame) =>
            !frame.animating && (frame.alpha === 0 || frame.alpha === 1),
        ),
      );
      return;
    }
    assert.ok(
      fade.some(
        (frame) => frame.animating && frame.alpha > 0 && frame.alpha < 1,
      ),
    );

    publisher.publish(await fixture("output-unavailable", 3));
    publisher.publish({ ...paused, revision: 4 });
    await observe("identity row to reappear after a brief outage", (events) => {
      const outage = events.find(
        (event) => event.event === "snapshot-received" && event.revision === 3,
      );
      const received = events.find(
        (event) => event.event === "snapshot-received" && event.revision === 4,
      );
      assert.ok(outage);
      assert.ok(received);
      assert.ok(received.receivedMicros - outage.receivedMicros < 225_000);
      assert.ok(
        nowPlayingFrames(events).some(
          (frame) =>
            frame.time >= received.receivedMicros && frame.fullIdentity,
        ),
      );
    });
  } finally {
    try {
      await publisher?.close();
    } finally {
      await session.close();
    }
  }
}

test("settled Paused wakes for the identity fade and recovers after a brief outage", async () => {
  await checkIdentityRow(false);
});

test("settled Paused hides the identity row directly with reduced animation", async () => {
  await checkIdentityRow(true);
});
