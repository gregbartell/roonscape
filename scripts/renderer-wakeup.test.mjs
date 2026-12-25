import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { describe, test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

import { startSnapshotPublisher } from "../src/bridge/dist/src/fixture-publisher.js";
import { createNativeSession } from "./native-session.mjs";
import { waitFor } from "./process-harness.mjs";

const repository = fileURLToPath(new URL("..", import.meta.url));
const rendererPath = path.join(repository, "target/debug/roonscape-renderer");
const progressSpriteKind = 4;
// The first paint of a presentation compiles its shaders, so its duration
// depends on competing load. No test here measures it.
const firstPaintMilliseconds = 60_000;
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

// A new name restarts the identity row's ten-second hold. Without that, a slow
// earlier phase lets the row fade during a later quiet window.
function renamedTrackedZone(snapshot) {
  return { ...snapshot.trackedZone, name: "Living Room + Kitchen" };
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
          artWidth: event.values.graphics.at(-1)?.geometry.artwork_bounds.width,
          background: event.values.graphics.at(-1)?.pigmentCurrents,
          backgroundWeight: event.values.graphics.at(-1)?.geometry.weight,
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

function assertStatusScreenPainted(events, revision) {
  const received = receivedMicrosFor(events, revision);
  assert.ok(
    events.some(
      (event) =>
        event.source === "composition-painted" &&
        event.frameTimeMicros >= received &&
        event.values.sprites.length > 0 &&
        event.values.graphics.at(-1)?.geometry.artwork_bounds.width === 0,
    ),
  );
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

async function withRenderer(initial, reduced, check, inactivityGrace) {
  const session = await createNativeSession({ width: 1280, height: 720 });
  const evidencePath = path.join(session.runtimeDirectory, "animation.jsonl");
  const socketPath = path.join(session.runtimeDirectory, "snapshot.sock");
  let publisher;
  try {
    const configuration = JSON.parse(
      await readFile(session.configurationPath, "utf8"),
    );
    // The default 20-second Pixel Shift would glide into a quiet window when
    // startup is slow.
    configuration.oledProtection.pixelShiftCadenceSeconds = 3600;
    if (inactivityGrace !== undefined) {
      configuration.oledProtection.inactivityGracePeriodSeconds =
        inactivityGrace;
    }
    await writeFile(session.configurationPath, JSON.stringify(configuration));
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

    await observe(
      "the first painted Playback Snapshot",
      (events) => {
        const received = receivedMicrosFor(events, initial.revision);
        assert.ok(
          events.some(
            (event) =>
              event.source === "composition-painted" &&
              event.frameTimeMicros >= received,
          ),
        );
      },
      firstPaintMilliseconds,
    );
    await check({ publisher, observe, evidencePath });
  } finally {
    try {
      await publisher?.close();
    } finally {
      await session.close();
    }
  }
}

async function checkIdentityRow(reduced) {
  const statusScreen = await fixture(reduced ? "loading-empty" : "stopped", 3);
  const paused = await fixture("lyrics-reel-lift-tour-paused", 4);
  await withRenderer({ ...statusScreen, revision: 1 }, reduced, check);

  async function check({ publisher, observe, evidencePath }) {
    // Paint the transitions in both directions before the measured entry, which
    // otherwise includes compiling their shaders.
    publisher.publish({ ...paused, revision: 2 });
    await observe(
      "a settled Now Playing Screen before entry",
      (events) =>
        assert.ok(
          nowPlayingFrames(events).some((frame) => frame.animating === false),
        ),
      firstPaintMilliseconds,
    );
    publisher.publish(statusScreen);
    await observe(
      "the Status Screen before entry",
      (events) => assertStatusScreenPainted(events, statusScreen.revision),
      firstPaintMilliseconds,
    );
    publisher.publish(paused);

    const hidden = await observe(
      "identity row to hide in a settled Paused presentation",
      (events) => {
        const received = receivedMicrosFor(events, paused.revision);
        const frames = nowPlayingFrames(events).filter(
          (frame) => frame.time >= received,
        );
        const first = frames.find((frame) => frame.fullIdentity);
        assert.ok(first);
        const settled = frames.find(
          (frame) => frame.fullIdentity && !frame.animating,
        );
        assert.ok(settled);
        if (reduced) assert.equal(settled.background, undefined);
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
    const idleRevision = reduced ? 5 : 6;
    publisher.publish(await fixture("stopped", idleRevision));
    // While Idle is prepared, the departing Now Playing Screen keeps its artwork
    // but not its progress. Publishing then would supersede Idle unseen.
    await observe("the Idle presentation", (events) =>
      assertStatusScreenPainted(events, idleRevision),
    );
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
    revision: 5,
    trackedZone: renamedTrackedZone(paused),
  });
  const showing = await observe(
    "the footer to rise and reveal the renamed Tracked Zone",
    (events) => {
      const received = receivedMicrosFor(events, 5);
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

// Each test owns its Renderer and display, and mostly waits for a timed hold.
describe("Renderer wakeups", { concurrency: 5 }, () => {
  test("settled Paused wakes for the footer motion and a live Tracked Zone name change", async () => {
    await checkIdentityRow(false);
  });

  test("reduced animation snaps the footer and raises it on entry from Idle", async () => {
    await checkIdentityRow(true);
  });

  test("Pigment Currents animate at the end of a track and sleep through inactivity dimming", async () => {
    const playing = await fixture("playing", 1);
    playing.timing.position.seconds = playing.timing.durationSeconds;
    await withRenderer(playing, false, check, 4);

    async function check({ publisher, observe, evidencePath }) {
      const running = await observe(
        "Pigment Currents advancing during Playing",
        (events) => {
          const frames = nowPlayingFrames(events);
          const first = frames.find((frame) => frame.background);
          assert.ok(first);
          const later = frames.find(
            (frame) =>
              frame.background?.live > 0.99 &&
              frame.background.seconds > first.background.seconds + 1,
          );
          assert.ok(later?.animating);
          return later;
        },
        10_000,
      );

      publisher.publish({
        ...playing,
        revision: 2,
        playback: "paused",
        trackedZone: renamedTrackedZone(playing),
      });
      const { received, settled, dimmed } = await observe(
        "Pigment Currents to settle before the Renderer dims",
        (events) => {
          const received = receivedMicrosFor(events, 2);
          const paused = nowPlayingFrames(events).filter(
            (frame) => frame.time >= received,
          );
          assert.ok(
            paused.some(
              (frame) =>
                frame.animating &&
                frame.background?.live > 0.01 &&
                frame.background.live < 0.9,
            ),
          );
          const settled = paused.find(
            (frame) => frame.background?.live === 0 && !frame.animating,
          );
          const dimmed = paused.find((frame) => frame.backgroundWeight < 1);
          assert.ok(settled && dimmed);
          return { received, settled, dimmed };
        },
        10_000,
      );
      assert.ok(
        settled.time - received >= 1_800_000 &&
          settled.time - received < 3_300_000,
      );
      assert.ok(settled.background.seconds > running.background.seconds);
      assert.deepEqual(dimmed.background, settled.background);
      assert.equal(dimmed.animating, false);
      await delay(500);
      const events = await readEvidence(evidencePath);
      assertQuietPaints(
        events,
        settled.time + 100_000,
        dimmed.time,
        "after Pigment Currents settle",
      );
      assertQuietPaints(
        events,
        dimmed.time,
        dimmed.time + 450_000,
        "during inactivity dimming",
      );
    }
  });

  for (const reduced of [false, true]) {
    test(`Paused wakes at lyric-discovery expiry with reduced animation ${reduced}`, async () => {
      const outgoing = await fixture("lyrics-reel-lift-tour-paused", 1);
      const incoming = await fixture("paused", 2);
      incoming.nowPlaying.title = "Next track";
      incoming.trackedZone = renamedTrackedZone(incoming);
      await withRenderer(outgoing, reduced, async ({ publisher, observe }) => {
        const compactArtworkWidth = await observe(
          "settled Lyrics Layout",
          (events) => {
            const settled = nowPlayingFrames(events).find(
              (frame) => frame.lyricAlpha > 0 && frame.animating === false,
            );
            assert.ok(settled);
            return settled.artWidth;
          },
          10_000,
        );
        publisher.publish(incoming);
        await observe(
          "ordinary Now Playing Screen after lyric discovery",
          (events) => {
            const received = receivedMicrosFor(events, incoming.revision);
            const frames = nowPlayingFrames(events).filter(
              (frame) => frame.time >= received,
            );
            const held = frames.find(
              (frame) =>
                frame.lyricAlpha === 0 &&
                frame.artWidth === compactArtworkWidth &&
                frame.animating === false,
            );
            assert.ok(held, "inherited compact artwork while waiting");
            const settled = frames.find(
              (frame) =>
                frame.time > held.time &&
                frame.artWidth > compactArtworkWidth &&
                frame.animating === false,
            );
            assert.ok(settled, "ordinary artwork after expiry");
            // The exit transition starts before its artwork visibly moves.
            const exitStart =
              frames.find(
                (frame) => frame.time > held.time && frame.animating,
              ) ?? settled;
            const moving = frames.filter(
              (frame) =>
                frame.artWidth > compactArtworkWidth &&
                frame.artWidth < settled.artWidth,
            );
            assert.equal(moving.length > 0, !reduced);
            const firstExit = moving[0] ?? settled;
            assert.ok(exitStart.time - received >= 3_000_000);
            assert.ok(firstExit.time >= exitStart.time);
            assert.ok(firstExit.time - held.time < 3_500_000);
            assertQuietPaints(
              events,
              held.time + 100_000,
              exitStart.time,
              "during lyric discovery",
            );
          },
          8_000,
        );
      });
    });
  }
});
