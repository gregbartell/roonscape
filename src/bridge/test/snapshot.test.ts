import assert from "node:assert/strict";
import test from "node:test";

import { Ajv2020 } from "ajv/dist/2020.js";

import {
  loadSnapshot,
  timedLyrics,
  validateSnapshot,
} from "../src/snapshot.js";
import {
  MAX_LYRIC_CUE_CODE_POINTS,
  MAX_LYRIC_CUES,
  MAX_LYRIC_TOTAL_CODE_POINTS,
} from "../src/synchronized-lyrics.js";

test("concurrent validation compiles the snapshot schema once", async (t) => {
  const { loadSnapshot } = await importUncachedSnapshotModule("concurrent");
  const compile = t.mock.method(Ajv2020.prototype, "compile");

  await Promise.all([
    loadSnapshot("src/shared/fixtures/playing.json"),
    loadSnapshot("src/shared/fixtures/paused.json"),
    loadSnapshot("src/shared/fixtures/light-artwork.json"),
  ]);

  assert.equal(compile.mock.callCount(), 1);
});

test("a failed schema load is retried by the next validation", async (t) => {
  const { loadSnapshot } = await importUncachedSnapshotModule("retry");
  const compile = t.mock.method(Ajv2020.prototype, "compile");
  compile.mock.mockImplementationOnce(() => {
    throw new Error("schema unavailable");
  });

  await assert.rejects(
    loadSnapshot("src/shared/fixtures/playing.json"),
    /schema unavailable/,
  );
  await assert.doesNotReject(loadSnapshot("src/shared/fixtures/playing.json"));
});

test("accepts supported timing shapes and rejects invalid timing", async () => {
  const base = {
    schemaVersion: 5,
    revision: 1,
    availability: "available",
    playback: "playing",
    trackedOutput: { name: "Speaker System" },
    trackedZone: { id: "zone-living-room", name: "Living Room" },
    nowPlaying: { title: "A Moment Apart", artist: "ODESZA", album: null },
    artwork: null,
    lyrics: "absent",
  } as const;

  for (const timing of [
    null,
    {
      position: {
        seconds: 42,
        sampledAt: "2026-09-02T20:15:00Z",
      },
      durationSeconds: 180,
    },
    {
      position: {
        seconds: 42,
        sampledAt: "2026-09-02T20:15:00Z",
      },
      durationSeconds: null,
    },
    { position: null, durationSeconds: 180 },
  ]) {
    await assert.doesNotReject(validateSnapshot({ ...base, timing }));
  }

  for (const candidate of [
    { ...base, timing: { position: null, durationSeconds: null } },
    {
      ...base,
      timing: {
        position: { seconds: -1, sampledAt: "2026-09-02T20:15:00Z" },
        durationSeconds: 180,
      },
    },
    {
      ...base,
      timing: {
        position: { seconds: 1, sampledAt: "not-a-date" },
        durationSeconds: 180,
      },
    },
    { ...base, timing: { position: null, durationSeconds: 0 } },
  ]) {
    await assert.rejects(
      validateSnapshot(candidate),
      /Invalid playback snapshot/,
    );
  }
});

test("accepts a bounded normalized synchronized lyric timeline", async () => {
  const snapshot = await validateSnapshot({
    schemaVersion: 5,
    revision: 1,
    availability: "available",
    playback: "playing",
    trackedOutput: { name: "Speaker System" },
    trackedZone: { id: "zone-living-room", name: "Living Room" },
    nowPlaying: { title: "A Moment Apart", artist: "ODESZA", album: null },
    timing: {
      position: {
        seconds: 1,
        sampledAt: "2026-08-15T19:20:00Z",
      },
      durationSeconds: 120,
    },
    artwork: null,
    lyrics: { cues: [{ atSeconds: 1.2, text: "月へ 🌙" }] },
  });

  assert.equal(timedLyrics(snapshot.lyrics)?.cues[0]?.text, "月へ 🌙");
});

test("rejects synchronized lyric timelines beyond defensive bounds", async () => {
  const base = {
    schemaVersion: 5,
    revision: 1,
    availability: "available",
    playback: "playing",
    trackedOutput: { name: "Speaker System" },
    trackedZone: { id: "zone-living-room", name: "Living Room" },
    nowPlaying: { title: "A Moment Apart", artist: null, album: null },
    timing: {
      position: {
        seconds: 1,
        sampledAt: "2026-08-15T19:20:00Z",
      },
      durationSeconds: 120,
    },
    artwork: null,
  } as const;

  const atCueLimit = await validateSnapshot({
    ...base,
    lyrics: {
      cues: Array.from({ length: 1_024 }, (_, index) => ({
        atSeconds: index,
        text: index % 2 === 0 ? "cue" : "",
      })),
    },
  });
  assert.equal(timedLyrics(atCueLimit.lyrics)?.cues.length, 1_024);

  await assert.rejects(
    validateSnapshot({
      ...base,
      lyrics: {
        cues: Array.from({ length: 1_025 }, (_, index) => ({
          atSeconds: index,
          text: "cue",
        })),
      },
    }),
    /Invalid playback snapshot/,
  );
  await assert.rejects(
    validateSnapshot({
      ...base,
      lyrics: {
        cues: [
          { atSeconds: 1, text: "x".repeat(MAX_LYRIC_CUE_CODE_POINTS + 1) },
        ],
      },
    }),
    /Invalid playback snapshot/,
  );
  await assert.rejects(
    validateSnapshot({
      ...base,
      lyrics: {
        cues: Array.from({ length: MAX_LYRIC_CUES }, (_, index) => ({
          atSeconds: index,
          text: "x".repeat(
            Math.ceil(MAX_LYRIC_TOTAL_CODE_POINTS / MAX_LYRIC_CUES) + 1,
          ),
        })),
      },
    }),
    /total text exceeds/,
  );
});

test("rejects unordered or duplicate normalized lyric cue timestamps", async () => {
  const base = {
    schemaVersion: 5,
    revision: 1,
    availability: "available",
    playback: "playing",
    trackedOutput: { name: "Speaker System" },
    trackedZone: { id: "zone-living-room", name: "Living Room" },
    nowPlaying: { title: "A Moment Apart", artist: null, album: null },
    timing: {
      position: {
        seconds: 1,
        sampledAt: "2026-08-15T19:20:00Z",
      },
      durationSeconds: 120,
    },
    artwork: null,
  } as const;

  for (const cues of [
    [
      { atSeconds: 2, text: "Second" },
      { atSeconds: 1, text: "First" },
    ],
    [
      { atSeconds: 1, text: "First" },
      { atSeconds: 1, text: "Replacement" },
    ],
  ]) {
    await assert.rejects(
      validateSnapshot({ ...base, lyrics: { cues } }),
      /strictly increasing/,
    );
  }
});

test("loads the shared Playing fixture as a complete snapshot", async () => {
  const snapshot = await loadSnapshot("src/shared/fixtures/playing.json");

  assert.deepEqual(snapshot, {
    schemaVersion: 5,
    revision: 7,
    availability: "available",
    playback: "playing",
    trackedOutput: { name: "Speaker System" },
    trackedZone: { id: "zone-living-room", name: "Living Room" },
    nowPlaying: {
      title: "Last Light on Phobos",
      artist: "Evelyn Lark & The Orbital Choir",
      album: "Signals from the Quiet Sea",
    },
    timing: {
      position: {
        seconds: 171,
        sampledAt: "2026-08-15T19:20:00Z",
      },
      durationSeconds: 266,
    },
    artwork: {
      revision: 3,
      path: "src/shared/fixtures/artwork/playing.jpg",
    },
    lyrics: "absent",
  });
});

test("keeps the selected fictional release coherent across related fixtures", async () => {
  const expected = {
    title: "Last Light on Phobos",
    artist: "Evelyn Lark & The Orbital Choir",
    album: "Signals from the Quiet Sea",
    trackedOutput: { name: "Speaker System" },
    trackedZone: { id: "zone-living-room", name: "Living Room" },
  };
  const relatedFixtures = [
    "playing.json",
    "paused.json",
    "loading.json",
    "missing-artwork.json",
    "artwork-revision-changed.json",
  ];

  for (const fixtureName of relatedFixtures) {
    const snapshot = await loadSnapshot(`src/shared/fixtures/${fixtureName}`);

    assert.deepEqual(snapshot.nowPlaying, {
      title: expected.title,
      artist: expected.artist,
      album: expected.album,
    });
    assert.deepEqual(snapshot.trackedOutput, expected.trackedOutput);
    assert.deepEqual(snapshot.trackedZone, expected.trackedZone);
  }

  const missingArtist = await loadSnapshot(
    "src/shared/fixtures/missing-artist.json",
  );
  assert.deepEqual(missingArtist.nowPlaying, {
    title: expected.title,
    artist: null,
    album: expected.album,
  });

  const missingAlbum = await loadSnapshot(
    "src/shared/fixtures/missing-album.json",
  );
  assert.deepEqual(missingAlbum.nowPlaying, {
    title: expected.title,
    artist: expected.artist,
    album: null,
  });

  const missingDetails = await loadSnapshot(
    "src/shared/fixtures/missing-metadata.json",
  );
  assert.deepEqual(missingDetails.nowPlaying, {
    title: expected.title,
    artist: null,
    album: null,
  });
});

test("uses the reference timing sample unless timing is the named edge", async () => {
  for (const fixtureName of [
    "playing.json",
    "paused.json",
    "loading.json",
    "missing-metadata.json",
    "missing-artist.json",
    "missing-album.json",
    "missing-artwork.json",
    "artwork-revision-changed.json",
    "long-metadata.json",
    "extreme-metadata.json",
  ]) {
    const snapshot = await loadSnapshot(`src/shared/fixtures/${fixtureName}`);

    assert.deepEqual(
      snapshot.timing === null
        ? null
        : {
            positionSeconds: snapshot.timing.position?.seconds,
            durationSeconds: snapshot.timing.durationSeconds,
          },
      { positionSeconds: 171, durationSeconds: 266 },
    );
  }
});

test("loads missing artwork and artwork revision fixtures", async () => {
  const missingArtwork = await loadSnapshot(
    "src/shared/fixtures/missing-artwork.json",
  );
  const revisedArtwork = await loadSnapshot(
    "src/shared/fixtures/artwork-revision-changed.json",
  );

  assert.equal(missingArtwork.artwork, null);
  assert.deepEqual(revisedArtwork.artwork, {
    revision: 9,
    path: "src/shared/fixtures/artwork/revised.jpg",
  });
  assert.equal(revisedArtwork.revision, 9);
});

test("loads the light-artwork visual acceptance fixture", async () => {
  const snapshot = await loadSnapshot("src/shared/fixtures/light-artwork.json");

  assert.deepEqual(snapshot.artwork, {
    revision: 20,
    path: "src/shared/fixtures/artwork/light.jpg",
  });
  assert.deepEqual(snapshot.nowPlaying, {
    title: "Last Light on Phobos",
    artist: "Evelyn Lark & The Orbital Choir",
    album: "Signals from the Quiet Sea",
  });
});

test("loads the typography glyph-fallback visual acceptance fixture", async () => {
  const snapshot = await loadSnapshot(
    "src/shared/fixtures/glyph-fallback.json",
  );

  assert.equal(snapshot.nowPlaying?.album, "Signals from the Quiet Sea — 月");
  assert.deepEqual(snapshot.artwork, {
    revision: 3,
    path: "src/shared/fixtures/artwork/playing.jpg",
  });
});

test("loads missing, long, and extreme metadata fixtures without inventing values", async () => {
  const missing = await loadSnapshot(
    "src/shared/fixtures/missing-metadata.json",
  );
  const missingArtist = await loadSnapshot(
    "src/shared/fixtures/missing-artist.json",
  );
  const missingAlbum = await loadSnapshot(
    "src/shared/fixtures/missing-album.json",
  );
  const long = await loadSnapshot("src/shared/fixtures/long-metadata.json");
  const extreme = await loadSnapshot(
    "src/shared/fixtures/extreme-metadata.json",
  );

  assert.deepEqual(missing.nowPlaying, {
    title: "Last Light on Phobos",
    artist: null,
    album: null,
  });
  assert.equal(missingArtist.nowPlaying?.artist, null);
  assert.equal(missingArtist.nowPlaying?.album, "Signals from the Quiet Sea");
  assert.equal(
    missingAlbum.nowPlaying?.artist,
    "Evelyn Lark & The Orbital Choir",
  );
  assert.equal(missingAlbum.nowPlaying?.album, null);
  assert.ok((long.nowPlaying?.title?.length ?? 0) > 80);
  assert.ok((long.nowPlaying?.artist?.length ?? 0) > 80);
  assert.ok((long.nowPlaying?.album?.length ?? 0) > 80);
  assert.ok((extreme.nowPlaying?.title?.length ?? 0) > 250);
});

test("metadata-only edge fixtures retain the reference artwork", async () => {
  const referenceArtwork = {
    revision: 3,
    path: "src/shared/fixtures/artwork/playing.jpg",
  };

  for (const fixtureName of ["long-metadata.json", "extreme-metadata.json"]) {
    const snapshot = await loadSnapshot(`src/shared/fixtures/${fixtureName}`);

    assert.deepEqual(snapshot.artwork, referenceArtwork);
  }
});

test("loads non-square artwork and long identity edge-case fixtures", async () => {
  const nonSquareArtwork = await loadSnapshot(
    "src/shared/fixtures/non-square-artwork.json",
  );
  const longIdentities = await loadSnapshot(
    "src/shared/fixtures/long-identities.json",
  );
  const blankOptionalMetadata = await loadSnapshot(
    "src/shared/fixtures/blank-optional-metadata.json",
  );

  assert.deepEqual(nonSquareArtwork.artwork, {
    revision: 19,
    path: "src/shared/fixtures/artwork/non-square.jpg",
  });
  assert.deepEqual(nonSquareArtwork.nowPlaying, {
    title: "Last Light on Phobos",
    artist: "Evelyn Lark & The Orbital Choir",
    album: "Signals from the Quiet Sea",
  });
  assert.ok((longIdentities.trackedOutput?.name.length ?? 0) > 80);
  assert.ok((longIdentities.trackedZone?.name.length ?? 0) > 80);
  assert.deepEqual(longIdentities.nowPlaying, nonSquareArtwork.nowPlaying);
  for (const snapshot of [
    nonSquareArtwork,
    longIdentities,
    blankOptionalMetadata,
  ]) {
    assert.deepEqual(snapshot.timing, {
      position: {
        seconds: 171,
        sampledAt: "2026-08-15T19:20:00Z",
      },
      durationSeconds: 266,
    });
  }
  assert.deepEqual(blankOptionalMetadata.nowPlaying, {
    title: "Last Light on Phobos",
    artist: "   ",
    album: "\t",
  });
});

test("loads every shared unavailable fixture without stale Now Playing", async () => {
  const fixtures = [
    ["authorization-required.json", "authorizationRequired"],
    ["disconnected.json", "disconnected"],
    ["output-unavailable.json", "outputUnavailable"],
  ] as const;

  for (const [fixture, availability] of fixtures) {
    const snapshot = await loadSnapshot(`src/shared/fixtures/${fixture}`);

    assert.deepEqual(
      {
        availability: snapshot.availability,
        playback: snapshot.playback,
        trackedOutput: snapshot.trackedOutput,
        trackedZone: snapshot.trackedZone,
        nowPlaying: snapshot.nowPlaying,
        timing: snapshot.timing,
        artwork: snapshot.artwork,
      },
      {
        availability,
        playback: null,
        trackedOutput:
          availability === "outputUnavailable"
            ? { name: "Speaker System" }
            : null,
        trackedZone: null,
        nowPlaying: null,
        timing: null,
        artwork: null,
      },
    );
  }
});

test("rejects identities that are not authoritative for unavailable states", async () => {
  const unavailable = {
    schemaVersion: 5 as const,
    revision: 1,
    playback: null,
    nowPlaying: null,
    timing: null,
    artwork: null,
  };

  await assert.rejects(
    validateSnapshot({
      ...unavailable,
      availability: "outputUnavailable",
      trackedOutput: { name: "Speaker System" },
      trackedZone: { id: "zone-living-room", name: "Living Room" },
    }),
    /Invalid playback snapshot/,
  );
  for (const availability of [
    "authorizationRequired",
    "disconnected",
  ] as const) {
    await assert.rejects(
      validateSnapshot({
        ...unavailable,
        availability,
        trackedOutput: { name: "Speaker System" },
        trackedZone: null,
      }),
      /Invalid playback snapshot/,
    );
  }
});

test("loads every shared playback state with truthful Now Playing", async () => {
  const expected = [
    ["playing.json", "playing", true, true],
    ["paused.json", "paused", true, true],
    ["paused-empty.json", "paused", false, false],
    ["loading.json", "loading", true, true],
    ["loading-empty.json", "loading", false, false],
    ["stopped.json", "stopped", false, false],
  ] as const;

  for (const [fixture, playback, hasNowPlaying, hasProgress] of expected) {
    const snapshot = await loadSnapshot(`src/shared/fixtures/${fixture}`);

    assert.equal(snapshot.availability, "available");
    assert.equal(snapshot.playback, playback);
    assert.equal(snapshot.nowPlaying !== null, hasNowPlaying);
    assert.equal(snapshot.timing !== null, hasProgress);
    if (playback === "stopped") {
      assert.equal(snapshot.artwork, null);
    }
  }
});

test("loads indeterminate progress as absent and permits clamping samples", async () => {
  const indeterminate = await loadSnapshot(
    "src/shared/fixtures/indeterminate-progress.json",
  );
  const pastDuration = await loadSnapshot(
    "src/shared/fixtures/playing-past-duration.json",
  );

  assert.equal(indeterminate.timing, null);
  assert.deepEqual(pastDuration.timing, {
    position: {
      seconds: 300,
      sampledAt: "2026-08-15T19:20:00Z",
    },
    durationSeconds: 266,
  });
});

test("rejects the shared invalid fixture", async () => {
  await assert.rejects(
    loadSnapshot("src/shared/fixtures/invalid.json"),
    /Invalid playback snapshot/,
  );
});

test("requires both Tracked Output and Tracked Zone for available snapshots", async () => {
  const snapshot = await loadSnapshot("src/shared/fixtures/playing.json");
  const missingTrackedOutput: Partial<typeof snapshot> = { ...snapshot };
  const missingTrackedZone: Partial<typeof snapshot> = { ...snapshot };
  Reflect.deleteProperty(missingTrackedOutput, "trackedOutput");
  Reflect.deleteProperty(missingTrackedZone, "trackedZone");

  await assert.rejects(
    validateSnapshot(missingTrackedOutput),
    /Invalid playback snapshot/,
  );
  await assert.rejects(
    validateSnapshot(missingTrackedZone),
    /Invalid playback snapshot/,
  );
});

test("rejects invalid timing and stopped snapshots with stale Now Playing", async () => {
  await Promise.all(
    ["invalid-progress.json", "invalid-stopped-now-playing.json"].map(
      async (fixture) =>
        assert.rejects(
          loadSnapshot(`src/shared/fixtures/${fixture}`),
          /Invalid playback snapshot/,
        ),
    ),
  );
});

test("bounds Roon-supplied display strings by Unicode code points", async () => {
  const snapshot = await loadSnapshot("src/shared/fixtures/playing.json");
  const cases = [
    [
      "Tracked Output",
      256,
      (value: string) => ({ trackedOutput: { name: value } }),
    ],
    [
      "Tracked Zone",
      256,
      (value: string) => ({
        trackedZone: { id: "zone-living-room", name: value },
      }),
    ],
    [
      "Title",
      1_024,
      (value: string) => ({
        nowPlaying: { ...snapshot.nowPlaying, title: value },
      }),
    ],
    [
      "Artist",
      1_024,
      (value: string) => ({
        nowPlaying: { ...snapshot.nowPlaying, artist: value },
      }),
    ],
    [
      "Album",
      1_024,
      (value: string) => ({
        nowPlaying: { ...snapshot.nowPlaying, album: value },
      }),
    ],
  ] as const;

  for (const [field, limit, changed] of cases) {
    const multibyteCodePoint = "🌌";
    await assert.doesNotReject(
      validateSnapshot({
        ...snapshot,
        ...changed(multibyteCodePoint.repeat(limit)),
      }),
      `${field} should accept ${limit} Unicode code points`,
    );
    await assert.rejects(
      validateSnapshot({
        ...snapshot,
        ...changed(multibyteCodePoint.repeat(limit + 1)),
      }),
      /must NOT have more than/,
      `${field} should reject ${limit + 1} Unicode code points`,
    );
  }

  await assert.rejects(
    validateSnapshot({
      ...snapshot,
      nowPlaying: { ...snapshot.nowPlaying, title: "\ud800" },
    }),
    /Title contains invalid Unicode/,
  );
});

test("active track metadata requires a lyric observation state", async () => {
  const snapshot = await loadSnapshot("src/shared/fixtures/playing.json");
  const timed = { cues: [{ atSeconds: 1, text: "First" }] };
  for (const lyrics of ["pending", "absent", timed]) {
    await assert.doesNotReject(validateSnapshot({ ...snapshot, lyrics }));
    await assert.rejects(
      validateSnapshot({ ...snapshot, nowPlaying: null, lyrics }),
      /Invalid playback snapshot/,
    );
  }
  await assert.rejects(
    validateSnapshot({ ...snapshot, lyrics: null }),
    /Invalid playback snapshot/,
  );
  await assert.rejects(
    validateSnapshot({
      ...snapshot,
      lyrics: {
        cues: [
          { atSeconds: 1, text: "" },
          { atSeconds: 2, text: "   \t\n" },
        ],
      },
    }),
    /Invalid playback snapshot/,
  );
});

// The compiled schema is cached per module instance, so these tests need one
// that no earlier test has warmed.
async function importUncachedSnapshotModule(
  instance: string,
): Promise<typeof import("../src/snapshot.js")> {
  return import(
    new URL(`../src/snapshot.js?instance=${instance}`, import.meta.url).href
  ) as Promise<typeof import("../src/snapshot.js")>;
}
