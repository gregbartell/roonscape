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
const identityFields = new Set([
  "outputLabel",
  "output",
  "zoneLabel",
  "zone",
  "separator",
]);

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
      const identity = event.values.sprites.filter((sprite) =>
        identityFields.has(sprite.field),
      );
      const cue = sprites.find((sprite) => sprite.fade_bottom > 0);
      return [
        {
          time: event.frameTimeMicros,
          progressY: progress.bounds.y,
          lyricBottom: cue ? cue.clip.y + cue.clip.height : undefined,
          lyricAlpha: Math.max(
            0,
            ...sprites
              .filter((sprite) => sprite.fade_bottom > 0)
              .map((sprite) => sprite.color.alpha),
          ),
          alpha: Math.max(
            0,
            ...identity.map((sprite) => sprite.geometry.color.alpha),
          ),
          fullIdentity:
            identity.length === identityFields.size &&
            identity.every((sprite) => sprite.geometry.color.alpha === 1),
          animating: animationStates.get(event.frame),
        },
      ];
    });
}

function receivedMicrosFor(events, revision) {
  const received = events.find(
    (event) =>
      event.event === "snapshot-received" && event.revision === revision,
  );
  assert.ok(received, `Renderer has not received revision ${revision}`);
  return received.receivedMicros;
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
      const received = receivedMicrosFor(events, 1);
      assert.ok(
        events.some(
          (event) =>
            event.source === "composition-painted" &&
            event.frameTimeMicros >= received,
        ),
      );
    });
    publisher.publish(paused);

    const hidden = await observe(
      "identity row to hide in a settled Paused presentation",
      (events) => {
        const frames = nowPlayingFrames(events);
        const first = frames.find((frame) => frame.fullIdentity);
        assert.ok(first);
        const settled = frames.find(
          (frame) => frame.fullIdentity && !frame.animating,
        );
        assert.ok(settled);
        const end = frames.find(
          (frame) =>
            frame.time > settled.time &&
            frame.alpha === 0 &&
            frame.progressY > settled.progressY &&
            !frame.animating,
        );
        assert.ok(end);
        return { first, settled, end, frames };
      },
      16_000,
    );

    const age = (frame) => (frame.time - hidden.first.time) / 1_000_000;
    const hiding = hidden.frames.filter(
      (frame) =>
        frame.time >= hidden.settled.time && frame.time <= hidden.end.time,
    );
    const raisedY = hidden.settled.progressY;
    const loweredY = hidden.end.progressY;
    assert.ok(loweredY - raisedY > 18);
    assert.ok(
      hiding.every((frame) => frame.alpha === 0 || frame.progressY === raisedY),
    );
    assert.ok(age(hidden.end) >= (reduced ? 9.5 : 10.9));
    const clearance = hidden.settled.progressY - hidden.settled.lyricBottom;
    assert.ok(clearance > 0);
    for (const frame of hiding) {
      assert.ok(
        Math.abs(frame.progressY - frame.lyricBottom - clearance) < 0.01,
      );
    }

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
        hiding.every(
          (frame) =>
            !frame.animating &&
            ((frame.alpha === 0 && frame.progressY === loweredY) ||
              (frame.alpha === 1 && frame.progressY === raisedY)),
        ),
      );
    } else {
      await checkLiveRename({
        publisher,
        paused,
        observe,
        hiding,
        raisedY,
        loweredY,
        lyricAlpha: hidden.settled.lyricAlpha,
      });
    }
    const idleRevision = reduced ? 3 : 4;
    publisher.publish(await fixture("stopped", idleRevision));
    await observe("the Idle presentation", (events) => {
      const received = receivedMicrosFor(events, idleRevision);
      assert.ok(
        events.some(
          (event) =>
            event.source === "composition-painted" &&
            event.frameTimeMicros >= received &&
            event.values.sprites.length > 0 &&
            !event.values.sprites.some(
              (sprite) => sprite.geometry.kind === progressSpriteKind,
            ),
        ),
      );
    });
    publisher.publish({ ...paused, revision: idleRevision + 1 });
    await observe(
      "Now Playing to enter directly in the raised position",
      (events) => {
        const received = receivedMicrosFor(events, idleRevision + 1);
        const first = nowPlayingFrames(events).find(
          (frame) => frame.time >= received,
        );
        assert.ok(first);
        assert.equal(first.progressY, raisedY);
        assert.ok(first.fullIdentity);
        if (reduced) assert.equal(first.animating, false);
      },
    );
  } finally {
    try {
      await publisher?.close();
    } finally {
      await session.close();
    }
  }
}

async function checkLiveRename({
  publisher,
  paused,
  observe,
  hiding,
  raisedY,
  loweredY,
  lyricAlpha,
}) {
  assert.ok(
    hiding.some(
      (frame) => frame.animating && frame.alpha > 0 && frame.alpha < 1,
    ),
  );
  assert.ok(
    hiding.some(
      (frame) =>
        frame.animating &&
        frame.progressY > raisedY &&
        frame.progressY < loweredY,
    ),
  );

  publisher.publish({
    ...paused,
    revision: 3,
    trackedZone: { ...paused.trackedZone, name: "Living Room + Kitchen" },
  });
  const showing = await observe(
    "the footer to rise and reveal the renamed Tracked Zone",
    (events) => {
      const received = receivedMicrosFor(events, 3);
      const frames = nowPlayingFrames(events).filter(
        (frame) => frame.time >= received,
      );
      assert.ok(frames.some((frame) => frame.fullIdentity && !frame.animating));
      return frames;
    },
  );
  const sliding = showing.find(
    (frame) =>
      frame.animating &&
      frame.alpha === 0 &&
      frame.progressY > raisedY &&
      frame.progressY < loweredY,
  );
  assert.ok(sliding);
  assert.ok(
    showing.some(
      (frame) =>
        frame.time > sliding.time &&
        frame.animating &&
        frame.alpha > 0 &&
        frame.alpha < 1,
    ),
  );
  assert.ok(
    showing.every((frame) => frame.alpha === 0 || frame.progressY === raisedY),
  );
  assert.ok(showing.at(-1).time - showing[0].time >= 900_000);
  assert.ok(lyricAlpha > 0);
  assert.ok(showing.every((frame) => frame.lyricAlpha === lyricAlpha));
}

test("settled Paused wakes for the footer motion and a live Tracked Zone name change", async () => {
  await checkIdentityRow(false);
});

test("reduced animation snaps the footer and raises it on entry from Idle", async () => {
  await checkIdentityRow(true);
});
