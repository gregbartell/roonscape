import { once } from "node:events";
import { constants as fileConstants } from "node:fs";
import {
  access,
  cp,
  lstat,
  mkdir,
  mkdtemp,
  readFile,
  rename,
  rm,
  rmdir,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  createFullRateReviewSheets,
  createReviewSheets,
  extractReviewFrames,
  reviewImageFormat,
} from "./capture-review-artifacts.mjs";
import {
  formatRelativeTimestamp,
  parseResolution,
} from "../.agents/skills/capture-live-session/scripts/live-capture-session.mjs";
import { ensureScratchRoot, scratchRoot } from "./scratch-root.mjs";
import { loadPresentationCaptureSnapshot } from "./presentation-snapshot.mjs";
import { createNativeSession, waitForNativeWindow } from "./native-session.mjs";
import {
  assertProcessRunning,
  processFailure,
  runMonitoredProcess,
  startMonitoredProcess,
  stopProcess,
  waitFor,
} from "./process-harness.mjs";

const repositoryRoot = fileURLToPath(new URL("..", import.meta.url));
const framesPerSecond = 20;
const lyricEntryLeadSeconds = 3;
const lyricFinalHoldSeconds = 3;
export const lyricMotionReviewViewports = Object.freeze([
  Object.freeze({ width: 1280, height: 720 }),
  Object.freeze({ width: 1600, height: 900 }),
  Object.freeze({ width: 1600, height: 1200 }),
  Object.freeze({ width: 1920, height: 1200 }),
  Object.freeze({ width: 2560, height: 1080 }),
  Object.freeze({ width: 3840, height: 2160 }),
  Object.freeze({ width: 3840, height: 2400 }),
]);
const defaultResolution = lyricMotionReviewViewports[0];
const defaultRendererExecutable = path.join(
  repositoryRoot,
  "target/debug/roonscape-renderer",
);

const examples = {
  "progress-continuity": {
    durationSeconds: 14,
    initialFixture: "src/shared/fixtures/lyrics-one-line.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 30,
      },
      {
        atSeconds: 1.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 240,
      },
      {
        atSeconds: 1.6,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 80,
      },
      {
        atSeconds: 2.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        playback: "paused",
      },
      {
        atSeconds: 3,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 220,
        playback: "paused",
      },
      {
        atSeconds: 4,
        fixture: "src/shared/fixtures/light-artwork.json",
        positionSeconds: 90,
        nowPlaying: {
          title: "Incoming Horizon",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 5,
        fixture: "src/shared/fixtures/timing-stability.json",
        positionSeconds: 0,
        playback: "playing",
      },
      {
        atSeconds: 5.8,
        fixture: "src/shared/fixtures/timing-stability.json",
        positionSeconds: 100,
        durationSeconds: 266,
        playback: "playing",
      },
      {
        atSeconds: 6.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 210,
      },
      {
        atSeconds: 6.8,
        fixture: "src/shared/fixtures/light-artwork.json",
        positionSeconds: 30,
        nowPlaying: {
          title: "Incoming Horizon",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 7.5,
        fixture: "src/shared/fixtures/timing-stability.json",
        positionSeconds: 0,
        playback: "playing",
      },
    ],
    reviewFrames: [
      reviewFrame(
        1.55,
        "forward-seek",
        "Only the fill travels; numerals adopt the destination.",
      ),
      reviewFrame(
        1.65,
        "interrupted-seek",
        "Backward travel retargets the visible fill.",
      ),
      reviewFrame(
        3.05,
        "paused-seek",
        "Paused timing adopts the destination while fill travels.",
      ),
      reviewFrame(
        4.15,
        "departure",
        "Outgoing timing and rail remain visible.",
      ),
      reviewFrame(
        4.3,
        "reveal",
        "Incoming numerals switch directly; fill and rail share the palette reveal.",
      ),
      reviewFrame(
        4.45,
        "palette-end",
        "Palette continues after shorter fill travel.",
      ),
      reviewFrame(
        5.3,
        "missing-duration",
        "Rail retracts; unsupported remaining timing is absent.",
      ),
      reviewFrame(
        5.85,
        "supported-timing",
        "Supported timing arrives inside grace.",
      ),
      reviewFrame(
        7.1,
        "rapid-replacements",
        "Replacements retain fill and palette continuity.",
      ),
      reviewFrame(
        8,
        "empty-rail",
        "Unknown duration retains an empty rail during grace.",
      ),
      reviewFrame(
        13,
        "expired-grace",
        "Existing timing-unavailable treatment follows grace expiry.",
      ),
    ],
  },
  "composition-inheritance": {
    durationSeconds: 18,
    initialFixture: "src/shared/fixtures/lyrics-opening.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 167,
        nowPlaying: {
          title: "Incoming Orbit",
          artist: "Evelyn Lark",
          album: "Quiet Sea",
        },
      },
      {
        atSeconds: 2,
        fixture: "src/shared/fixtures/paused.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 8,
        fixture: "src/shared/fixtures/lyrics-opening.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 8.25,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 8.4,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 167,
      },
      {
        atSeconds: 9.5,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 0,
        playback: "paused",
        nowPlaying: {
          title: "The Long Opening",
          artist: "Evelyn Lark",
          album: "Quiet Sea",
        },
      },
      {
        atSeconds: 9.75,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 10.2,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 167,
      },
      {
        atSeconds: 11,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "Waiting",
          artist: "Evelyn Lark",
          album: "Quiet Sea",
        },
      },
      {
        atSeconds: 15.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "Renewed",
          artist: "Evelyn Lark",
          album: "Quiet Sea",
        },
      },
      {
        atSeconds: 16.2,
        fixture: "src/shared/fixtures/lyrics-opening.json",
        positionSeconds: 0.7,
        nowPlaying: {
          title: "Renewed",
          artist: "Evelyn Lark",
          album: "Quiet Sea",
        },
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.4,
        "lyric-source",
        "Established outgoing lyric composition.",
      ),
      reviewFrame(
        0.85,
        "lyric-to-lyric",
        "Incoming cues replace all outgoing cues within inherited geometry.",
      ),
      reviewFrame(
        2.6,
        "unknown-paused",
        "Incoming artwork and compact metadata retain an empty lyric area.",
      ),
      reviewFrame(
        6.9,
        "before-paused-expiry",
        "Pausing does not restart the five-second discovery deadline.",
      ),
      reviewFrame(
        7.3,
        "expiry-exit",
        "Unknown lyrics expire and composition movement returns to regular.",
      ),
      reviewFrame(
        7.8,
        "expiry-settled",
        "The paused song settles in regular composition.",
      ),
      reviewFrame(
        8.2,
        "entry-before-replacement",
        "Incoming lyrics establish entry.",
      ),
      reviewFrame(
        8.35,
        "inherited-entry",
        "A replacement continues the unfinished entry with no old cues.",
      ),
      reviewFrame(
        8.65,
        "discovery-during-entry",
        "Incoming information selects live lyrics during movement.",
      ),
      reviewFrame(
        9.7,
        "known-long-opening",
        "Known distant lyrics immediately select exit.",
      ),
      reviewFrame(
        9.9,
        "inherited-exit",
        "Replacement preserves the intermediate exit geometry.",
      ),
      reviewFrame(
        10.5,
        "discovery-reverses-exit",
        "Discovery retargets the current geometry toward lyrics.",
      ),
      reviewFrame(
        15.3,
        "first-deadline-pending",
        "Unknown lyrics remain within the current song's grace.",
      ),
      reviewFrame(
        16.1,
        "new-song-deadline",
        "A further replacement starts its own independent grace.",
      ),
      reviewFrame(
        16.8,
        "discovery-before-expiry",
        "Discovered current lyrics retain the inherited composition.",
      ),
    ],
  },
  "opening-lyrics": {
    durationSeconds: 6,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-opening.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 2,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 0,
        playback: "paused",
      },
      {
        atSeconds: 3,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "Signals at Sunrise",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 3.3,
        fixture: "src/shared/fixtures/lyrics-opening.json",
        positionSeconds: 0.3,
      },
    ],
    reviewFrames: [
      reviewFrame(0.45, "regular-source", "Outgoing regular composition."),
      reviewFrame(
        0.8,
        "immediate-entry-overlap",
        "Incoming reveal overlaps lyric geometry movement; the short opening cue has already passed.",
      ),
      reviewFrame(
        0.95,
        "immediate-reveal-end",
        "Now Playing reveal completes while lyric entry continues.",
      ),
      reviewFrame(
        1.15,
        "immediate-entry-settled",
        "Current lyrics settle without replaying the opening cues.",
      ),
      reviewFrame(
        3.25,
        "discovery-before",
        "Incoming regular composition is already revealing.",
      ),
      reviewFrame(
        3.4,
        "discovery-overlap",
        "Discovered lyrics enter from current regular geometry during the reveal.",
      ),
      reviewFrame(
        3.6,
        "discovery-midpoint",
        "Word movement and reel travel continue after the Now Playing reveal.",
      ),
      reviewFrame(
        3.95,
        "discovery-settled",
        "The live cue destination settles without restarting the song reveal.",
      ),
    ],
  },
  "selective-fields": {
    durationSeconds: 12,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "A second song",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 1.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title:
            "The Long Road Past the Observatory and the Quiet Sea Beneath a Thousand Distant Stars",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 2.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "A third song",
          artist: "The Evening Ensemble",
          album: "After the Horizon",
        },
      },
      {
        atSeconds: 3.5,
        fixture: "src/shared/fixtures/light-artwork.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "A fourth song",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 4.5,
        fixture: "src/shared/fixtures/light-artwork.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "A fourth song",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
        trackedOutput: {
          name: "Renamed Speaker System",
        },
        trackedZone: {
          id: "grouped-zone",
          name: "Living Room + Kitchen",
        },
      },
      {
        atSeconds: 5.5,
        fixture: "src/shared/fixtures/light-artwork.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "A fourth song",
          artist: "Evelyn Lark & The Orbital Choir",
          album: null,
        },
      },
      {
        atSeconds: 6.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "An invisible destination",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 6.6,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "Latest destination",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 6.9,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "Interrupted visible destination",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 8,
        fixture: "src/shared/fixtures/lyrics-reel-lift-tour.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "Interrupted visible destination",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
      {
        atSeconds: 10,
        fixture: "src/shared/fixtures/lyrics-reel-lift-tour.json",
        positionSeconds: 0,
        nowPlaying: {
          title: "Another lyric track",
          artist: "Evelyn Lark & The Orbital Choir",
          album: "Signals from the Quiet Sea",
        },
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.6,
        "same-album-departure",
        "Only Title departs; Artist, Album, status, identities and artwork remain visible.",
      ),
      reviewFrame(
        0.85,
        "same-album-reveal",
        "Incoming Title reveals over retained content.",
      ),
      reviewFrame(
        1.85,
        "wrapping-reflow",
        "Retained credits move continuously as Title wraps.",
      ),
      reviewFrame(
        2.85,
        "changed-credits",
        "Changed Title, Artist and Album reveal together.",
      ),
      reviewFrame(
        3.85,
        "palette-reveal",
        "Visible foreground colors interpolate with artwork and background.",
      ),
      reviewFrame(
        4.6,
        "identity-departure",
        "Only changed Output and Zone values depart; labels and separator remain.",
      ),
      reviewFrame(
        5.85,
        "missing-album",
        "Missing Album clears its outgoing value.",
      ),
      reviewFrame(
        6.8,
        "latest-destination",
        "An obsolete invisible destination must never appear.",
      ),
      reviewFrame(
        7.2,
        "interrupted-reveal",
        "Visible replacement retires from its current opacity.",
      ),
      reviewFrame(
        8.65,
        "lyrics-entry",
        "Existing Lyric Composition Transition retains its movement.",
      ),
      reviewFrame(
        10.15,
        "lyric-replacement",
        "Track replacement fades lyrics even if the text is identical.",
      ),
      reviewFrame(
        10.7,
        "lyric-destination",
        "Latest lyrics and retained compact metadata settle together.",
      ),
    ],
  },
  "metadata-updates": {
    durationSeconds: 8,
    initialFixture: "src/shared/fixtures/long-metadata.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 82,
        nowPlaying: { title: null, artist: null, album: null },
      },
      {
        atSeconds: 1.5,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 0,
        nowPlaying: {
          title:
            "An Imaginary Catalogue of Constellations Observed Through the Longest Night of the Turning Year",
          artist: null,
          album: null,
        },
      },
      {
        atSeconds: 1.6,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 0.1,
        nowPlaying: {
          title:
            "An Imaginary Catalogue of Constellations Observed Through the Longest Night of the Turning Year",
          artist:
            "The Society of Patient Astronomers and the Metropolitan Chamber Orchestra of the Northern Coast",
          album: null,
        },
      },
      {
        atSeconds: 1.85,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 0.35,
        nowPlaying: {
          title:
            "An Imaginary Catalogue of Constellations Observed Through the Longest Night of the Turning Year",
          artist:
            "The Society of Patient Astronomers and the Metropolitan Chamber Orchestra of the Northern Coast",
          album:
            "Collected Nocturnes for Temporary Cities, Fading Radio Signals, and the Memory of Unmapped Roads",
        },
      },
      {
        atSeconds: 3,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 168,
      },
      {
        atSeconds: 3.1,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 168.1,
        nowPlaying: { title: null, artist: null, album: null },
      },
      {
        atSeconds: 3.35,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 168.35,
      },
      {
        atSeconds: 5,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 170,
        nowPlaying: { title: null, artist: null, album: null },
      },
      {
        atSeconds: 5.7,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 170.7,
      },
      {
        atSeconds: 5.8,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 170.8,
        nowPlaying: {
          title: "Last Light on Phobos",
          artist: null,
          album: null,
        },
      },
      {
        atSeconds: 6,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 0,
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.6,
        "ordinary-departure",
        "Only metadata retires; artwork, status and timing stay visible.",
      ),
      reviewFrame(
        1.7,
        "latest-invisible-group",
        "Compatible enrichment keeps the original departure deadline.",
      ),
      reviewFrame(
        1.95,
        "retargeted-reveal",
        "New metadata retires from its partially visible appearance.",
      ),
      reviewFrame(
        2.5,
        "long-metadata-settled",
        "Long title and credits fit together without clipping.",
      ),
      reviewFrame(
        3.2,
        "track-departure",
        "Conflicting metadata uses the Now Playing Transition.",
      ),
      reviewFrame(
        3.6,
        "track-reveal-enrichment",
        "Compatible metadata preserves the whole transition clock.",
      ),
      reviewFrame(
        4.5,
        "lyric-composition",
        "The compact masthead fits above live lyrics.",
      ),
      reviewFrame(
        5.1,
        "masthead-departure",
        "Masthead fades while the Lyric Reel remains visible.",
      ),
      reviewFrame(
        5.95,
        "masthead-retarget",
        "Repeated updates preserve lyric motion.",
      ),
      reviewFrame(
        6.6,
        "superseding-track",
        "Track replacement wins over pending metadata.",
      ),
    ],
  },
  "artwork-updates": {
    durationSeconds: 10,
    initialFixture: "src/shared/fixtures/missing-artwork.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 82,
      },
      {
        atSeconds: 1.5,
        fixture: "src/shared/fixtures/artwork-revision-changed.json",
        positionSeconds: 83,
      },
      {
        atSeconds: 1.65,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 83.15,
      },
      {
        atSeconds: 2.5,
        fixture: "src/shared/fixtures/missing-artwork.json",
        positionSeconds: 84,
      },
      {
        atSeconds: 3.2,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 84.7,
      },
      {
        atSeconds: 3.35,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 0,
        artwork: null,
      },
      {
        atSeconds: 3.5,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 0.15,
      },
      {
        atSeconds: 3.7,
        fixture: "src/shared/fixtures/long-metadata.json",
        positionSeconds: 0.35,
        artwork: {
          revision: 9,
          path: "src/shared/fixtures/artwork/revised.jpg",
        },
      },
      {
        atSeconds: 4.35,
        fixture: "src/shared/fixtures/missing-artwork.json",
        positionSeconds: 167.35,
      },
      {
        atSeconds: 5,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 168,
        artwork: null,
      },
      {
        atSeconds: 7.1,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 170.1,
      },
      {
        atSeconds: 7.65,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 170.65,
        artwork: {
          revision: 9,
          path: "src/shared/fixtures/artwork/light.jpg",
        },
      },
      {
        atSeconds: 8.5,
        fixture: "src/shared/fixtures/lyrics-one-line.json",
        positionSeconds: 171.5,
        artwork: {
          revision: 10,
          path: "src/shared/fixtures/artwork/unavailable.jpg",
        },
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.3,
        "fallback",
        "Readable Now Playing with fallback artwork.",
      ),
      reviewFrame(
        0.65,
        "artwork-arriving",
        "Artwork and palette crossfade while text stays readable.",
      ),
      reviewFrame(
        0.9,
        "artwork-supplied",
        "Supplied artwork with uninterrupted timing.",
      ),
      reviewFrame(
        1.6,
        "revision-midpoint",
        "The artwork revision blends with the current appearance.",
      ),
      reviewFrame(
        1.8,
        "revision-retargeted",
        "Repeated artwork retargets the visible blend without retiring text.",
      ),
      reviewFrame(
        2.65,
        "artwork-removing",
        "Removal crossfades to the established fallback.",
      ),
      reviewFrame(
        3.3,
        "before-track-replacement",
        "Artwork is still changing when a new track supersedes it.",
      ),
      reviewFrame(
        3.55,
        "destination-artwork-during-departure",
        "New artwork joins the invisible destination without restarting departure.",
      ),
      reviewFrame(
        3.75,
        "destination-artwork-during-reveal",
        "Artwork updates within the coordinated track reveal.",
      ),
      reviewFrame(
        4.2,
        "replacement-settled",
        "Only the latest track and artwork remain.",
      ),
      reviewFrame(
        6.7,
        "lyrics-fallback",
        "Synchronized lyrics remain visible with fallback artwork.",
      ),
      reviewFrame(
        7.25,
        "lyrics-artwork-arrival",
        "Natural Cue Handoff and artwork arrival run together.",
      ),
      reviewFrame(
        7.8,
        "lyrics-artwork-revision",
        "A further artwork revision preserves the established Lyric Reel.",
      ),
      reviewFrame(
        8.1,
        "lyrics-artwork-settled",
        "The active cue and supplied artwork reach their destinations.",
      ),
      reviewFrame(
        8.65,
        "artwork-failure",
        "Unusable artwork crossfades to fallback with lyrics retained.",
      ),
      reviewFrame(
        9.1,
        "failure-settled",
        "Fallback presentation keeps all live text.",
      ),
    ],
  },
  "timing-stability": {
    durationSeconds: 26,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/timing-stability.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 1.5,
        fixture: "src/shared/fixtures/timing-stability.json",
        positionSeconds: 0,
        playback: "playing",
      },
      {
        atSeconds: 7,
        fixture: "src/shared/fixtures/timing-stability.json",
        positionSeconds: 4.5,
        playback: "playing",
        durationSeconds: 266,
      },
      {
        atSeconds: 8,
        fixture: "src/shared/fixtures/timing-stability.json",
        positionSeconds: 5.5,
        playback: "paused",
        durationSeconds: 266,
      },
      {
        atSeconds: 9,
        fixture: "src/shared/fixtures/lyrics-timing-stability.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 12,
        fixture: "src/shared/fixtures/lyrics-timing-stability.json",
        positionSeconds: 3,
        durationSeconds: null,
      },
      {
        atSeconds: 18,
        fixture: "src/shared/fixtures/lyrics-timing-stability.json",
        positionSeconds: 9,
      },
      {
        atSeconds: 19,
        fixture: "src/shared/fixtures/lyrics-timing-stability.json",
        positionSeconds: 10,
        playback: "paused",
      },
      {
        atSeconds: 20,
        fixture: "src/shared/fixtures/lyrics-timing-stability.json",
        positionSeconds: 10,
      },
      {
        atSeconds: 21,
        fixture: "src/shared/fixtures/timing-stability.json",
        playback: "playing",
        positionSeconds: 11,
        durationSeconds: 266,
      },
      { atSeconds: 23, fixture: "src/shared/fixtures/disconnected.json" },
      { atSeconds: 24, fixture: "src/shared/fixtures/stopped.json" },
    ],
    reviewFrames: [
      reviewFrame(
        1.2,
        "starting-quiet",
        "Three-line Title with quiet timing space.",
      ),
      reviewFrame(
        1.8,
        "playing-quiet",
        "Playing retains the Starting geometry.",
      ),
      reviewFrame(
        5.75,
        "unavailable-midpoint",
        "Unchanged metadata stays aligned during timing expiry.",
      ),
      reviewFrame(
        6.2,
        "unavailable-settled",
        "Genuine unavailable timing after grace.",
      ),
      reviewFrame(
        7.2,
        "numeric-midpoint",
        "Numeric recovery does not displace metadata.",
      ),
      reviewFrame(
        7.6,
        "numeric-settled",
        "Numeric progress within the same reserved space.",
      ),
      reviewFrame(8.25, "paused", "Paused retains the same three-line Title."),
      reviewFrame(
        9.25,
        "lyric-entry",
        "Artwork yields space as compact metadata takes ownership.",
      ),
      reviewFrame(
        10.75,
        "first-cue-rising",
        "The first cue rises from below the Primary Position.",
      ),
      reviewFrame(
        15.5,
        "blank-context",
        "Intentional Blank retains available Lyric Reel context.",
      ),
      reviewFrame(
        17.25,
        "lyric-unavailable-midpoint",
        "Timing expiry leaves the compact masthead in place.",
      ),
      reviewFrame(
        17.7,
        "repeated-refrain",
        "Repeated refrain retains Reel Lift and settled context.",
      ),
      reviewFrame(
        18.2,
        "lyric-recovery-midpoint",
        "Numeric recovery retains compact geometry.",
      ),
      reviewFrame(
        18.6,
        "lyric-recovery-settled",
        "Recovered timing and stable lyric composition.",
      ),
      reviewFrame(
        19.25,
        "lyric-paused",
        "Paused preserves the lyric masthead and artwork.",
      ),
      reviewFrame(
        20.25,
        "lyric-playing",
        "Playing resumes in the same composition.",
      ),
      reviewFrame(
        21.2,
        "lyric-exit-early",
        "Compact metadata grows into its ordinary layout as the reel rolls downward.",
      ),
      reviewFrame(
        21.4,
        "lyric-exit-middle",
        "Replacement Titles never coexist during exit.",
      ),
      reviewFrame(
        22,
        "lyric-exit-settled",
        "Ordinary metadata resumes its settled layout.",
      ),
      reviewFrame(
        24.1,
        "disconnected-retiring",
        "Disconnected copy fades out before Idle appears.",
      ),
      reviewFrame(
        24.2,
        "disconnected-final",
        "No competing Full-field messages before the swap.",
      ),
      reviewFrame(
        24.3,
        "idle-arriving",
        "Idle arrives after Disconnected has retired.",
      ),
      reviewFrame(
        24.9,
        "idle-settled",
        "Idle retains its complete readable message.",
      ),
    ],
  },
  "short-blanks": {
    durationSeconds: 22,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-short-blanks.json",
        positionSeconds: 0,
      },
    ],
    reviewFrames: [
      reviewFrame(
        4.25,
        "no-blank-baseline",
        "Uninterrupted compact handoff at the cue timestamp.",
      ),
      reviewFrame(
        6.05,
        "100ms-blank-entry",
        "The short Intentional Blank starts at its own timestamp.",
      ),
      reviewFrame(
        6.35,
        "100ms-blank",
        "Lyrics return during the unfinished 100 ms blank departure.",
      ),
      reviewFrame(
        8.15,
        "300ms-blank-entry",
        "The current cue departs before the next cue activates.",
      ),
      reviewFrame(
        8.55,
        "300ms-blank",
        "Lyrics return during the unfinished 300 ms blank departure.",
      ),
      reviewFrame(
        10.45,
        "500ms-blank-settled",
        "The longer departure settles before lyrics return.",
      ),
      reviewFrame(
        10.75,
        "500ms-blank",
        "Lyrics return after the 500 ms blank settles.",
      ),
      reviewFrame(
        15.05,
        "tall-to-short-300ms-blank",
        "A tall cue departs across a short blank without a forced dwell.",
      ),
      reviewFrame(
        17,
        "longer-blank-context",
        "A longer blank settles with context and an empty Primary Position.",
      ),
      reviewFrame(
        18.15,
        "longer-blank-promotion",
        "The returning cue lifts out of the longer blank at its timestamp.",
      ),
      reviewFrame(
        21.5,
        "single-final-exit",
        "Ordinary Now Playing returns after the final hold.",
      ),
    ],
  },
  "blank-lifecycle": {
    durationSeconds: 17,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-all-blank.json",
        positionSeconds: 0,
      },
      {
        atSeconds: 2,
        fixture: "src/shared/fixtures/lyrics-long-blank.json",
        positionSeconds: 6,
      },
      {
        atSeconds: 4,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 8,
      },
      {
        atSeconds: 4.2,
        fixture: "src/shared/fixtures/lyrics-long-blank.json",
        positionSeconds: 50,
      },
      {
        atSeconds: 6,
        fixture: "src/shared/fixtures/lyrics-long-blank.json",
        positionSeconds: 94,
      },
    ],
    reviewFrames: [
      reviewFrame(
        1.5,
        "all-blank-ordinary",
        "An all-blank timeline retains ordinary Now Playing.",
      ),
      reviewFrame(
        2.3,
        "late-entry-into-blank",
        "Artwork dominates entry directly into a settled blank.",
      ),
      reviewFrame(
        3,
        "settled-blank-context",
        "The packed Lyric Reel surrounds an empty Primary Position.",
      ),
      reviewFrame(
        4.4,
        "blank-entry-reversal",
        "Timeline return reverses exit into a long internal blank.",
      ),
      reviewFrame(
        5.5,
        "long-blank-context",
        "The 90-second blank retains the same composition and context.",
      ),
      reviewFrame(
        7.25,
        "return-out-of-blank",
        "Lyrics return at their cue timestamp after a seek into the internal blank.",
      ),
      reviewFrame(
        12.8,
        "trailing-blank-context",
        "Trailing blanks retain packed earlier context with no upcoming cues.",
      ),
      reviewFrame(
        14,
        "consecutive-trailing-blank",
        "Consecutive trailing blanks do not restart motion.",
      ),
      reviewFrame(
        16.3,
        "final-entry-hold-exit",
        "One exit after the hold following the final blank entry.",
      ),
    ],
  },
  "reel-lift-tour": {
    durationSeconds: 12,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-reel-lift-tour.json",
        positionSeconds: 0,
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.4,
        "ordinary-now-playing",
        "Ordinary Now Playing before lyrics enter.",
      ),
      reviewFrame(
        0.45,
        "lyrics-entry-before",
        "Last frame expected before lyric entry.",
      ),
      reviewFrame(0.55, "lyrics-entry-early", "Early lyric composition entry."),
      reviewFrame(
        0.79,
        "lyrics-entry-midpoint",
        "Midpoint of lyric composition entry.",
      ),
      reviewFrame(
        1.1,
        "lyrics-entry-settled",
        "Lyric composition settled while the first cue remains upcoming.",
      ),
      reviewFrame(
        3.5,
        "natural-cue-handoff-before",
        "First cue before the Natural Cue Handoff.",
      ),
      reviewFrame(
        3.6,
        "natural-cue-handoff-outgoing",
        "Outgoing first cue during the Natural Cue Handoff.",
      ),
      reviewFrame(
        3.75,
        "natural-cue-handoff-midpoint",
        "Incoming cue owns focus at the midpoint of the Natural Cue Handoff.",
      ),
      reviewFrame(
        3.9,
        "natural-cue-handoff-incoming",
        "Incoming second cue during the Natural Cue Handoff.",
      ),
      reviewFrame(
        4.0,
        "natural-cue-handoff-settled",
        "Second cue settled after the Natural Cue Handoff.",
      ),
      reviewFrame(
        5.6,
        "intentional-blank-before",
        "Second cue before the Intentional Blank.",
      ),
      reviewFrame(
        5.85,
        "intentional-blank-midpoint",
        "Transition into the Intentional Blank.",
      ),
      reviewFrame(
        6.0,
        "intentional-blank-settled",
        "Intentional Blank settled.",
      ),
      reviewFrame(
        7.5,
        "intentional-blank-exit-before",
        "Intentional Blank before the next cue.",
      ),
      reviewFrame(
        7.75,
        "intentional-blank-exit-midpoint",
        "Transition out of the Intentional Blank.",
      ),
      reviewFrame(
        8.0,
        "intentional-blank-exit-settled",
        "Final lyric cue settled.",
      ),
      reviewFrame(
        10.95,
        "lyrics-exit-before",
        "Final lyric cue before composition exit.",
      ),
      reviewFrame(
        11.35,
        "lyrics-exit-midpoint",
        "Midpoint of lyric composition exit.",
      ),
      reviewFrame(
        11.7,
        "lyrics-exit-settled",
        "Ordinary Now Playing restored after lyrics.",
      ),
    ],
  },
  "wrapping-progression": {
    durationSeconds: 14,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-wrapping-progression.json",
        positionSeconds: 0,
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.4,
        "ordinary-now-playing",
        "Ordinary Now Playing before lyrics enter.",
      ),
      reviewFrame(
        1.75,
        "one-line-cue-entry",
        "First cue rises after composition preparation.",
      ),
      reviewFrame(
        2.0,
        "one-line-cue-settled",
        "One-line cue with its available Lyric Reel context settled.",
      ),
      reviewFrame(
        2.95,
        "one-to-one-midpoint",
        "Natural Cue Handoff between one-line cues.",
      ),
      reviewFrame(
        3.9,
        "one-to-one-settled",
        "Second one-line cue hierarchy settled.",
      ),
      reviewFrame(
        4.15,
        "short-to-longer-midpoint",
        "Natural Cue Handoff from a short cue to a wrapping cue.",
      ),
      reviewFrame(5.1, "longer-cue-settled", "Wrapping cue hierarchy settled."),
      reviewFrame(
        5.35,
        "longer-to-short-midpoint",
        "Natural Cue Handoff from a wrapping cue to a short cue.",
      ),
      reviewFrame(
        6.55,
        "short-to-next-wrapping-midpoint",
        "Natural Cue Handoff toward the next wrapping cue.",
      ),
      reviewFrame(
        7.75,
        "wrapping-to-wrapping-midpoint",
        "Two wrapping cues exchange focal ownership.",
      ),
      reviewFrame(
        8.95,
        "short-to-tall-midpoint",
        "Natural Cue Handoff into a taller Pango-wrapped cue.",
      ),
      reviewFrame(
        9.9,
        "tall-cue-settled",
        "Taller focal cue settled with space-limited Lyric Reel context.",
      ),
      reviewFrame(
        10.15,
        "tall-to-short-midpoint",
        "Taller cue shrinking into earlier context during continuous Reel Lift.",
      ),
      reviewFrame(
        11.35,
        "short-to-oversized-midpoint",
        "Natural Cue Handoff into the oversized cue.",
      ),
      reviewFrame(
        12.3,
        "oversized-cue-settled",
        "Oversized focal cue settled with geometrically visible context.",
      ),
      reviewFrame(
        12.55,
        "oversized-to-short-midpoint",
        "Oversized cue shrinking into earlier Lyric Reel context.",
      ),
      reviewFrame(
        13.5,
        "final-short-settled",
        "Short destination cue settled after an oversized source.",
      ),
    ],
  },
  "timeline-edge-cases": {
    durationSeconds: 13,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-timeline-edge-cases.json",
        positionSeconds: 0,
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.9,
        "leading-intentional-blank-settled",
        "Leading blanks retain ordinary Now Playing until preparation for the first nonblank cue.",
      ),
      reviewFrame(
        1.4,
        "consecutive-intentional-blank-settled",
        "Consecutive leading blanks do not advance composition entry.",
      ),
      reviewFrame(
        5.15,
        "first-cue-settled",
        "First nonblank cue after the leading Intentional Blanks.",
      ),
      reviewFrame(
        5.68,
        "identical-natural-cue-handoff",
        "Identical adjacent text still performs Reel Lift.",
      ),
      reviewFrame(
        5.95,
        "interrupted-natural-cue-handoff-result",
        "A newer cue wins before the identical-text lift can settle.",
      ),
      reviewFrame(
        6.72,
        "middle-intentional-blank-midpoint",
        "A middle Intentional Blank retains context around an empty Primary Position.",
      ),
      reviewFrame(
        7.75,
        "intentional-blank-exit-midpoint",
        "A nonblank cue returns from the Intentional Blank interval.",
      ),
      reviewFrame(
        9.8,
        "long-gap-retains-cue",
        "An unmarked timestamp gap retains the selected cue.",
      ),
      reviewFrame(
        12.25,
        "trailing-intentional-blank-settled",
        "A trailing Intentional Blank remains inside the Synchronized Lyric Composition.",
      ),
    ],
  },
  "availability-reversal": {
    durationSeconds: 5.5,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-seek-tour.json",
        positionSeconds: 1.5,
      },
      {
        atSeconds: 2.4,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 1.5,
      },
      {
        atSeconds: 2.7,
        fixture: "src/shared/fixtures/lyrics-seek-tour.json",
        positionSeconds: 1.5,
      },
      {
        atSeconds: 4.4,
        fixture: "src/shared/fixtures/playing.json",
        positionSeconds: 1.5,
      },
    ],
    reviewFrames: [
      reviewFrame(
        0.75,
        "late-timeline-entry",
        "Late lyric availability begins in-place entry.",
      ),
      reviewFrame(
        1.2,
        "late-timeline-settled",
        "Late lyric composition settled.",
      ),
      reviewFrame(
        2.55,
        "timeline-loss-exit",
        "Lyric availability loss begins in-place exit.",
      ),
      reviewFrame(
        2.85,
        "entry-exit-reversal",
        "Availability returns before exit settles.",
      ),
      reviewFrame(
        3.35,
        "reversal-settled",
        "Reversed composition entry settles on lyrics.",
      ),
      reviewFrame(
        4.7,
        "final-timeline-loss",
        "Final availability loss returns toward ordinary metadata.",
      ),
      reviewFrame(
        5.1,
        "ordinary-restored",
        "Ordinary Now Playing restored after lyric loss.",
      ),
    ],
  },
  "timeline-revision": {
    durationSeconds: 3.6,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-revision-before.json",
        positionSeconds: 1.5,
      },
      {
        atSeconds: 2.4,
        fixture: "src/shared/fixtures/lyrics-revision-after.json",
        positionSeconds: 1.5,
      },
    ],
    reviewFrames: [
      reviewFrame(
        1.3,
        "original-current-settled",
        "Original timeline entry is focal.",
      ),
      reviewFrame(
        2.35,
        "timeline-revision-before",
        "Stable frame immediately before correction.",
      ),
      reviewFrame(
        2.55,
        "revised-current-installed",
        "Corrected current cue installs directly.",
      ),
      reviewFrame(
        2.9,
        "revision-remains-settled",
        "Corrected timeline remains at its endpoint.",
      ),
    ],
  },
  "external-seek": {
    durationSeconds: 6.5,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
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
    ],
    reviewFrames: [
      reviewFrame(
        0.35,
        "ordinary-before-boundary-seek",
        "Ordinary Now Playing before the seek across the first cue boundary.",
      ),
      reviewFrame(
        0.65,
        "seek-across-composition-start-entry",
        "The seek across the first cue boundary begins lyric composition entry.",
      ),
      reviewFrame(
        1.2,
        "first-cue-settled",
        "The first cue settles directly after the boundary seek.",
      ),
      reviewFrame(
        2.85,
        "external-seek-before",
        "Stable frame immediately before the external seek window.",
      ),
      reviewFrame(
        3.15,
        "external-seek-result",
        "First expected frame after the external seek.",
      ),
      reviewFrame(
        3.35,
        "external-seek-settled",
        "Skipped-cue destination settled.",
      ),
      reviewFrame(
        4.35,
        "seek-past-composition-end",
        "A seek past the final hold begins lyric composition exit.",
      ),
      reviewFrame(
        4.9,
        "seek-past-composition-end-settled",
        "The after-lyrics destination is ordinary Now Playing.",
      ),
      reviewFrame(
        5.55,
        "seek-across-composition-start",
        "A seek back across the first cue begins lyric composition entry.",
      ),
      reviewFrame(
        6.15,
        "seek-across-composition-start-settled",
        "The destination cue is focal without cue travel.",
      ),
    ],
  },
  "paused-handoff": {
    durationSeconds: 5.4,
    initialFixture: "src/shared/fixtures/playing.json",
    publications: [
      {
        atSeconds: 0.5,
        fixture: "src/shared/fixtures/lyrics-reel-lift-tour.json",
        positionSeconds: 0,
      },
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
    ],
    reviewFrames: [
      reviewFrame(
        3.65,
        "handoff-before-pause",
        "The incoming cue rises before its timestamp.",
      ),
      reviewFrame(
        4.0,
        "paused-handoff-frozen",
        "The handoff freezes partway when playback pauses.",
      ),
      reviewFrame(
        4.6,
        "paused-handoff-still-frozen",
        "The same phase remains visible while paused.",
      ),
      reviewFrame(
        4.85,
        "resumed-handoff",
        "The handoff continues from the paused playback position.",
      ),
      reviewFrame(
        5.1,
        "resumed-handoff-settled",
        "The incoming cue is fully emphasized after its timestamp.",
      ),
    ],
  },
};

export function listLyricMotionExamples() {
  return Object.keys(examples);
}

export function parseLyricMotionCaptureRequest(arguments_) {
  const request = {
    example: "reel-lift-tour",
    help: false,
    listExamples: false,
    output: undefined,
    reducedAnimation: false,
    lossless: false,
    resolution: defaultResolution,
  };
  const seen = new Set();
  for (let index = 0; index < arguments_.length; index += 1) {
    const option = arguments_[index];
    if (seen.has(option)) {
      throw new Error(`duplicate lyric motion capture option: ${option}`);
    }
    seen.add(option);
    switch (option) {
      case "--help":
        request.help = true;
        break;
      case "--list-examples":
        request.listExamples = true;
        break;
      case "--example":
        request.example = requiredValue(arguments_, ++index, option);
        break;
      case "--output":
        request.output = requiredValue(arguments_, ++index, option);
        break;
      case "--reduced-animation":
        request.reducedAnimation = true;
        break;
      case "--lossless":
        request.lossless = true;
        break;
      case "--resolution":
        request.resolution = parseResolution(
          requiredValue(arguments_, ++index, option),
        );
        break;
      default:
        throw new Error(`unknown lyric motion capture option: ${option}`);
    }
  }
  if (request.help && arguments_.length !== 1) {
    throw new Error("--help cannot be combined with capture options");
  }
  if (request.listExamples && arguments_.length !== 1) {
    throw new Error("--list-examples cannot be combined with capture options");
  }
  if (!(request.example in examples)) {
    throw new Error(`unknown lyric motion example: ${request.example}`);
  }
  return request;
}

export function buildLyricMotionCapturePlan(
  request,
  { workingDirectory = process.cwd() } = {},
) {
  const example = examples[request.example];
  if (example === undefined) {
    throw new Error(`unknown lyric motion example: ${request.example}`);
  }
  return {
    example: request.example,
    reducedAnimation: request.reducedAnimation,
    lossless: request.lossless,
    resolution: { ...request.resolution },
    durationSeconds: example.durationSeconds,
    initialFixture: example.initialFixture,
    publications: example.publications.map((publication) => ({
      ...publication,
    })),
    reviewFrames: example.reviewFrames.map((frame) => ({ ...frame })),
    outputDirectory:
      request.output === undefined
        ? undefined
        : path.resolve(workingDirectory, request.output),
  };
}

export function buildLyricMotionCaptureEnvironment(
  environment,
  display,
  resolution,
  socketPath,
  reducedAnimation = false,
) {
  const captureEnvironment = {
    ...environment,
    DISPLAY: display,
    GDK_BACKEND: "x11",
    NO_AT_BRIDGE: "1",
    ROONSCAPE_CAPTURE_VIEWPORT: `${resolution.width}x${resolution.height}`,
    ROONSCAPE_SOCKET: socketPath,
    ROONSCAPE_WINDOWED: "1",
  };
  for (const name of [
    "ROONSCAPE_CAPTURE_CONTROL",
    "ROONSCAPE_FIXTURE",
    "ROONSCAPE_FIXTURE_AUTO_CLOSE_MS",
    "ROONSCAPE_FIXTURE_CONTROL",
    "ROONSCAPE_STATIC_FIXTURE",
    "ROONSCAPE_CAPTURE_REDUCED_ANIMATION",
  ]) {
    delete captureEnvironment[name];
  }
  if (reducedAnimation) {
    captureEnvironment.ROONSCAPE_CAPTURE_REDUCED_ANIMATION = "1";
  }
  return captureEnvironment;
}

export function executeLyricMotionCapturePlan(plan, { sessionAdapter }) {
  return sessionAdapter.execute(plan);
}

export function createNativeLyricMotionCaptureSessionAdapter(options = {}) {
  return {
    execute: (plan) => runNativeLyricMotionCapture(plan, options),
  };
}

export function reanchorLyricMotionSnapshot(
  fixture,
  {
    positionSeconds,
    revision,
    sampledAt,
    playback = fixture.playback,
    durationSeconds = fixture.timing?.durationSeconds,
    artwork = fixture.artwork,
    nowPlaying = fixture.nowPlaying,
    trackedOutput = fixture.trackedOutput,
    trackedZone = fixture.trackedZone,
  },
) {
  return {
    ...structuredClone(fixture),
    revision,
    playback,
    artwork: structuredClone(artwork),
    nowPlaying: structuredClone(nowPlaying),
    trackedOutput: structuredClone(trackedOutput),
    trackedZone: structuredClone(trackedZone),
    timing:
      fixture.timing === null
        ? null
        : {
            ...fixture.timing,
            durationSeconds,
            position: {
              seconds: positionSeconds,
              sampledAt,
            },
          },
  };
}

export function recordingElapsedSeconds(
  recordingStartedAtMilliseconds,
  observedAtMilliseconds = performance.now(),
) {
  return Math.max(
    0,
    (observedAtMilliseconds - recordingStartedAtMilliseconds) / 1_000,
  );
}

export function assertPublicationChronology(publications, framesPerSecond) {
  const toleranceSeconds = 1 / framesPerSecond + 0.02;
  const paintToleranceFrames = 10;
  for (const publication of publications) {
    if (
      Math.abs(publication.publishedAtSeconds - publication.atSeconds) >
      toleranceSeconds
    ) {
      throw new Error(
        `publication scheduled at ${publication.atSeconds.toFixed(2)}s was issued at ${publication.publishedAtSeconds.toFixed(2)}s`,
      );
    }
    if (publication.expectedPaintAtSeconds === undefined) {
      continue;
    }
    if (publication.acknowledgedAtSeconds === undefined) {
      throw new Error(
        `renderer did not acknowledge an expected lyric paint for publication at ${publication.atSeconds.toFixed(2)}s`,
      );
    }
    if (publication.acknowledgedAtSeconds < publication.publishedAtSeconds) {
      throw new Error(
        "renderer acknowledged a publication before it was issued",
      );
    }
    const expectedFrame = Math.round(
      publication.expectedPaintAtSeconds * framesPerSecond,
    );
    const acknowledgedFrame = Math.round(
      publication.acknowledgedAtSeconds * framesPerSecond,
    );
    if (Math.abs(acknowledgedFrame - expectedFrame) > paintToleranceFrames) {
      throw new Error(
        `lyric paint expected near encoded frame ${expectedFrame} was acknowledged at frame ${acknowledgedFrame}`,
      );
    }
  }
}

export function expectedLyricPaintAtSeconds(snapshot, publication) {
  const cues = snapshot.lyrics?.cues;
  const firstNonblank = cues?.find((cue) => cue.text.trim().length > 0);
  if (!Array.isArray(cues) || firstNonblank === undefined) {
    return undefined;
  }
  if (
    publication.positionSeconds >
    cues.at(-1).atSeconds + lyricFinalHoldSeconds
  ) {
    return undefined;
  }
  const firstSelectionSeconds = firstNonblank.atSeconds - lyricEntryLeadSeconds;
  if (
    snapshot.playback !== "playing" &&
    publication.positionSeconds < firstSelectionSeconds
  ) {
    return undefined;
  }
  return (
    publication.atSeconds +
    Math.max(0, firstSelectionSeconds - publication.positionSeconds)
  );
}

export function createLyricMotionPublicationSchedule(
  plan,
  { fixtures, publisher, recording, signal },
) {
  // Paint observations follow the recording clock without gating publications.
  const records = new Map();
  let observing = true;
  const roundedElapsedSeconds = () =>
    Math.round(recording.elapsedSeconds() * 100) / 100;
  return {
    acknowledge(revision) {
      const record = records.get(revision);
      if (
        !observing ||
        record === undefined ||
        recording.elapsedSeconds() >= plan.durationSeconds
      )
        return;
      if (record.acknowledgedAtSeconds === undefined)
        record.acknowledgedAtSeconds = roundedElapsedSeconds();
    },
    async run() {
      const publications = [];
      try {
        for (const [index, publication] of plan.publications.entries()) {
          signal?.throwIfAborted();
          await recording.waitUntil(publication.atSeconds);
          signal?.throwIfAborted();
          const revision = index + 3;
          const snapshot = reanchorLyricMotionSnapshot(
            fixtures.get(publication.fixture),
            { ...publication, revision, sampledAt: new Date().toISOString() },
          );
          const expectedPaintAtSeconds = expectedLyricPaintAtSeconds(
            snapshot,
            publication,
          );
          const publicationEndsAtSeconds = Math.min(
            plan.publications[index + 1]?.atSeconds ?? plan.durationSeconds,
            plan.durationSeconds,
          );
          const record = {
            ...publication,
            publishedAtSeconds: roundedElapsedSeconds(),
            ...(expectedPaintAtSeconds !== undefined &&
              expectedPaintAtSeconds < publicationEndsAtSeconds && {
                expectedPaintAtSeconds,
              }),
          };
          publications.push(record);
          records.set(revision, record);
          publisher.publish(snapshot);
        }
        await recording.waitForCompletion();
        signal?.throwIfAborted();
        return publications.map((record) => ({ ...record }));
      } finally {
        observing = false;
        records.clear();
      }
    },
  };
}

export function alignEntryFramesToPaint(reviewFrames, publications) {
  const firstPaint = publications.find(
    ({ expectedPaintAtSeconds, acknowledgedAtSeconds }) =>
      expectedPaintAtSeconds !== undefined &&
      acknowledgedAtSeconds !== undefined,
  );
  if (firstPaint === undefined) {
    return reviewFrames.map((frame) => ({ ...frame }));
  }
  const offsets = new Map([
    ["lyrics-entry-before", -0.05],
    ["lyrics-entry-early", 0.05],
    ["lyrics-entry-midpoint", 0.29],
    ["lyrics-entry-settled", 0.58],
  ]);
  return reviewFrames.map((frame) => {
    const offset = offsets.get(frame.name);
    return offset === undefined
      ? { ...frame }
      : {
          ...frame,
          atSeconds:
            Math.round((firstPaint.acknowledgedAtSeconds + offset) * 100) / 100,
        };
  });
}

export function renderLyricMotionCaptureReadme({
  example,
  resolution,
  framesPerSecond,
  durationSeconds,
  reducedAnimation,
  lossless,
  frames,
}) {
  const lines = [
    `# Lyric motion capture — ${example}`,
    "",
    `Captured from RoonScape Fixture Mode at ${resolution.width}x${resolution.height}, losslessly at ${framesPerSecond} frames per second for ${durationSeconds.toFixed(2)} seconds.`,
    reducedAnimation
      ? "Reduced animation was enabled; semantic updates should appear only at complete endpoints."
      : "Dynamic animation was enabled for full-rate motion review.",
    "",
    `Review images use ${reviewImageFormat(lossless).description}; the source recording remains lossless.`,
    "",
    "These are review targets, not automated visual verdicts. Inspect the full-rate sheets for brief states between the selected frames.",
    "",
    "| File | Recording time | Review target |",
    "| --- | ---: | --- |",
    ...frames.map(
      ({ atSeconds, fileName, observation }) =>
        `| \`${fileName}\` | ${formatRelativeTimestamp(atSeconds, "R")} | ${tableText(observation)} |`,
    ),
    "",
  ];
  return lines.join("\n");
}

export async function createLyricMotionReviewArtifacts(
  sessionDirectory,
  plan,
  signal,
) {
  const state = JSON.parse(
    await readFile(path.join(sessionDirectory, "session.json"), "utf8"),
  );
  const videoPath = path.join(sessionDirectory, "capture.mkv");
  const reviewDirectory = path.join(sessionDirectory, "review");
  const format = reviewImageFormat(plan.lossless);
  await mkdir(reviewDirectory);
  await createFullRateReviewSheets(
    videoPath,
    reviewDirectory,
    { ...state, lossless: plan.lossless },
    signal,
  );

  const frames = [];
  for (const [index, review] of plan.reviewFrames.entries()) {
    signal?.throwIfAborted();
    if (
      !Number.isFinite(review.atSeconds) ||
      review.atSeconds < 0 ||
      review.atSeconds > state.durationSeconds
    ) {
      throw new Error("review frame lies outside the recorded interval");
    }
    const fileName = `${String(index).padStart(2, "0")}-${semanticSlug(review.name)}.${format.extension}`;
    frames.push({ ...review, fileName });
  }
  const thumbnailDirectory = await mkdtemp(
    path.join(sessionDirectory, ".thumbnails."),
  );
  try {
    await extractReviewFrames(
      videoPath,
      frames.map(({ atSeconds, fileName }) => ({
        atSeconds,
        outputPath: path.join(sessionDirectory, fileName),
      })),
      {
        framesPerSecond: state.framesPerSecond,
        lossless: plan.lossless,
        thumbnailDirectory,
        signal,
      },
    );
    await createReviewSheets(
      frames.map(({ fileName }) =>
        path.join(thumbnailDirectory, `${fileName}.png`),
      ),
      [path.join(sessionDirectory, `overview.${format.extension}`)],
      { lossless: plan.lossless, columns: Math.min(5, frames.length), signal },
    );
  } finally {
    await rm(thumbnailDirectory, { force: true, recursive: true });
  }
  await writeFile(
    path.join(sessionDirectory, "README.md"),
    renderLyricMotionCaptureReadme({
      ...plan,
      durationSeconds: state.durationSeconds,
      framesPerSecond: state.framesPerSecond,
      reducedAnimation: plan.reducedAnimation,
      frames,
    }),
  );
  await writeFile(
    path.join(sessionDirectory, "manifest.json"),
    `${JSON.stringify(
      {
        formatVersion: 1,
        source: "Fixture Mode",
        example: plan.example,
        resolution: plan.resolution,
        framesPerSecond: state.framesPerSecond,
        durationSeconds: state.durationSeconds,
        reducedAnimation: plan.reducedAnimation,
        lossless: plan.lossless ?? false,
        initialFixture: plan.initialFixture,
        publications: plan.publications,
        frames,
      },
      null,
      2,
    )}\n`,
  );
  return { frames };
}

function reviewFrame(atSeconds, name, observation) {
  return { atSeconds, name, observation };
}

function requiredValue(arguments_, index, option) {
  const value = arguments_[index];
  if (value === undefined || value.startsWith("--")) {
    throw new Error(`${option} requires a value`);
  }
  return value;
}

function tableText(value) {
  return value.replace(/\s+/g, " ").replace(/\|/g, "\\|").trim();
}

function semanticSlug(value) {
  const slug = value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  if (slug.length === 0) {
    throw new Error(`review frame name cannot form a filename: ${value}`);
  }
  return slug;
}

async function runNativeLyricMotionCapture(
  plan,
  {
    environment = process.env,
    rendererExecutable = defaultRendererExecutable,
    signal,
  },
) {
  const fixtures = await preflightNativeCapture(
    plan,
    environment,
    rendererExecutable,
  );
  const root = await ensureScratchRoot();
  const outputDirectory = await reserveOutputDirectory(plan, root);
  const sessionDirectory = await mkdtemp(path.join(root, "task.lyric-motion."));
  const runtimeDirectory = path.join(sessionDirectory, "runtime");
  const socketPath = path.join(runtimeDirectory, "roonscape.sock");
  const configurationPath = path.join(runtimeDirectory, "display.json");
  const videoPath = path.join(sessionDirectory, "capture.mkv");
  await mkdir(runtimeDirectory, { mode: 0o700 });
  await writeFile(
    configurationPath,
    `${JSON.stringify({
      trackedOutputId: "lyric-motion-capture",
      trackedOutputName: "Speaker System",
      lyricsEnabled: true,
      inactivity: {
        gracePeriodSeconds: 3600,
        dimmedOpacity: 0.35,
        repositionCadenceSeconds: 60,
      },
    })}\n`,
    { mode: 0o600 },
  );

  const firstFixture = [...fixtures.values()].find((fixture) =>
    fixture.lyrics?.cues.some((cue) => cue.text.trim().length > 0),
  );
  if (firstFixture === undefined) {
    throw new Error(
      "lyric motion review requires a nonblank cue for native warm-up",
    );
  }
  let visibleWarmupRevision;
  let publicationSchedule;
  let recordingStartedAtMilliseconds;
  let reportWarmupVisible;
  const warmupVisible = new Promise((resolve) => {
    reportWarmupVisible = resolve;
  });
  const warmupSnapshot = reanchorLyricMotionSnapshot(firstFixture, {
    positionSeconds: firstFixture.lyrics.cues.find(
      (cue) => cue.text.trim().length > 0,
    ).atSeconds,
    revision: 1,
    sampledAt: new Date().toISOString(),
  });
  let publisher;
  let renderer;
  let recorder;
  let nativeSession;
  let failure;
  let executedPlan = plan;
  const cleanupFailures = [];
  try {
    const { startSnapshotPublisher } =
      await import("../src/bridge/dist/src/fixture-publisher.js");
    publisher = await startSnapshotPublisher(warmupSnapshot, socketPath, {
      onLyricsVisible(revision) {
        visibleWarmupRevision = revision;
        reportWarmupVisible();
        publicationSchedule?.acknowledge(revision);
      },
    });
    nativeSession = await createNativeSession({
      ...plan.resolution,
      environment,
      signal,
    });
    const display = nativeSession.environment.DISPLAY;
    const rendererEnvironment = buildLyricMotionCaptureEnvironment(
      nativeSession.environment,
      display,
      plan.resolution,
      socketPath,
      plan.reducedAnimation,
    );
    renderer = startMonitoredProcess(
      rendererExecutable,
      ["--config", configurationPath],
      { cwd: repositoryRoot, environment: rendererEnvironment },
    );
    await renderer.spawned;
    await waitForNativeWindow(
      renderer,
      rendererEnvironment,
      plan.resolution.width,
      plan.resolution.height,
      { signal },
    );
    await waitForPromise(
      warmupVisible,
      renderer,
      "the warm-up lyric frame",
      10_000,
      signal,
    );
    if (visibleWarmupRevision !== 1) {
      throw new Error(
        `renderer reported unexpected warm-up lyric revision ${visibleWarmupRevision}`,
      );
    }

    const initialFixture = fixtures.get(plan.initialFixture);
    publisher.publish(
      reanchorLyricMotionSnapshot(initialFixture, {
        positionSeconds: 0,
        revision: 2,
        sampledAt: new Date().toISOString(),
      }),
    );
    await delay(1_500);
    signal?.throwIfAborted();
    assertProcessRunning(renderer, "lyric motion capture renderer");

    const recordingClockOffset = performance.now() - Date.now();
    recorder = startLosslessRecorder(
      display,
      plan.resolution,
      videoPath,
      rendererEnvironment,
      plan.durationSeconds,
    );
    const recorderCompletion = once(recorder, "close");
    await recorder.spawned;
    recordingStartedAtMilliseconds = await waitFor(
      () => {
        const inputTime = firstRecordedInputMilliseconds(
          recorder.capturedStandardOutput,
        );
        if (inputTime === undefined)
          throw new Error("waiting for first input frame");
        return inputTime + recordingClockOffset;
      },
      recorder,
      "the first recorded input frame",
      { signal },
    );
    assertProcessRunning(recorder, "lyric motion capture recorder");

    publicationSchedule = createLyricMotionPublicationSchedule(plan, {
      fixtures,
      publisher,
      signal,
      recording: {
        elapsedSeconds: () =>
          recordingElapsedSeconds(recordingStartedAtMilliseconds),
        waitUntil: (atSeconds) =>
          waitUntilRecordingTime(
            recordingStartedAtMilliseconds,
            atSeconds,
            recorder,
            renderer,
            signal,
          ),
        waitForCompletion: () =>
          waitForRecordingCompletion({
            recorder,
            recorderCompletion,
            renderer,
            timeoutMilliseconds: (plan.durationSeconds + 120) * 1000,
            signal,
          }),
      },
    });
    const actualPublications = await publicationSchedule.run();
    recorder = undefined;
    const video = await probeCaptureVideo(videoPath, plan.resolution, signal);
    if (video.durationSeconds + 0.1 < plan.durationSeconds) {
      throw new Error(
        `lyric motion recording ended at ${video.durationSeconds.toFixed(2)} seconds; expected ${plan.durationSeconds.toFixed(2)}`,
      );
    }
    assertPublicationChronology(actualPublications, framesPerSecond);
    executedPlan = {
      ...plan,
      publications: actualPublications,
      reviewFrames: alignEntryFramesToPaint(
        plan.reviewFrames,
        actualPublications,
      ),
    };
    await writeFile(
      path.join(sessionDirectory, "session.json"),
      `${JSON.stringify({
        status: "recorded",
        durationSeconds: video.durationSeconds,
        framesPerSecond,
        lossless: plan.lossless,
        resolution: plan.resolution,
        publications: actualPublications,
      })}\n`,
    );
  } catch (error) {
    failure = error;
    await writeFile(
      path.join(sessionDirectory, "diagnostics.log"),
      `${errorMessage(error)}\n`,
    ).catch(() => {});
  } finally {
    for (const [child, description] of [
      [recorder, "lyric motion capture recorder"],
      [renderer, "lyric motion capture renderer"],
    ]) {
      try {
        await stopProcess(child, { description, signal });
      } catch (error) {
        cleanupFailures.push(error);
      }
    }
    if (publisher !== undefined) {
      try {
        await publisher.close();
      } catch (error) {
        cleanupFailures.push(error);
      }
    }
    try {
      await nativeSession?.close(failure);
    } catch (error) {
      cleanupFailures.push(error);
    }
    await rm(runtimeDirectory, { force: true, recursive: true });
  }
  if (failure !== undefined || cleanupFailures.length > 0) {
    if (plan.outputDirectory === undefined) await rmdir(outputDirectory);
    const errors = [failure, ...cleanupFailures].filter(
      (error) => error !== undefined,
    );
    await writeFile(
      path.join(sessionDirectory, "diagnostics.log"),
      `${errors.map(errorMessage).join("\n")}\n`,
    ).catch(() => {});
    throw new AggregateError(
      errors,
      `Lyric motion capture failed; diagnostics remain at ${sessionDirectory}`,
      { cause: errors[0] },
    );
  }
  try {
    await createLyricMotionReviewArtifacts(
      sessionDirectory,
      executedPlan,
      signal,
    );
    await moveCaptureOutput(
      sessionDirectory,
      outputDirectory,
      plan.outputDirectory === undefined,
    );
  } catch (error) {
    if (plan.outputDirectory === undefined)
      await rmdir(outputDirectory).catch(() => {});
    await writeFile(
      path.join(sessionDirectory, "diagnostics.log"),
      `${errorMessage(error)}\n`,
    ).catch(() => {});
    throw new Error(
      `Lyric motion review generation failed; diagnostics remain at ${sessionDirectory}`,
      { cause: error },
    );
  }
  return outputDirectory;
}

async function preflightNativeCapture(plan, environment, rendererExecutable) {
  const missing = [];
  for (const executable of [
    "Xvfb",
    "dbus-daemon",
    "ffmpeg",
    "ffprobe",
    "xwininfo",
  ]) {
    if (!(await executableOnPath(executable, environment))) {
      missing.push(executable);
    }
  }
  if (missing.length > 0) {
    throw new Error(
      `required executable is unavailable: ${missing.join(", ")}`,
    );
  }
  await access(rendererExecutable, fileConstants.X_OK);
  const fixtures = await loadCaptureFixtures(plan);
  if (plan.outputDirectory !== undefined) {
    await assertPathDoesNotExist(plan.outputDirectory);
  }
  return fixtures;
}

async function loadCaptureFixtures(plan) {
  const paths = new Set([
    plan.initialFixture,
    ...plan.publications.map(({ fixture }) => fixture),
  ]);
  const fixtures = new Map();
  for (const fixturePath of paths) {
    fixtures.set(
      fixturePath,
      await loadPresentationCaptureSnapshot(fixturePath),
    );
  }
  return fixtures;
}

async function reserveOutputDirectory(plan, root = scratchRoot()) {
  if (plan.outputDirectory !== undefined) {
    await assertPathDoesNotExist(plan.outputDirectory);
    return plan.outputDirectory;
  }
  const base = path.join(root, `${plan.example}-${localDate()}`);
  return mkdtemp(`${base}.`);
}

async function moveCaptureOutput(sessionDirectory, outputDirectory, reserved) {
  await mkdir(path.dirname(outputDirectory), { recursive: true });
  if (!reserved) await assertPathDoesNotExist(outputDirectory);
  try {
    await rename(sessionDirectory, outputDirectory);
  } catch (error) {
    if (error?.code !== "EXDEV") {
      throw error;
    }
    await cp(sessionDirectory, outputDirectory, {
      errorOnExist: true,
      force: false,
      recursive: true,
    });
    await rm(sessionDirectory, { recursive: true });
  }
}

// x11grab timestamps input frames using the wall clock. Preserve that timestamp
// in encoder statistics while resetting output timestamps for the review video.
export function firstRecordedInputMilliseconds(output) {
  const match = /^capture_input=0:(\d+):(\d+)\/(\d+)$/m.exec(output);
  if (match === null) return undefined;
  const milliseconds =
    (Number(match[1]) * Number(match[2]) * 1_000) / Number(match[3]);
  return Number.isFinite(milliseconds) ? milliseconds : undefined;
}

function startLosslessRecorder(
  display,
  resolution,
  videoPath,
  environment,
  durationSeconds,
) {
  return startMonitoredProcess(
    "nice",
    [
      "-n",
      "10",
      "ffmpeg",
      "-hide_banner",
      "-loglevel",
      "warning",
      "-stats_period",
      "0.05",
      "-progress",
      "pipe:1",
      "-nostdin",
      "-f",
      "x11grab",
      "-draw_mouse",
      "0",
      "-framerate",
      String(framesPerSecond),
      "-video_size",
      `${resolution.width}x${resolution.height}`,
      "-i",
      `${display}.0+0,0`,
      "-vf",
      "setpts=PTS-STARTPTS",
      "-copyts",
      "-stats_enc_pre",
      "pipe:1",
      "-stats_enc_pre_fmt",
      "capture_input={ni}:{ptsi}:{tbi}",
      "-c:v",
      "utvideo",
      "-pix_fmt",
      "gbrp",
      "-fps_mode",
      "cfr",
      "-frames:v",
      String(Math.round(durationSeconds * framesPerSecond)),
      "-y",
      videoPath,
    ],
    { cwd: repositoryRoot, environment },
  );
}

async function probeCaptureVideo(videoPath, expectedResolution, signal) {
  const output = await runMonitoredProcess(
    "ffprobe",
    [
      "-v",
      "error",
      "-show_entries",
      "format=duration:stream=width,height",
      "-of",
      "json",
      videoPath,
    ],
    {
      cwd: repositoryRoot,
      description: "lyric motion recording validation",
      signal,
      timeoutMilliseconds: 30_000,
    },
  );
  const report = JSON.parse(output);
  const durationSeconds = Number(report.format?.duration);
  const stream = report.streams?.[0];
  if (
    !Number.isFinite(durationSeconds) ||
    durationSeconds <= 0 ||
    stream?.width !== expectedResolution.width ||
    stream?.height !== expectedResolution.height
  ) {
    throw new Error("lyric motion recording is invalid");
  }
  return { durationSeconds };
}

async function waitUntilRecordingTime(
  recordingStartedAtMilliseconds,
  atSeconds,
  recorder,
  renderer,
  signal,
) {
  while (recordingElapsedSeconds(recordingStartedAtMilliseconds) < atSeconds) {
    signal?.throwIfAborted();
    assertProcessRunning(recorder, "lyric motion capture recorder");
    assertProcessRunning(renderer, "lyric motion capture renderer");
    await delay(10);
  }
}

async function waitForRecordingCompletion({
  recorder,
  recorderCompletion,
  renderer,
  timeoutMilliseconds,
  signal,
}) {
  const deadline = performance.now() + timeoutMilliseconds;
  while (performance.now() < deadline) {
    signal?.throwIfAborted();
    const outcome = await Promise.race([
      recorderCompletion.then((value) => ({ kind: "closed", value })),
      delay(100).then(() => ({ kind: "waiting" })),
    ]);
    if (outcome.kind === "closed") {
      const [exitCode, signal] = outcome.value;
      if (exitCode !== 0) {
        throw processFailure(
          "lyric motion capture recorder",
          recorder,
          exitCode,
          signal,
        );
      }
      return;
    }
    assertProcessRunning(renderer, "lyric motion capture renderer");
  }
  throw new Error("timed out waiting for the lyric motion recording");
}

async function waitForPromise(
  promise,
  child,
  description,
  timeoutMilliseconds,
  signal,
) {
  let ready = false;
  promise.then(() => {
    ready = true;
  });
  await waitFor(
    () => {
      if (!ready) throw new Error(`${description} is not ready`);
      return true;
    },
    child,
    description,
    { timeoutMilliseconds, signal },
  );
}

async function executableOnPath(executable, environment) {
  for (const directory of (environment.PATH ?? "").split(path.delimiter)) {
    if (directory.length === 0) {
      continue;
    }
    try {
      await access(path.join(directory, executable), fileConstants.X_OK);
      return true;
    } catch {
      // Continue searching PATH.
    }
  }
  return false;
}

async function assertPathDoesNotExist(candidate) {
  try {
    await lstat(candidate);
  } catch (error) {
    if (error?.code === "ENOENT") {
      return;
    }
    throw error;
  }
  throw new Error(`capture output already exists: ${candidate}`);
}

function localDate(now = new Date()) {
  return [now.getFullYear(), now.getMonth() + 1, now.getDate()]
    .map((part, index) => String(part).padStart(index === 0 ? 4 : 2, "0"))
    .join("-");
}

function errorMessage(error) {
  return error instanceof Error ? error.message : String(error);
}

function delay(milliseconds) {
  return new Promise((resolve) => setTimeout(resolve, milliseconds));
}
