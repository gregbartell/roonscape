import assert from "node:assert/strict";
import test from "node:test";

import {
  startLyricFeed,
  type LyricFeedConnection,
  type LyricFeedConnectionFactory,
  type PrivateLyricEvent,
} from "../src/lyric-feed.js";

import type { LyricState } from "../src/snapshot.js";

function createBoundary() {
  const connections: Array<{
    emit(
      event: PrivateLyricEvent,
      observedNowPlayingIdentity?: string | null,
    ): void;
    stopZone(zoneId: string): void;
    disconnect(): void;
    reports: string[];
    stopped: boolean;
  }> = [];
  const schedules: Array<{ cancelled: boolean; reconnect(): void }> = [];
  const endpoints: Array<{ host: string; port: number; coreId: string }> = [];
  const factory: LyricFeedConnectionFactory = ({
    endpoint,
    expectedCoreId,
    onEvent,
    onZoneStopped,
    onDisconnect,
    onConnected,
  }) => {
    onConnected();
    endpoints.push({ ...endpoint, coreId: expectedCoreId });
    const boundary = {
      emit: onEvent,
      stopZone: onZoneStopped,
      disconnect: onDisconnect,
      reports: [] as string[],
      stopped: false,
    };
    connections.push(boundary);
    const connection: LyricFeedConnection = {
      reportViewed: (key) => boundary.reports.push(key),
      stop: () => {
        boundary.stopped = true;
      },
    };
    return connection;
  };
  const lyricStates: LyricState[] = [];
  const feed = startLyricFeed({
    endpoint: { host: "roon.local", port: 9330 },
    expectedCoreId: "core-1",
    connect: factory,
    onLyrics: (state) => lyricStates.push(state),
    scheduleReconnect: (reconnect) => {
      const scheduled = { cancelled: false, reconnect };
      schedules.push(scheduled);
      return () => {
        scheduled.cancelled = true;
      };
    },
  });
  return { connections, endpoints, feed, schedules, lyricStates };
}

test("targets only the Roon Server authorized through ordinary discovery", () => {
  const boundary = createBoundary();

  assert.deepEqual(boundary.endpoints, [
    { host: "roon.local", port: 9330, coreId: "core-1" },
  ]);
});

test("publishes only well-formed synchronized lyrics for the tracked Now Playing", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  boundary.connections[0]?.emit({
    zone_id: "zone-b",
    key: "wrong-zone-key",
    lrc: "[00:01.00]wrong zone",
  });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "untimed-key",
    lrc: null,
  });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:01.00]First\n[00:04.00]Second",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  assert.deepEqual(boundary.lyricStates, [
    "pending",
    {
      cues: [
        { atSeconds: 1, text: "First" },
        { atSeconds: 4, text: "Second" },
      ],
    },
  ]);
});

test("retains the latest initial lyric event by zone until Now Playing is known", () => {
  const boundary = createBoundary();
  boundary.connections[0]?.emit({
    zone_id: "zone-b",
    key: "zone-b-key",
    lrc: "[00:01.00]Wrong zone",
  });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:01.00]Initial cue",
  });

  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  assert.deepEqual(boundary.lyricStates, [
    "pending",
    { cues: [{ atSeconds: 1, text: "Initial cue" }] },
  ]);
});

test("waits for ordinary Now Playing to confirm an unknown key during a track transition", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  boundary.connections[0]?.emit(
    {
      zone_id: "zone-a",
      key: "track-b-key",
      lrc: "[00:01.00]Track B cue",
    },
    "track-b",
  );

  assert.deepEqual(boundary.lyricStates, ["pending"]);

  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-b" });

  assert.deepEqual(boundary.lyricStates, [
    "pending",
    { cues: [{ atSeconds: 1, text: "Track B cue" }] },
  ]);
});

test("merges another zone's event while a different zone is tracked", () => {
  const boundary = createBoundary();
  const zoneA = { zoneId: "zone-a", nowPlayingIdentity: "track-a" };
  const zoneB = { zoneId: "zone-b", nowPlayingIdentity: "track-b" };
  boundary.feed.track(zoneA, [zoneA, zoneB]);
  boundary.connections[0]?.emit({
    zone_id: "zone-b",
    key: "zone-b-key",
    lrc: "[00:02.00]Grouped-zone cue",
  });

  boundary.feed.track(zoneB, [zoneA, zoneB]);

  assert.deepEqual(boundary.lyricStates, [
    "pending",
    { cues: [{ atSeconds: 2, text: "Grouped-zone cue" }] },
  ]);
});

test("does not resurrect a pending zone event after track change or disconnect", () => {
  const boundary = createBoundary();
  const zoneA = { zoneId: "zone-a", nowPlayingIdentity: "track-a" };
  const oldZoneB = { zoneId: "zone-b", nowPlayingIdentity: "track-b-old" };
  const newZoneB = { zoneId: "zone-b", nowPlayingIdentity: "track-b-new" };
  boundary.feed.track(zoneA, [zoneA, oldZoneB]);
  boundary.connections[0]?.emit({
    zone_id: "zone-b",
    key: "old-zone-b-key",
    lrc: "[00:02.00]Stale cue",
  });

  boundary.feed.track(newZoneB, [zoneA, newZoneB]);
  assert.deepEqual(boundary.lyricStates, ["pending"]);

  boundary.feed.track(zoneA, [zoneA, oldZoneB]);
  boundary.connections[0]?.emit({
    zone_id: "zone-b",
    key: "old-zone-b-key",
    lrc: "[00:02.00]Disconnected cue",
  });
  boundary.connections[0]?.disconnect();
  boundary.feed.track(oldZoneB, [zoneA, oldZoneB]);
  assert.deepEqual(boundary.lyricStates, ["pending", "absent"]);
});

test("clears immediately and rejects late keys after track and zone changes", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:01.00]First",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-b" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:02.00]Late",
  });
  boundary.feed.track({ zoneId: "zone-b", nowPlayingIdentity: "track-b" });

  assert.deepEqual(boundary.lyricStates, [
    "pending",
    { cues: [{ atSeconds: 1, text: "First" }] },
    "pending",
  ]);
});

test("accepts a known key again only when its original track returns", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:01.00]First",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-b" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:02.00]Late",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:03.00]Returned",
  });

  assert.deepEqual(boundary.lyricStates, [
    "pending",
    { cues: [{ atSeconds: 1, text: "First" }] },
    "pending",
    { cues: [{ atSeconds: 3, text: "Returned" }] },
  ]);
});

test("reports a non-null lyric key once only after visibility", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:01.00]First",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  boundary.feed.markVisible();
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:01.00]First",
  });
  boundary.feed.markVisible();

  assert.deepEqual(boundary.connections[0]?.reports, ["track-a-key"]);
});

test("forgets key correlation when the lyric connection disconnects", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "reused-key",
    lrc: "[00:01.00]First track",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
  boundary.connections[0]?.disconnect();
  boundary.schedules[0]?.reconnect();

  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-b" });
  boundary.connections[1]?.emit({
    zone_id: "zone-a",
    key: "reused-key",
    lrc: "[00:02.00]Second track",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-b" });

  assert.deepEqual(boundary.lyricStates, [
    "pending",
    { cues: [{ atSeconds: 1, text: "First track" }] },
    "absent",
    "pending",
    { cues: [{ atSeconds: 2, text: "Second track" }] },
  ]);
});

test("view-report failure remains optional capability loss", () => {
  const factory: LyricFeedConnectionFactory = ({ onEvent, onConnected }) => {
    onConnected();
    queueMicrotask(() =>
      onEvent({
        zone_id: "zone-a",
        key: "track-a-key",
        lrc: "[00:01.00]First",
      }),
    );
    return {
      reportViewed: () => {
        throw new Error("private report failed");
      },
      stop: () => undefined,
    };
  };
  const feed = startLyricFeed({
    endpoint: { host: "roon.local", port: 9330 },
    expectedCoreId: "core-1",
    connect: factory,
    onLyrics: () => undefined,
  });
  feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  return new Promise<void>((resolve) => {
    setImmediate(() => {
      assert.doesNotThrow(() => feed.markVisible());
      feed.stop();
      resolve();
    });
  });
});

test("disconnect is optional capability loss and reconnects without retaining authorization", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
  boundary.connections[0]?.emit({
    zone_id: "zone-a",
    key: "track-a-key",
    lrc: "[00:01.00]First",
  });
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });

  boundary.connections[0]?.disconnect();
  assert.equal(boundary.lyricStates.at(-1), "absent");
  boundary.schedules[0]?.reconnect();
  assert.equal(boundary.connections.length, 2);

  boundary.feed.stop();
  assert.equal(boundary.connections[1]?.stopped, true);
});

test("a failed reconnect remains optional capability loss and retries again", () => {
  const schedules: Array<{ cancelled: boolean; reconnect(): void }> = [];
  let connectionAttempts = 0;
  let disconnect: (() => void) | undefined;
  const feed = startLyricFeed({
    endpoint: { host: "roon.local", port: 9330 },
    expectedCoreId: "core-1",
    connect: ({ onDisconnect }) => {
      connectionAttempts += 1;
      if (connectionAttempts === 2) {
        throw new Error("private reconnect failed");
      }
      disconnect = onDisconnect;
      return {
        reportViewed: () => undefined,
        stop: () => undefined,
      };
    },
    onLyrics: () => undefined,
    scheduleReconnect: (reconnect) => {
      const scheduled = { cancelled: false, reconnect };
      schedules.push(scheduled);
      return () => {
        scheduled.cancelled = true;
      };
    },
  });

  disconnect?.();
  assert.doesNotThrow(() => schedules[0]?.reconnect());
  assert.equal(connectionAttempts, 2);
  assert.equal(schedules.length, 2);

  schedules[1]?.reconnect();
  assert.equal(connectionAttempts, 3);
  feed.stop();
});

test("only a correlated observation resolves pending lyric discovery", () => {
  const boundary = createBoundary();
  const track = { zoneId: "zone-a", nowPlayingIdentity: "track-a" };
  const connection = boundary.connections[0]!;
  for (const event of [
    { key: null, lrc: null },
    { key: "untimed-key", lrc: null },
    { lrc: null },
    { key: null, lrc: "" },
    { key: null, lrc: "metadata only" },
    { key: null, lrc: "[00:01.00]  " },
    { key: null, lrc: "[00:01.00]" + "x".repeat(513) },
  ]) {
    boundary.feed.track(track);
    assert.equal(boundary.lyricStates.at(-1), "pending");
    connection.emit(
      { zone_id: track.zoneId, ...event },
      track.nowPlayingIdentity,
    );
    assert.equal(boundary.lyricStates.at(-1), "absent");
    boundary.feed.track(null);
  }
});

test("a stopped zone cannot confirm lyric absence for its next track", () => {
  const boundary = createBoundary();
  boundary.connections[0]?.emit({ zone_id: "zone-a", lrc: null }, null);
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "next" });
  assert.equal(boundary.lyricStates.at(-1), "pending");
});

test("a lost connection cannot publish observations for the current track", () => {
  const boundary = createBoundary();
  boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track" });
  const lost = boundary.connections[0]!;
  lost.disconnect();
  const event = { zone_id: "zone-a", key: "key", lrc: "[00:00.00]First" };
  lost.emit(event, "track");
  assert.equal(boundary.lyricStates.at(-1), "absent");
  boundary.schedules[0]?.reconnect();
  lost.emit(event, "track");
  assert.equal(boundary.lyricStates.at(-1), "pending");
});

test("an untimed key can confirm absence again after a track identity correction", () => {
  const boundary = createBoundary();
  const connection = boundary.connections[0]!;
  for (const identity of ["before", "corrected"]) {
    boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: identity });
    assert.equal(boundary.lyricStates.at(-1), "pending");
    connection.emit({ zone_id: "zone-a", key: "untimed", lrc: null }, identity);
    assert.equal(boundary.lyricStates.at(-1), "absent");
  }
});

test("retains incoming absence across a transport refresh of the outgoing track", () => {
  const boundary = createBoundary();
  const outgoing = { zoneId: "zone-a", nowPlayingIdentity: "outgoing" };
  const incoming = { ...outgoing, nowPlayingIdentity: "incoming" };
  const connection = boundary.connections[0]!;
  boundary.feed.track(outgoing);
  connection.emit(
    { zone_id: "zone-a", key: "outgoing-key", lrc: "[00:00.00]First" },
    outgoing.nowPlayingIdentity,
  );
  connection.emit(
    { zone_id: "zone-a", key: null, lrc: null },
    incoming.nowPlayingIdentity,
  );
  boundary.feed.track(outgoing);
  assert.deepEqual(boundary.lyricStates.at(-1), {
    cues: [{ atSeconds: 0, text: "First" }],
  });
  boundary.feed.track(incoming);
  assert.equal(boundary.lyricStates.at(-1), "absent");
});

function trackInZoneA(nowPlayingIdentity: string) {
  return { zoneId: "zone-a", nowPlayingIdentity };
}

test("retains the latest private observation as ordinary transport catches up through skipped tracks", () => {
  const boundary = createBoundary();
  boundary.feed.track(trackInZoneA("A"));
  const connection = boundary.connections[0]!;
  connection.emit({ zone_id: "zone-a", key: null, lrc: null }, "C");
  connection.emit(
    { zone_id: "zone-a", key: "D", lrc: "[00:00.00]Fourth" },
    "D",
  );
  boundary.feed.track(trackInZoneA("B"));
  assert.equal(boundary.lyricStates.at(-1), "pending");
  boundary.feed.track(trackInZoneA("C"));
  assert.equal(boundary.lyricStates.at(-1), "pending");
  boundary.feed.track(trackInZoneA("D"));
  assert.deepEqual(boundary.lyricStates.at(-1), {
    cues: [{ atSeconds: 0, text: "Fourth" }],
  });
});

test("consuming a later private observation retires skipped observations for that zone", () => {
  const boundary = createBoundary();
  const connection = boundary.connections[0]!;
  boundary.feed.track(trackInZoneA("A"));
  connection.emit({ zone_id: "zone-a", key: null, lrc: null }, "B");
  connection.emit({ zone_id: "zone-a", key: "C", lrc: "[00:00.00]Third" }, "C");
  boundary.feed.track(trackInZoneA("C"));
  boundary.feed.track(trackInZoneA("B"));
  assert.equal(boundary.lyricStates.at(-1), "pending");
});

test("a delayed private stop does not block lyrics for the current track", () => {
  const boundary = createBoundary();
  const connection = boundary.connections[0]!;
  boundary.feed.track(trackInZoneA("A"));
  boundary.feed.track(null);
  boundary.feed.track(trackInZoneA("B"));
  assert.equal(boundary.lyricStates.at(-1), "pending");

  connection.stopZone("zone-a");
  connection.emit({ zone_id: "zone-a", lrc: null }, null);
  connection.emit(
    { zone_id: "zone-a", key: "B-key", lrc: "[00:00.00]Current" },
    "B",
  );
  assert.deepEqual(boundary.lyricStates.at(-1), {
    cues: [{ atSeconds: 0, text: "Current" }],
  });
});

test("a delayed private observation for a previous track does not block confirmed absence on the current track", () => {
  const boundary = createBoundary();
  const connection = boundary.connections[0]!;
  boundary.feed.track(trackInZoneA("A"));
  boundary.feed.track(trackInZoneA("B"));
  assert.equal(boundary.lyricStates.at(-1), "pending");

  connection.emit(
    { zone_id: "zone-a", key: "A-key", lrc: "[00:00.00]Previous" },
    "A",
  );
  assert.equal(boundary.lyricStates.at(-1), "pending");

  connection.emit({ zone_id: "zone-a", key: null, lrc: null }, "B");
  assert.equal(boundary.lyricStates.at(-1), "absent");
});

test("a stop retires older observations while preserving the next private track", () => {
  const boundary = createBoundary();
  const connection = boundary.connections[0]!;
  boundary.feed.track(trackInZoneA("A"));
  connection.emit({ zone_id: "zone-a", key: null, lrc: null }, "B");
  connection.emit({ zone_id: "zone-a", lrc: null }, null);
  connection.emit({ zone_id: "zone-a", key: "C", lrc: "[00:00.00]Next" }, "C");
  boundary.feed.track(null);
  boundary.feed.track(trackInZoneA("B"));
  assert.equal(boundary.lyricStates.at(-1), "pending");
  boundary.feed.track(trackInZoneA("C"));
  assert.deepEqual(boundary.lyricStates.at(-1), {
    cues: [{ atSeconds: 0, text: "Next" }],
  });
});

test("joining another zone uses its current occurrence of a repeated track", () => {
  const boundary = createBoundary();
  const tracked = { zoneId: "X", nowPlayingIdentity: "playing" };
  const other = (nowPlayingIdentity: string) => ({
    zoneId: "Y",
    nowPlayingIdentity,
  });
  const connection = boundary.connections[0]!;
  for (const [id, lrc] of [
    ["A", null],
    ["B", null],
    ["A", "[00:00.00]Return"],
  ] as const) {
    boundary.feed.track(tracked, [tracked, other(id)]);
    connection.emit({ zone_id: "Y", key: null, lrc }, id);
  }
  boundary.feed.track(other("A"), [tracked, other("A")]);
  assert.deepEqual(boundary.lyricStates.at(-1), {
    cues: [{ atSeconds: 0, text: "Return" }],
  });
});

test("stop resets internal state without publishing absent lyrics", () => {
  for (const publishTimed of [false, true]) {
    const boundary = createBoundary();
    boundary.feed.track({ zoneId: "zone-a", nowPlayingIdentity: "track-a" });
    if (publishTimed) {
      boundary.connections[0]?.emit(
        {
          zone_id: "zone-a",
          key: "track-a-key",
          lrc: "[00:01.00]Active cue",
        },
        "track-a",
      );
    }
    const publishedBeforeStop = [...boundary.lyricStates];

    boundary.feed.stop();

    assert.deepEqual(boundary.lyricStates, publishedBeforeStop);
    assert.equal(boundary.connections[0]?.stopped, true);
    assert.deepEqual(boundary.feed.diagnosticState(), {
      connection: "unavailable",
      tracked: { zoneId: "zone-a", nowPlayingIdentity: "track-a" },
      timeline: null,
      observation: { unavailable: "no accepted lyric input" },
      pending: [],
    });
  }
});
