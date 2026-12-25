import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import path from "node:path";

import { Ajv2020, type ValidateFunction } from "ajv/dist/2020.js";
import type { FormatsPlugin } from "ajv-formats";

import { repositoryRoot } from "./repository-root.js";
import {
  MAX_LYRIC_CUE_CODE_POINTS,
  MAX_LYRIC_CUES,
  MAX_LYRIC_TOTAL_CODE_POINTS,
  type SynchronizedLyrics,
} from "./synchronized-lyrics.js";
import { hasUnpairedSurrogate } from "./unicode.js";

export type RoonAvailability =
  "authorizationRequired" | "disconnected" | "outputUnavailable" | "available";

export type Playback = "playing" | "paused" | "loading" | "stopped";

export const MAX_TRACKED_IDENTITY_CODE_POINTS = 256;
export const MAX_NOW_PLAYING_CODE_POINTS = 1_024;

export type SnapshotContentViolationCode =
  | "trackedOutputNameTooLong"
  | "trackedOutputNameInvalidUnicode"
  | "trackedZoneNameTooLong"
  | "trackedZoneNameInvalidUnicode"
  | "titleTooLong"
  | "titleInvalidUnicode"
  | "artistTooLong"
  | "artistInvalidUnicode"
  | "albumTooLong"
  | "albumInvalidUnicode"
  | "lyricCueTooLong"
  | "lyricCueInvalidUnicode"
  | "lyricCueOrderInvalid"
  | "lyricTotalTooLong";

export interface SnapshotContentViolation {
  code: SnapshotContentViolationCode;
  message: string;
}

export type LyricState = SynchronizedLyrics | "absent" | "pending";

export interface PlaybackSnapshot {
  schemaVersion: 5;
  revision: number;
  availability: RoonAvailability;
  playback: Playback | null;
  trackedOutput: { name: string } | null;
  trackedZone: { id: string; name: string } | null;
  nowPlaying: {
    title: string | null;
    artist: string | null;
    album: string | null;
  } | null;
  timing: {
    position: {
      seconds: number;
      sampledAt: string;
    } | null;
    durationSeconds: number | null;
  } | null;
  artwork: { revision: number; path: string } | null;
  lyrics: LyricState | null;
}

export function timedLyrics(
  lyrics: PlaybackSnapshot["lyrics"] | undefined,
): SynchronizedLyrics | undefined {
  return typeof lyrics === "object" ? (lyrics ?? undefined) : undefined;
}

const loadCommonJsModule = createRequire(import.meta.url);
const addFormats = loadCommonJsModule("ajv-formats") as FormatsPlugin;
let snapshotValidator: Promise<ValidateFunction<PlaybackSnapshot>> | undefined;

function repositoryPath(relativePath: string): string {
  return path.resolve(repositoryRoot, relativePath);
}

// Cache the pending load, not its result, so concurrent callers share one
// compilation. A failed load is forgotten so a later call can retry it.
function validator(): Promise<ValidateFunction<PlaybackSnapshot>> {
  snapshotValidator ??= compileSnapshotSchema().catch((error: unknown) => {
    snapshotValidator = undefined;
    throw error;
  });
  return snapshotValidator;
}

async function compileSnapshotSchema(): Promise<
  ValidateFunction<PlaybackSnapshot>
> {
  const schemaContents = await readFile(
    repositoryPath("src/shared/schema/playback-snapshot.schema.json"),
    "utf8",
  );
  const ajv = new Ajv2020({ allErrors: true });
  addFormats(ajv);
  return ajv.compile<PlaybackSnapshot>(JSON.parse(schemaContents) as object);
}

export async function loadSnapshot(
  relativePath: string,
): Promise<PlaybackSnapshot> {
  const contents = await readFile(repositoryPath(relativePath), "utf8");
  const candidate: unknown = JSON.parse(contents);
  return validateSnapshot(candidate);
}

export async function validateSnapshot(
  candidate: unknown,
): Promise<PlaybackSnapshot> {
  const validate = await validator();

  if (!validate(candidate)) {
    throw new Error(`Invalid playback snapshot: ${ajvErrors(validate.errors)}`);
  }

  const contentViolation = findSnapshotContentViolation(candidate);
  if (contentViolation !== undefined) {
    throw new Error(`Invalid playback snapshot: ${contentViolation.message}`);
  }

  return candidate;
}

export function findSnapshotContentViolation(
  snapshot: PlaybackSnapshot,
): SnapshotContentViolation | undefined {
  const fields: Array<{
    label: string;
    value: string | null | undefined;
    limit: number;
    tooLong: SnapshotContentViolationCode;
    invalidUnicode: SnapshotContentViolationCode;
  }> = [
    {
      label: "Tracked Output name",
      value: snapshot.trackedOutput?.name,
      limit: MAX_TRACKED_IDENTITY_CODE_POINTS,
      tooLong: "trackedOutputNameTooLong",
      invalidUnicode: "trackedOutputNameInvalidUnicode",
    },
    {
      label: "Tracked Zone name",
      value: snapshot.trackedZone?.name,
      limit: MAX_TRACKED_IDENTITY_CODE_POINTS,
      tooLong: "trackedZoneNameTooLong",
      invalidUnicode: "trackedZoneNameInvalidUnicode",
    },
    {
      label: "Title",
      value: snapshot.nowPlaying?.title,
      limit: MAX_NOW_PLAYING_CODE_POINTS,
      tooLong: "titleTooLong",
      invalidUnicode: "titleInvalidUnicode",
    },
    {
      label: "Artist",
      value: snapshot.nowPlaying?.artist,
      limit: MAX_NOW_PLAYING_CODE_POINTS,
      tooLong: "artistTooLong",
      invalidUnicode: "artistInvalidUnicode",
    },
    {
      label: "Album",
      value: snapshot.nowPlaying?.album,
      limit: MAX_NOW_PLAYING_CODE_POINTS,
      tooLong: "albumTooLong",
      invalidUnicode: "albumInvalidUnicode",
    },
  ];

  for (const field of fields) {
    if (field.value === null || field.value === undefined) {
      continue;
    }
    if (hasUnpairedSurrogate(field.value)) {
      return {
        code: field.invalidUnicode,
        message: `${field.label} contains invalid Unicode`,
      };
    }
    if ([...field.value].length > field.limit) {
      return {
        code: field.tooLong,
        message: `${field.label} exceeds ${field.limit.toLocaleString("en-US")} Unicode code points`,
      };
    }
  }

  const lyrics = timedLyrics(snapshot.lyrics);
  if ((lyrics?.cues.length ?? 0) > MAX_LYRIC_CUES) {
    return {
      code: "lyricTotalTooLong",
      message: `Synchronized lyrics exceed ${MAX_LYRIC_CUES.toLocaleString("en-US")} cues`,
    };
  }
  let lyricCodePoints = 0;
  let previousCueTime = -1;
  for (const cue of lyrics?.cues ?? []) {
    if (cue.atSeconds <= previousCueTime) {
      return {
        code: "lyricCueOrderInvalid",
        message:
          "Synchronized lyric cue timestamps must be strictly increasing",
      };
    }
    previousCueTime = cue.atSeconds;
    if (hasUnpairedSurrogate(cue.text)) {
      return {
        code: "lyricCueInvalidUnicode",
        message: "Synchronized lyric cue contains invalid Unicode",
      };
    }
    const cueCodePoints = [...cue.text].length;
    if (cueCodePoints > MAX_LYRIC_CUE_CODE_POINTS) {
      return {
        code: "lyricCueTooLong",
        message: `Synchronized lyric cue exceeds ${MAX_LYRIC_CUE_CODE_POINTS.toLocaleString("en-US")} Unicode code points`,
      };
    }
    lyricCodePoints += cueCodePoints;
  }
  if (lyricCodePoints > MAX_LYRIC_TOTAL_CODE_POINTS) {
    return {
      code: "lyricTotalTooLong",
      message: `Synchronized lyric total text exceeds ${MAX_LYRIC_TOTAL_CODE_POINTS.toLocaleString("en-US")} Unicode code points`,
    };
  }

  return undefined;
}

function ajvErrors(errors: ValidateFunction["errors"]): string {
  return (
    errors
      ?.map((error) => `${error.instancePath || "/"} ${error.message}`)
      .join("; ") ?? "unknown validation error"
  );
}
