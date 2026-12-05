import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import {
  access,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import { promisify } from "node:util";

import {
  alignEntryFramesToPaint,
  assertPublicationChronology,
  buildLyricMotionCaptureEnvironment,
  buildLyricMotionCapturePlan,
  createLyricMotionReviewArtifacts,
  createLyricMotionPublicationSchedule,
  executeLyricMotionCapturePlan,
  expectedLyricPaintAtSeconds,
  firstRecordedInputMilliseconds,
  listLyricMotionExamples,
  lyricMotionReviewViewports,
  parseLyricMotionCaptureRequest,
  recordingElapsedSeconds,
  reanchorLyricMotionSnapshot,
  renderLyricMotionCaptureReadme,
} from "./lyric-motion-capture.mjs";

import { scratchRoot as resolveScratchRoot } from "./scratch-root.mjs";

const executeFile = promisify(execFile);
const scratchRoot = resolveScratchRoot();

test("recording origin uses the first input timestamp despite delayed recorder startup", () => {
  assert.equal(firstRecordedInputMilliseconds("frame=0\n"), undefined);
  assert.equal(
    firstRecordedInputMilliseconds(
      "capture_input=1:1788803250808866:1/1000000\n",
    ),
    undefined,
  );
  assert.equal(
    firstRecordedInputMilliseconds(
      "capture_input=0:1788803250758863:1/1000000\ncapture_input=1:1788803250808866:1/1000000\nframe=1\n",
    ),
    1788803250758.863,
  );
});

test("review images default to lossy with an explicit lossless option", () => {
  const request = parseLyricMotionCaptureRequest([]);
  assert.equal(request.lossless, false);
  assert.equal(buildLyricMotionCapturePlan(request).lossless, false);
  const lossless = parseLyricMotionCaptureRequest(["--lossless"]);
  assert.equal(buildLyricMotionCapturePlan(lossless).lossless, true);
});

test("plans the maintained Reel Lift tour", () => {
  const request = parseLyricMotionCaptureRequest([
    "--example",
    "reel-lift-tour",
    "--resolution",
    "1280x720",
    "--output",
    "captures/lyrics",
  ]);

  assert.deepEqual(request, {
    example: "reel-lift-tour",
    help: false,
    listExamples: false,
    output: "captures/lyrics",
    reducedAnimation: false,
    lossless: false,
    resolution: { width: 1280, height: 720 },
  });

  const plan = buildLyricMotionCapturePlan(request, {
    workingDirectory: "/workspace",
  });

  assert.equal(plan.example, "reel-lift-tour");
  assert.equal(plan.durationSeconds, 12);
  assert.equal(plan.initialFixture, "src/shared/fixtures/playing.json");
  assert.deepEqual(plan.publications, [
    {
      atSeconds: 0.5,
      fixture: "src/shared/fixtures/lyrics-reel-lift-tour.json",
      positionSeconds: 0,
    },
  ]);
  assert.equal(plan.outputDirectory, "/workspace/captures/lyrics");
  assert.deepEqual(
    plan.reviewFrames
      .filter(({ name }) => name.startsWith("natural-cue-handoff-"))
      .map(({ atSeconds, name }) => ({ atSeconds, name })),
    [
      { atSeconds: 3.5, name: "natural-cue-handoff-before" },
      { atSeconds: 3.6, name: "natural-cue-handoff-outgoing" },
      { atSeconds: 3.75, name: "natural-cue-handoff-midpoint" },
      { atSeconds: 3.9, name: "natural-cue-handoff-incoming" },
      { atSeconds: 4.0, name: "natural-cue-handoff-settled" },
    ],
  );
  assert.ok(plan.reviewFrames.some(({ name }) => name === "blank-cue-settled"));
  assert.ok(
    plan.reviewFrames.some(({ name }) => name === "lyrics-exit-settled"),
  );
});

test("capture request defaults to the smallest maintained viewport", () => {
  assert.deepEqual(parseLyricMotionCaptureRequest([]), {
    example: "reel-lift-tour",
    help: false,
    listExamples: false,
    output: undefined,
    reducedAnimation: false,
    lossless: false,
    resolution: { width: 1280, height: 720 },
  });
});

test("lists maintained lyric motion examples and prints help without capturing", async () => {
  const listed = listLyricMotionExamples();
  assert.ok(listed.includes("reel-lift-tour"));
  assert.ok(listed.includes("progress-continuity"));
  assert.ok(listed.includes("paused-handoff"));
  assert.equal(
    parseLyricMotionCaptureRequest(["--list-examples"]).listExamples,
    true,
  );
  assert.equal(parseLyricMotionCaptureRequest(["--help"]).help, true);
  assert.throws(
    () =>
      parseLyricMotionCaptureRequest([
        "--list-examples",
        "--example",
        "reel-lift-tour",
      ]),
    /--list-examples cannot be combined/,
  );
  assert.throws(
    () => parseLyricMotionCaptureRequest(["--help", "--lossless"]),
    /--help cannot be combined/,
  );
  const { stdout: listOut } = await executeFile(process.execPath, [
    "scripts/capture-lyrics.mjs",
    "--list-examples",
  ]);
  assert.deepEqual(listOut.trim().split("\n"), listed);
  const { stdout: helpOut } = await executeFile(process.execPath, [
    "scripts/capture-lyrics.mjs",
    "--help",
  ]);
  assert.match(helpOut, /--list-examples/);
});

test("maintains the complete peer viewport review matrix", () => {
  assert.deepEqual(lyricMotionReviewViewports, [
    { width: 1280, height: 720 },
    { width: 1600, height: 900 },
    { width: 1600, height: 1200 },
    { width: 1920, height: 1200 },
    { width: 2560, height: 1080 },
    { width: 3840, height: 2160 },
    { width: 3840, height: 2400 },
  ]);
  for (const { width, height } of lyricMotionReviewViewports) {
    const request = parseLyricMotionCaptureRequest([
      "--resolution",
      `${width}x${height}`,
    ]);
    assert.deepEqual(request.resolution, { width, height });
  }
});

test("plans wrapping progression and external seek examples", () => {
  const wrapping = buildLyricMotionCapturePlan(
    parseLyricMotionCaptureRequest([
      "--example",
      "wrapping-progression",
      "--resolution",
      "1600x1200",
    ]),
  );
  assert.equal(wrapping.durationSeconds, 14);
  assert.equal(
    wrapping.publications[0].fixture,
    "src/shared/fixtures/lyrics-wrapping-progression.json",
  );
  assert.ok(
    wrapping.reviewFrames.some(({ name }) => name === "oversized-cue-settled"),
  );

  const seek = buildLyricMotionCapturePlan(
    parseLyricMotionCaptureRequest(["--example", "external-seek"]),
  );
  assert.equal(seek.durationSeconds, 6.5);
  assert.deepEqual(seek.publications, [
    {
      atSeconds: 0.5,
      fixture: "src/shared/fixtures/lyrics-seek-tour.json",
      positionSeconds: 1.5,
    },
    {
      atSeconds: 3,
      fixture: "src/shared/fixtures/lyrics-seek-tour.json",
      positionSeconds: 6,
    },
    {
      atSeconds: 4.2,
      fixture: "src/shared/fixtures/lyrics-seek-tour.json",
      positionSeconds: 12,
    },
    {
      atSeconds: 5.4,
      fixture: "src/shared/fixtures/lyrics-seek-tour.json",
      positionSeconds: 1.5,
    },
  ]);
  assert.ok(
    seek.reviewFrames.some(({ name }) => name === "external-seek-result"),
  );
  assert.ok(
    seek.reviewFrames.some(({ name }) => name === "seek-past-composition-end"),
  );
  assert.ok(
    seek.reviewFrames.some(
      ({ name }) => name === "seek-across-composition-start",
    ),
  );
});

test("composition inheritance tour covers pending expiry and both confirmation paths", async () => {
  const plan = buildLyricMotionCapturePlan(
    parseLyricMotionCaptureRequest(["--example", "composition-inheritance"]),
  );
  const snapshots = [];
  for (const publication of plan.publications) {
    const fixture = JSON.parse(await readFile(publication.fixture, "utf8"));
    snapshots.push({
      time: publication.atSeconds,
      value: reanchorLyricMotionSnapshot(fixture, publication),
    });
  }
  const atFrame = (name) => {
    const frame = plan.reviewFrames.find((item) => item.name === name);
    return snapshots.findLast((snapshot) => snapshot.time <= frame.atSeconds);
  };
  const paused = atFrame("before-paused-expiry");
  assert.equal(paused.value.playback, "paused");
  assert.equal(paused.value.lyrics, "pending");
  const expiry = plan.reviewFrames.find(
    (frame) => frame.name === "expiry-exit",
  );
  assert.ok(
    expiry.atSeconds > paused.time + 3 && expiry.atSeconds < paused.time + 3.8,
  );
  assert.equal(atFrame("confirmed-on-replacement").value.lyrics, "absent");
  const pending = atFrame("pending-before-confirmation");
  const confirmed = atFrame("confirmed-mid-grace");
  assert.deepEqual(confirmed.value.nowPlaying, pending.value.nowPlaying);
  assert.equal(pending.value.lyrics, "pending");
  assert.equal(confirmed.value.lyrics, "absent");
  assert.ok(confirmed.time - pending.time < 3);
});

test("plans reduced-animation endpoint review for every maintained example", () => {
  for (const example of [
    "reel-lift-tour",
    "wrapping-progression",
    "timeline-edge-cases",
    "availability-reversal",
    "timeline-revision",
    "external-seek",
    "paused-handoff",
  ]) {
    const plan = buildLyricMotionCapturePlan(
      parseLyricMotionCaptureRequest([
        "--example",
        example,
        "--reduced-animation",
      ]),
    );
    assert.equal(plan.reducedAnimation, true);
    assert.ok(plan.reviewFrames.length > 0);
  }
});

test("plans interruption, Blank Cue, and availability-reversal evidence", () => {
  const edgeCases = buildLyricMotionCapturePlan(
    parseLyricMotionCaptureRequest(["--example", "timeline-edge-cases"]),
  );
  assert.equal(
    edgeCases.publications[0].fixture,
    "src/shared/fixtures/lyrics-timeline-edge-cases.json",
  );
  for (const frame of [
    "leading-blank-cue-settled",
    "consecutive-blank-cue-settled",
    "identical-natural-cue-handoff",
    "interrupted-natural-cue-handoff-result",
    "long-gap-retains-cue",
    "trailing-blank-cue-settled",
  ]) {
    assert.ok(edgeCases.reviewFrames.some(({ name }) => name === frame));
  }

  const availability = buildLyricMotionCapturePlan(
    parseLyricMotionCaptureRequest(["--example", "availability-reversal"]),
  );
  assert.equal(availability.publications.length, 4);
  assert.deepEqual(
    availability.publications.map(({ fixture }) => fixture),
    [
      "src/shared/fixtures/lyrics-seek-tour.json",
      "src/shared/fixtures/playing.json",
      "src/shared/fixtures/lyrics-seek-tour.json",
      "src/shared/fixtures/playing.json",
    ],
  );
  assert.ok(
    availability.reviewFrames.some(
      ({ name }) => name === "entry-exit-reversal",
    ),
  );

  const revision = buildLyricMotionCapturePlan(
    parseLyricMotionCaptureRequest(["--example", "timeline-revision"]),
  );
  assert.equal(revision.publications.length, 2);
  assert.ok(
    revision.reviewFrames.some(
      ({ name }) => name === "revised-current-installed",
    ),
  );
});

test("plans pause-during-handoff evidence", () => {
  const paused = buildLyricMotionCapturePlan(
    parseLyricMotionCaptureRequest(["--example", "paused-handoff"]),
  );
  assert.deepEqual(paused.publications.slice(1), [
    {
      atSeconds: 3.75,
      fixture: "src/shared/fixtures/lyrics-reel-lift-tour-paused.json",
      positionSeconds: 3.25,
    },
    {
      atSeconds: 4.75,
      fixture: "src/shared/fixtures/lyrics-reel-lift-tour.json",
      positionSeconds: 3.25,
    },
  ]);
  assert.ok(
    paused.reviewFrames.some(({ name }) => name === "resumed-handoff-settled"),
  );
});

test("capture request rejects unknown examples and malformed viewports", () => {
  assert.throws(
    () => parseLyricMotionCaptureRequest(["--example", "unmaintained"]),
    /unknown lyric motion example: unmaintained/,
  );
  assert.throws(
    () => parseLyricMotionCaptureRequest(["--resolution", "wide"]),
    /WIDTHxHEIGHT/,
  );
  assert.throws(
    () => parseLyricMotionCaptureRequest(["--resolution", "1280x1280"]),
    /landscape/,
  );
});

test("reanchors scheduled publications without mutating their fixture", () => {
  const fixture = {
    revision: 40,
    playback: "playing",
    lyrics: { cues: [{ atSeconds: 1.5, text: "A quiet orbit fades" }] },
    timing: {
      position: {
        seconds: 171,
        sampledAt: "2026-08-15T19:20:00Z",
      },
      durationSeconds: 266,
    },
  };

  const snapshot = reanchorLyricMotionSnapshot(fixture, {
    positionSeconds: 0,
    revision: 3,
    sampledAt: "2026-09-02T20:00:00.000Z",
  });

  assert.equal(snapshot.revision, 3);
  assert.deepEqual(snapshot.timing.position, {
    seconds: 0,
    sampledAt: "2026-09-02T20:00:00.000Z",
  });
  assert.equal(snapshot.lyrics.cues[0].text, "A quiet orbit fades");
  assert.equal(fixture.revision, 40);
  assert.equal(fixture.timing.position.seconds, 171);
});

test("timing review publications override status and duration without changing content", () => {
  const fixture = {
    playback: "playing",
    nowPlaying: { title: "Hanging On The Telephone" },
    timing: { position: { seconds: 0 }, durationSeconds: 266 },
  };
  const snapshot = reanchorLyricMotionSnapshot(fixture, {
    positionSeconds: 12,
    playback: "paused",
    durationSeconds: null,
    revision: 3,
    sampledAt: "2026-09-05T00:00:00Z",
  });
  assert.equal(snapshot.playback, "paused");
  assert.equal(snapshot.timing.durationSeconds, null);
  assert.equal(snapshot.timing.position.seconds, 12);
  assert.deepEqual(snapshot.nowPlaying, fixture.nowPlaying);
  assert.equal(fixture.playback, "playing");
  assert.equal(fixture.timing.durationSeconds, 266);
});

test("Status Screen review publications retain absent timing", () => {
  const fixture = { playback: "stopped", timing: null };
  const snapshot = reanchorLyricMotionSnapshot(fixture, {
    revision: 3,
    sampledAt: "2026-09-05T00:00:00Z",
  });
  assert.equal(snapshot.timing, null);
  assert.equal(snapshot.playback, "stopped");
  assert.equal(snapshot.revision, 3);
});

test("artwork review publications preserve the track and timing while changing artwork", () => {
  const fixture = {
    playback: "playing",
    nowPlaying: { title: "Same track" },
    artwork: { revision: 1, path: "supplied.jpg" },
    timing: { durationSeconds: 266 },
  };
  const publication = {
    revision: 3,
    positionSeconds: 170,
    sampledAt: "2026-09-05T00:00:00Z",
  };
  const removed = reanchorLyricMotionSnapshot(fixture, {
    ...publication,
    artwork: null,
  });
  assert.equal(removed.artwork, null);
  assert.deepEqual(removed.nowPlaying, fixture.nowPlaying);
  assert.equal(removed.timing.position.seconds, 170);
  const revised = { revision: 9, path: "revised.jpg" };
  assert.deepEqual(
    reanchorLyricMotionSnapshot(fixture, { ...publication, artwork: revised })
      .artwork,
    revised,
  );
  assert.deepEqual(fixture.artwork, { revision: 1, path: "supplied.jpg" });
});

test("metadata review publications preserve live artwork and lyrics", () => {
  const fixture = {
    nowPlaying: { title: "Known title", artist: null, album: null },
    artwork: { revision: 1, path: "supplied.jpg" },
    lyrics: { cues: [{ text: "Live lyrics" }] },
    playback: "playing",
    timing: { durationSeconds: 266 },
  };
  const snapshot = reanchorLyricMotionSnapshot(fixture, {
    revision: 3,
    positionSeconds: 170,
    sampledAt: "2026-09-05T00:00:00Z",
    nowPlaying: {
      title: "Known title",
      artist: "Arriving artist",
      album: null,
    },
  });
  assert.equal(snapshot.nowPlaying.artist, "Arriving artist");
  assert.equal(fixture.nowPlaying.artist, null);
  assert.deepEqual(snapshot.artwork, fixture.artwork);
  assert.deepEqual(snapshot.lyrics, fixture.lyrics);
  assert.equal(snapshot.timing.position.seconds, 170);
});

test("schedules publications from the recorder start clock, not delayed progress observations", () => {
  const recordingStartedAtMilliseconds = 10_000;
  assert.equal(
    recordingElapsedSeconds(recordingStartedAtMilliseconds, 10_500),
    0.5,
  );
});

test("delayed lyric acknowledgements leave later publications on their recording times", async () => {
  const capture = await scheduledCapture({
    publications: [publication(0.5, 170), publication(0.65, 171)],
    acknowledgements: { 3: [0.8, 1.4], 4: [0.9] },
  });
  const records = await capture.schedule.run();
  assert.deepEqual(
    capture.sent.map(({ atSeconds }) => atSeconds),
    [0.5, 0.65],
  );
  assert.equal(records[0].acknowledgedAtSeconds, 0.8);
  assert.equal(records[1].acknowledgedAtSeconds, 0.9);
  assert.doesNotThrow(() => assertPublicationChronology(records, 20));
});

for (const replacement of [true, false]) {
  test(`a 160-second lyric opening needs no paint before ${replacement ? "replacement" : "recording end"}`, async () => {
    const capture = await scheduledCapture({
      publications: [
        publication(0.5, 0),
        ...(replacement ? [publication(1, 170)] : []),
      ],
      acknowledgements: replacement ? { 4: [1.1] } : {},
    });
    const records = await capture.schedule.run();
    assert.equal(records[0].expectedPaintAtSeconds, undefined);
    assert.equal(capture.finished(), true);
    assert.doesNotThrow(() => assertPublicationChronology(records, 20));
  });
}

for (const scenario of [
  {
    name: "a replacement before the expected paint",
    position: 156,
    replacement: true,
  },
  {
    name: "a replacement at the expected paint",
    position: 156.5,
    replacement: true,
  },
  {
    name: "recording end at the expected paint",
    position: 155.5,
    replacement: false,
  },
]) {
  test(`lyric paint expectations respect ${scenario.name}`, async () => {
    const capture = await scheduledCapture({
      publications: [
        publication(0.5, scenario.position),
        ...(scenario.replacement ? [publication(1, 170)] : []),
      ],
      acknowledgements: scenario.replacement ? { 4: [1.1] } : {},
    });
    const records = await capture.schedule.run();
    assert.equal(records[0].expectedPaintAtSeconds, undefined);
    assert.doesNotThrow(() => assertPublicationChronology(records, 20));
  });
}

test("required lyric paints still fail when missing or beyond the existing tolerance", async () => {
  for (const atSeconds of [undefined, 1.1]) {
    const capture = await scheduledCapture({
      publications: [publication(0.5, 170)],
      acknowledgements: atSeconds === undefined ? {} : { 3: [atSeconds] },
    });
    const records = await capture.schedule.run();
    assert.throws(
      () => assertPublicationChronology(records, 20),
      atSeconds === undefined
        ? /did not acknowledge an expected lyric paint/
        : /expected near encoded frame 10 was acknowledged at frame 22/,
    );
  }
});

test("publication delays remain failures after paint waits are removed", async () => {
  const capture = await scheduledCapture({
    publications: [publication(0.5, 170)],
    acknowledgements: { 3: [0.8] },
    latenessSeconds: 0.2,
  });
  const records = await capture.schedule.run();
  assert.throws(
    () => assertPublicationChronology(records, 20),
    /scheduled at 0.50s was issued at 0.70s/,
  );
});

test("cancellation during a scheduling wait stops further publications", async () => {
  const cancellation = new AbortController();
  const reason = new Error("cancelled capture");
  const capture = await scheduledCapture({
    publications: [publication(0.5, 170), publication(0.65, 171)],
    acknowledgements: { 3: [0.55] },
    signal: cancellation.signal,
    beforeWait: (atSeconds) => {
      if (atSeconds === 0.65) cancellation.abort(reason);
    },
  });
  await assert.rejects(capture.schedule.run(), (error) => error === reason);
  assert.deepEqual(
    capture.sent.map(({ atSeconds }) => atSeconds),
    [0.5],
  );
  assert.equal(capture.finished(), false);
});

test("paints after recording end cannot satisfy a required captured paint", async () => {
  const capture = await scheduledCapture({
    publications: [publication(0.5, 156.7)],
    acknowledgements: { 3: [1.05] },
    durationSeconds: 1,
    completionDelaySeconds: 0.1,
  });
  const records = await capture.schedule.run();
  assert.equal(records[0].acknowledgedAtSeconds, undefined);
  assert.throws(
    () => assertPublicationChronology(records, 20),
    /did not acknowledge an expected lyric paint/,
  );
});

function publication(atSeconds, positionSeconds) {
  return { atSeconds, positionSeconds, fixture: "lyrics" };
}

async function scheduledCapture({
  publications,
  acknowledgements,
  durationSeconds = 2,
  signal,
  beforeWait,
  latenessSeconds = 0,
  completionDelaySeconds = 0,
}) {
  const fixture = JSON.parse(
    await readFile(
      new URL("../src/shared/fixtures/lyrics-one-line.json", import.meta.url),
      "utf8",
    ),
  );
  let elapsed = 0;
  let finished = false;
  const events = [];
  const sent = [];
  let schedule;
  const advance = (target) => {
    events.sort((a, b) => a.atSeconds - b.atSeconds);
    while (events.length > 0 && events[0].atSeconds <= target) {
      const event = events.shift();
      elapsed = Math.max(elapsed, event.atSeconds);
      schedule.acknowledge(event.revision);
    }
    elapsed = Math.max(elapsed, target);
  };
  schedule = createLyricMotionPublicationSchedule(
    { publications, durationSeconds },
    {
      fixtures: new Map([["lyrics", fixture]]),
      publisher: {
        publish(snapshot) {
          sent.push({ atSeconds: elapsed, snapshot });
          for (const atSeconds of acknowledgements[snapshot.revision] ?? [])
            events.push({ atSeconds, revision: snapshot.revision });
        },
      },
      recording: {
        elapsedSeconds: () => elapsed,
        async waitUntil(atSeconds) {
          beforeWait?.(atSeconds);
          advance(atSeconds + latenessSeconds);
        },
        async waitForCompletion() {
          advance(durationSeconds + completionDelaySeconds);
          finished = true;
        },
      },
      signal,
    },
  );
  return { schedule, sent, finished: () => finished, advance };
}

test("rejects capture metadata when publication chronology drifts from the encoded plan", () => {
  assert.doesNotThrow(() =>
    assertPublicationChronology(
      [
        {
          atSeconds: 0.5,
          publishedAtSeconds: 0.46,
          expectedPaintAtSeconds: 1.3,
          acknowledgedAtSeconds: 1.32,
        },
      ],
      20,
    ),
  );
  assert.throws(
    () =>
      assertPublicationChronology(
        [{ atSeconds: 0.5, publishedAtSeconds: 0.7 }],
        20,
      ),
    /scheduled at 0\.50s was issued at 0\.70s/,
  );
  assert.throws(
    () =>
      assertPublicationChronology(
        [
          {
            atSeconds: 0.5,
            publishedAtSeconds: 0.5,
            expectedPaintAtSeconds: 1.3,
            acknowledgedAtSeconds: 2,
          },
        ],
        20,
      ),
    /expected near encoded frame 26 was acknowledged at frame 40/,
  );
});

test("maps expected lyric paints onto the encoded capture timeline", () => {
  const snapshot = {
    playback: "playing",
    lyrics: {
      cues: [
        { atSeconds: 1.5, text: "First" },
        { atSeconds: 7.5, text: "Last" },
      ],
    },
  };
  for (const [firstAt, expectedPaint] of [
    [0, 0.5],
    [0.1, 0.5],
    [1.5, 0.5],
    [3, 0.5],
    [5, 2.5],
  ]) {
    const timeline = structuredClone(snapshot);
    timeline.lyrics.cues[0].atSeconds = firstAt;
    assert.equal(
      expectedLyricPaintAtSeconds(timeline, {
        atSeconds: 0.5,
        positionSeconds: 0,
      }),
      expectedPaint,
      `first cue at ${firstAt}s must not schedule a paint before publication`,
    );
  }
  assert.equal(
    expectedLyricPaintAtSeconds(snapshot, {
      atSeconds: 0.5,
      positionSeconds: 1.5,
    }),
    0.5,
  );
  assert.equal(
    expectedLyricPaintAtSeconds(snapshot, {
      atSeconds: 0.5,
      positionSeconds: 12,
    }),
    undefined,
  );
  const withLeadingBlanks = structuredClone(snapshot);
  withLeadingBlanks.lyrics.cues.unshift({ atSeconds: 0, text: "" });
  assert.equal(
    expectedLyricPaintAtSeconds(withLeadingBlanks, {
      atSeconds: 0.5,
      positionSeconds: 0,
    }),
    expectedLyricPaintAtSeconds(snapshot, {
      atSeconds: 0.5,
      positionSeconds: 0,
    }),
  );
  assert.equal(
    expectedLyricPaintAtSeconds(
      { playback: "playing", lyrics: { cues: [{ atSeconds: 0, text: "" }] } },
      { atSeconds: 0.5, positionSeconds: 0 },
    ),
    undefined,
  );
});

test("aligns entry review frames to the renderer's recorded paint", () => {
  const aligned = alignEntryFramesToPaint(
    [
      { atSeconds: 1.25, name: "lyrics-entry-before" },
      { atSeconds: 1.6, name: "lyrics-entry-midpoint" },
      { atSeconds: 3.75, name: "natural-cue-handoff-midpoint" },
    ],
    [
      {
        expectedPaintAtSeconds: 1.3,
        acknowledgedAtSeconds: 1.7,
      },
    ],
  );
  assert.deepEqual(
    aligned.map(({ atSeconds }) => atSeconds),
    [1.65, 1.99, 3.75],
  );
});

test("renders an artifact index as Fixture Mode evidence", () => {
  const readme = renderLyricMotionCaptureReadme({
    example: "reel-lift-tour",
    resolution: { width: 1280, height: 720 },
    framesPerSecond: 20,
    durationSeconds: 12,
    frames: [
      {
        atSeconds: 0.75,
        fileName: "00-ordinary-now-playing.png",
        observation: "Ordinary Now Playing before lyrics enter.",
      },
      {
        atSeconds: 1.55,
        fileName: "01-lyrics-entry-midpoint.png",
        observation: "Midpoint of Lyrics Layout entry.",
      },
    ],
  });

  assert.match(readme, /Captured from RoonScape Fixture Mode at 1280x720/);
  assert.match(readme, /losslessly at 20 frames per second/);
  assert.match(readme, /00-ordinary-now-playing\.png` \| R\+000\.75s/);
  assert.match(readme, /review targets, not automated visual verdicts/);
});

for (const lossless of [false, true]) {
  const extension = lossless ? "png" : "jpg";
  test(`creates complete ${extension} lyric motion review artifacts`, async (context) => {
    await mkdir(scratchRoot, { recursive: true });
    const sessionDirectory = await mkdtemp(
      path.join(scratchRoot, "task.lyric-capture-test."),
    );
    context.after(() => rm(sessionDirectory, { force: true, recursive: true }));
    await executeFile("ffmpeg", [
      "-hide_banner",
      "-loglevel",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc=size=1280x720:rate=20:duration=0.5",
      "-c:v",
      "ffv1",
      "-level",
      "3",
      "-g",
      "1",
      "-y",
      path.join(sessionDirectory, "capture.mkv"),
    ]);
    await writeFile(
      path.join(sessionDirectory, "session.json"),
      `${JSON.stringify({
        status: "recorded",
        durationSeconds: 0.5,
        framesPerSecond: 20,
        resolution: { width: 1280, height: 720 },
      })}\n`,
    );
    const plan = {
      example: "artifact-test",
      lossless,
      resolution: { width: 1280, height: 720 },
      durationSeconds: 0.5,
      initialFixture: "initial.json",
      publications: [],
      reviewFrames: [
        reviewFrame(0, "before", "Initial test frame."),
        reviewFrame(0.2, "during", "Middle test frame."),
        reviewFrame(0.45, "after", "Final test frame."),
      ],
    };

    const artifacts = await createLyricMotionReviewArtifacts(
      sessionDirectory,
      plan,
    );

    assert.equal(artifacts.frames.length, 3);
    await readFile(path.join(sessionDirectory, `overview.${extension}`));
    await readFile(
      path.join(sessionDirectory, "review", `full-rate-page-001.${extension}`),
    );
    await assert.rejects(access(path.join(sessionDirectory, "candidates")), {
      code: "ENOENT",
    });
    const readme = await readFile(
      path.join(sessionDirectory, "README.md"),
      "utf8",
    );
    assert.match(readme, /Fixture Mode/);
    const manifest = JSON.parse(
      await readFile(path.join(sessionDirectory, "manifest.json"), "utf8"),
    );
    assert.equal(manifest.example, "artifact-test");
    assert.equal(manifest.lossless, lossless);
    assert.match(readme, lossless ? /lossless PNG/ : /lossy JPEG/);
    const { stdout } = await executeFile("ffprobe", [
      "-v",
      "error",
      "-show_entries",
      "stream=codec_name,width,height",
      "-of",
      "json",
      path.join(sessionDirectory, `01-during.${extension}`),
    ]);
    assert.deepEqual(JSON.parse(stdout).streams[0], {
      codec_name: lossless ? "png" : "mjpeg",
      width: 1280,
      height: 720,
    });
    assert.deepEqual(
      manifest.frames.map(({ fileName }) => fileName),
      [
        `00-before.${extension}`,
        `01-during.${extension}`,
        `02-after.${extension}`,
      ],
    );
  });
}

test("review artifacts preserve ticks across page boundaries and unordered requests", async (context) => {
  await mkdir(scratchRoot, { recursive: true });
  const directory = await mkdtemp(path.join(scratchRoot, "task."));
  context.after(() => rm(directory, { force: true, recursive: true }));
  const videoPath = path.join(directory, "capture.mkv");
  await executeFile("ffmpeg", [
    "-hide_banner",
    "-loglevel",
    "error",
    "-f",
    "lavfi",
    "-i",
    "color=c=red:size=1280x720:rate=20:duration=5.15,drawbox=color=lime:t=fill:enable='eq(n,99)',drawbox=color=blue:t=fill:enable='eq(n,100)',drawbox=color=yellow:t=fill:enable='eq(n,102)'",
    "-c:v",
    "ffv1",
    "-level",
    "3",
    "-g",
    "1",
    videoPath,
  ]);
  await writeFile(
    path.join(directory, "session.json"),
    JSON.stringify({
      durationSeconds: 5.15,
      framesPerSecond: 20,
    }),
  );
  const plan = {
    example: "page-boundary",
    lossless: true,
    resolution: { width: 1280, height: 720 },
    reviewFrames: [
      reviewFrame(5.1, "last", "Final recorded frame."),
      reviewFrame(4.901, "before", "Following tick before the page boundary."),
      reviewFrame(5, "boundary", "First frame on the second page."),
      reviewFrame(
        4.951,
        "same-tick",
        "The same recorded tick under another name.",
      ),
    ],
  };
  await createLyricMotionReviewArtifacts(directory, plan);
  const index = JSON.parse(
    await readFile(path.join(directory, "review/review-index.json")),
  );
  assert.deepEqual(
    index.pages.map(({ firstFrame, count, startSeconds }) => ({
      firstFrame,
      count,
      startSeconds,
    })),
    [
      { firstFrame: 0, count: 100, startSeconds: 0 },
      { firstFrame: 100, count: 3, startSeconds: 5 },
    ],
  );
  for (const [file, seconds] of [
    ["00-last.png", "5.1"],
    ["01-before.png", "4.95"],
    ["02-boundary.png", "5"],
  ]) {
    const { stdout: expected } = await executeFile("ffmpeg", [
      "-v",
      "error",
      "-ss",
      seconds,
      "-i",
      videoPath,
      "-frames:v",
      "1",
      "-pix_fmt",
      "rgb24",
      "-f",
      "md5",
      "-",
    ]);
    const { stdout: actual } = await executeFile("ffmpeg", [
      "-v",
      "error",
      "-i",
      path.join(directory, file),
      "-frames:v",
      "1",
      "-pix_fmt",
      "rgb24",
      "-f",
      "md5",
      "-",
    ]);
    assert.equal(actual, expected, file);
  }
  assert.deepEqual(
    await readFile(path.join(directory, "02-boundary.png")),
    await readFile(path.join(directory, "03-same-tick.png")),
  );
  const pageOne = path.join(directory, "review", index.pages[0].file);
  const pageTwo = path.join(directory, "review", index.pages[1].file);
  for (const [file, x, y, color] of [
    [pageOne, 1817, 1001, [0, 255, 0]],
    [pageTwo, 80, 20, [0, 0, 255]],
    [pageTwo, 273, 20, [255, 0, 0]],
    [pageTwo, 466, 20, [255, 255, 0]],
    [pageTwo, 659, 20, [0, 0, 0]],
  ]) {
    const { stdout } = await executeFile(
      "ffmpeg",
      [
        "-v",
        "error",
        "-i",
        file,
        "-vf",
        `format=rgb24,crop=1:1:${x}:${y}`,
        "-frames:v",
        "1",
        "-f",
        "rawvideo",
        "-",
      ],
      { encoding: "buffer" },
    );
    assert.equal(stdout.length, 3);
    color.forEach((channel, index) =>
      assert.ok(
        Math.abs(stdout[index] - channel) <= 3,
        `${file}: ${[...stdout]}`,
      ),
    );
  }
});

test("builds an exact dynamic Fixture Mode renderer environment", () => {
  const environment = buildLyricMotionCaptureEnvironment(
    {
      KEEP: "yes",
      ROONSCAPE_CAPTURE_CONTROL: "/capture.sock",
      ROONSCAPE_FIXTURE: "inherited.json",
      ROONSCAPE_FIXTURE_CONTROL: "/navigation.sock",
      ROONSCAPE_STATIC_FIXTURE: "1",
    },
    ":97",
    { width: 1280, height: 720 },
    "/runtime/roonscape.sock",
  );

  assert.equal(environment.KEEP, "yes");
  assert.equal(environment.DISPLAY, ":97");
  assert.equal(environment.GDK_BACKEND, "x11");
  assert.equal(environment.ROONSCAPE_CAPTURE_VIEWPORT, "1280x720");
  assert.equal(environment.ROONSCAPE_SOCKET, "/runtime/roonscape.sock");
  assert.equal(environment.ROONSCAPE_WINDOWED, "1");
  assert.equal(environment.ROONSCAPE_CAPTURE_CONTROL, undefined);
  assert.equal(environment.ROONSCAPE_FIXTURE, undefined);
  assert.equal(environment.ROONSCAPE_FIXTURE_CONTROL, undefined);
  assert.equal(environment.ROONSCAPE_STATIC_FIXTURE, undefined);
  assert.equal(environment.ROONSCAPE_CAPTURE_REDUCED_ANIMATION, undefined);
});

test("builds a reduced-animation dynamic Fixture Mode environment", () => {
  const environment = buildLyricMotionCaptureEnvironment(
    {},
    ":97",
    { width: 1280, height: 720 },
    "/runtime/roonscape.sock",
    true,
  );

  assert.equal(environment.ROONSCAPE_STATIC_FIXTURE, undefined);
  assert.equal(environment.ROONSCAPE_CAPTURE_REDUCED_ANIMATION, "1");
});

test("executes a capture plan through its session adapter", async () => {
  const plan = { example: "reel-lift-tour" };
  const received = [];
  const output = await executeLyricMotionCapturePlan(plan, {
    sessionAdapter: {
      async execute(candidate) {
        received.push(candidate);
        return "/captures/reel-lift-tour";
      },
    },
  });

  assert.deepEqual(received, [plan]);
  assert.equal(output, "/captures/reel-lift-tour");
});

function reviewFrame(atSeconds, name, observation) {
  return { atSeconds, name, observation };
}

test("scheduled identity changes use the actual Output and Zone", () => {
  const fixture = {
    trackedOutput: { name: "Speaker" },
    trackedZone: { id: "old-zone", name: "Room" },
    timing: null,
  };
  const snapshot = reanchorLyricMotionSnapshot(fixture, {
    revision: 2,
    trackedOutput: { name: "Renamed Speaker" },
    trackedZone: { id: "group", name: "Grouped Rooms" },
  });
  assert.deepEqual(snapshot.trackedOutput, { name: "Renamed Speaker" });
  assert.deepEqual(snapshot.trackedZone, {
    id: "group",
    name: "Grouped Rooms",
  });
  assert.equal(fixture.trackedZone.id, "old-zone");
});
