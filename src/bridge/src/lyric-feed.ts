import type { LyricState } from "./snapshot.js";
import type { BridgeCapture, DiagnosticSource } from "./bridge-capture.js";
import { createHash } from "node:crypto";

import {
  parseSynchronizedLyrics,
  type SynchronizedLyrics,
} from "./synchronized-lyrics.js";

const MAX_CORRELATED_KEYS = 64;
const MAX_PENDING_ZONES = 64;

export interface LyricFeedEndpoint {
  host: string;
  port: number;
}

export interface PrivateLyricEvent {
  zone_id?: unknown;
  key?: unknown;
  lrc?: unknown;
}

interface ValidPrivateLyricEvent {
  zone_id: string;
  key: string | null;
  lrc: string | null;
}

interface PendingPrivateLyricEvent {
  correlated: boolean;
  event: ValidPrivateLyricEvent;
  nowPlayingIdentity: string | null;
  source?: DiagnosticSource;
}

export interface LyricFeedConnection {
  reportViewed(key: string): void;
  stop(): void;
}

interface ConnectLyricFeedOptions {
  endpoint: LyricFeedEndpoint;
  expectedCoreId: string;
  onEvent(
    event: PrivateLyricEvent,
    observedNowPlayingIdentity?: string | null,
  ): void;
  onZoneStopped(zoneId: string): void;
  onConnected(): void;
  onDisconnect(): void;
}

export type LyricFeedConnectionFactory = (
  options: ConnectLyricFeedOptions,
) => LyricFeedConnection;

export interface TrackedNowPlaying {
  zoneId: string;
  nowPlayingIdentity: string;
}

export interface LyricNowPlayingZone {
  zone_id: string;
  state: string;
  now_playing?: {
    image_key?: string;
    length?: number;
    three_line?: {
      line1?: string;
      line2?: string;
      line3?: string;
    };
  };
}

export interface LyricFeed {
  diagnosticState(): unknown;
  track(
    nowPlaying: TrackedNowPlaying | null,
    knownNowPlaying?: readonly TrackedNowPlaying[],
  ): void;
  markVisible(): void;
  stop(): void;
}

interface StartLyricFeedOptions {
  endpoint: LyricFeedEndpoint;
  expectedCoreId: string;
  connect: LyricFeedConnectionFactory;
  bridgeCapture?: BridgeCapture;
  onLyrics(state: LyricState, source?: DiagnosticSource): void;
  scheduleReconnect?: (reconnect: () => void) => () => void;
}

export function startLyricFeed({
  endpoint,
  expectedCoreId,
  connect,
  onLyrics,
  bridgeCapture,
  scheduleReconnect = scheduleReconnectWithTimeout,
}: StartLyricFeedOptions): LyricFeed {
  let tracked: TrackedNowPlaying | null = null;
  let connection: LyricFeedConnection | undefined;
  let cancelReconnect: (() => void) | undefined;
  let stopped = false;
  let timelineVisible = false;
  let acceptedKey: string | null = null;
  let connected = false;
  let published: LyricState = "absent";
  let publishedSource: DiagnosticSource | undefined;
  let observation: { status: string; source?: DiagnosticSource } | undefined;
  const keyTrackIdentities = new Map<string, string>();
  const knownTrackIdentitiesByZone = new Map<string, string>();
  const pendingEventsByZone = new Map<string, PendingPrivateLyricEvent>();

  const retainEvent = (
    event: ValidPrivateLyricEvent,
    nowPlayingIdentity: string | null,
    correlated: boolean,
  ): void => {
    pendingEventsByZone.delete(event.zone_id);
    pendingEventsByZone.set(event.zone_id, {
      event,
      nowPlayingIdentity,
      correlated,
      source: bridgeCapture?.input,
    });
    if (pendingEventsByZone.size > MAX_PENDING_ZONES) {
      const oldestZone = pendingEventsByZone.keys().next().value;
      if (oldestZone !== undefined) {
        pendingEventsByZone.delete(oldestZone);
      }
    }
  };

  const publish = (state: LyricState, source = bridgeCapture?.input): void => {
    if (state !== published || source !== publishedSource) {
      publishedSource = source;
      published = state;
      onLyrics(state, source);
    }
  };

  const clear = (): void => {
    observation = undefined;
    acceptedKey = null;
    timelineVisible = false;
    const state = connected && tracked !== null ? "pending" : "absent";
    publish(state);
  };

  const acceptEvent = (
    event: ValidPrivateLyricEvent,
    observedIdentity: string | null,
    source = bridgeCapture?.input,
  ): void => {
    if (tracked === null || event.zone_id !== tracked.zoneId) {
      return;
    }
    const identity = tracked.nowPlayingIdentity;
    const timeline = parseSynchronizedLyrics(event.lrc);
    const { key } = event;
    const keyFingerprint = key === null ? null : fingerprintKey(key);
    // Different recordings can share a lyric key. Use its history only
    // when the private subscription supplied no track identity.
    if (keyFingerprint !== null && observedIdentity !== identity) {
      const knownTrackIdentity = keyTrackIdentities.get(keyFingerprint);
      if (knownTrackIdentity !== undefined && knownTrackIdentity !== identity) {
        return;
      }
    }
    if (keyFingerprint !== null && timeline !== null) {
      keyTrackIdentities.delete(keyFingerprint);
      keyTrackIdentities.set(keyFingerprint, identity);
      if (keyTrackIdentities.size > MAX_CORRELATED_KEYS) {
        const oldestKey = keyTrackIdentities.keys().next().value;
        if (oldestKey !== undefined) {
          keyTrackIdentities.delete(oldestKey);
        }
      }
    }
    if (
      timeline !== null &&
      key === acceptedKey &&
      typeof published === "object" &&
      sameTimeline(timeline, published)
    ) {
      return;
    }
    observation = {
      status:
        timeline !== null
          ? "observed"
          : event.lrc === null
            ? "observed empty"
            : "no usable timeline",
      source,
    };
    acceptedKey = timeline === null ? null : key;
    timelineVisible = false;
    publish(timeline ?? "absent", source);
  };

  const scheduleOpen = (): void => {
    cancelReconnect?.();
    cancelReconnect = scheduleReconnect(() => {
      cancelReconnect = undefined;
      open();
    });
  };

  const loseConnection = (): void => {
    if (stopped) {
      return;
    }
    connection = undefined;
    connected = false;
    clear();
    keyTrackIdentities.clear();
    pendingEventsByZone.clear();
    scheduleOpen();
  };

  const open = (): void => {
    if (stopped) {
      return;
    }
    connection = undefined;
    let lost = false;
    const disconnect = (): void => {
      if (!lost) {
        lost = true;
        loseConnection();
      }
    };
    try {
      const opened = connect({
        endpoint,
        expectedCoreId,
        onConnected: () => {
          if (stopped || lost) return;
          connected = true;
          if (tracked !== null && observation === undefined) publish("pending");
        },
        onZoneStopped: (zoneId) => {
          if (!stopped && !lost && connected) {
            pendingEventsByZone.delete(zoneId);
          }
        },
        onEvent: (event, observedNowPlayingIdentity) => {
          if (
            stopped ||
            lost ||
            !connected ||
            typeof event.zone_id !== "string" ||
            (event.key !== null &&
              typeof event.key !== "string" &&
              !(event.key === undefined && event.lrc === null)) ||
            (event.lrc !== null && typeof event.lrc !== "string")
          ) {
            return;
          }
          const validEvent: ValidPrivateLyricEvent = {
            zone_id: event.zone_id,
            key: event.key ?? null,
            lrc: event.lrc,
          };
          if (observedNowPlayingIdentity !== undefined) {
            if (observedNowPlayingIdentity === null) {
              pendingEventsByZone.delete(validEvent.zone_id);
              return;
            }
            retainEvent(validEvent, observedNowPlayingIdentity, true);
            if (
              tracked !== null &&
              validEvent.zone_id === tracked.zoneId &&
              observedNowPlayingIdentity === tracked.nowPlayingIdentity
            ) {
              acceptEvent(validEvent, observedNowPlayingIdentity);
            }
            return;
          }
          if (tracked === null || validEvent.zone_id !== tracked.zoneId) {
            retainEvent(
              validEvent,
              knownTrackIdentitiesByZone.get(validEvent.zone_id) ?? null,
              false,
            );
            return;
          }
          const keyFingerprint =
            validEvent.key === null ? null : fingerprintKey(validEvent.key);
          if (
            keyFingerprint === null ||
            !keyTrackIdentities.has(keyFingerprint)
          ) {
            retainEvent(validEvent, null, false);
            return;
          }
          pendingEventsByZone.delete(validEvent.zone_id);
          acceptEvent(validEvent, null);
        },
        onDisconnect: disconnect,
      });
      if (lost) opened.stop();
      else connection = opened;
    } catch {
      disconnect();
    }
  };
  open();

  return {
    diagnosticState: () => ({
      connection: connected ? "connected" : "unavailable",
      tracked,
      timeline: typeof published === "object" ? published : null,
      observation: observation ?? { unavailable: "no accepted lyric input" },
      pending: [...pendingEventsByZone.values()],
    }),
    track: (next, knownNowPlaying = next === null ? [] : [next]) => {
      const activeZones = new Map(
        knownNowPlaying.map((zone) => [zone.zoneId, zone.nowPlayingIdentity]),
      );
      for (const [zoneId, previousIdentity] of knownTrackIdentitiesByZone) {
        if (activeZones.get(zoneId) !== previousIdentity) {
          const pending = pendingEventsByZone.get(zoneId);
          if (
            pending !== undefined &&
            pending.nowPlayingIdentity === previousIdentity
          ) {
            pendingEventsByZone.delete(zoneId);
          }
        }
      }
      knownTrackIdentitiesByZone.clear();
      for (const [zoneId, identity] of activeZones) {
        knownTrackIdentitiesByZone.set(zoneId, identity);
      }
      const selectionChanged =
        tracked?.zoneId !== next?.zoneId ||
        tracked?.nowPlayingIdentity !== next?.nowPlayingIdentity;
      if (selectionChanged) {
        tracked = next;
        clear();
      }
      if (next !== null) {
        const pending = pendingEventsByZone.get(next.zoneId);
        if (pending === undefined) {
          return;
        }
        if (pending.nowPlayingIdentity === null) {
          pendingEventsByZone.delete(next.zoneId);
          acceptEvent(pending.event, null, pending.source);
        } else if (pending.nowPlayingIdentity === next.nowPlayingIdentity) {
          if (!pending.correlated) {
            pendingEventsByZone.delete(next.zoneId);
          }
          if (selectionChanged || observation === undefined) {
            acceptEvent(
              pending.event,
              pending.correlated ? pending.nowPlayingIdentity : null,
              pending.source,
            );
          }
        }
      }
    },
    markVisible: () => {
      if (timelineVisible || acceptedKey === null) {
        return;
      }
      timelineVisible = true;
      try {
        connection?.reportViewed(acceptedKey);
      } catch {
        // View reporting is best-effort telemetry, never a presentation dependency.
      }
    },
    stop: () => {
      if (stopped) {
        return;
      }
      stopped = true;
      cancelReconnect?.();
      cancelReconnect = undefined;
      connection?.stop();
      connection = undefined;
      connected = false;
      observation = undefined;
      acceptedKey = null;
      timelineVisible = false;
      published = "absent";
      publishedSource = undefined;
      keyTrackIdentities.clear();
      knownTrackIdentitiesByZone.clear();
      pendingEventsByZone.clear();
    },
  };
}

export function trackedNowPlaying(
  zone: LyricNowPlayingZone,
): TrackedNowPlaying | null {
  if (zone.state === "stopped" || zone.now_playing === undefined) {
    return null;
  }
  return {
    zoneId: zone.zone_id,
    nowPlayingIdentity: JSON.stringify([
      zone.now_playing.image_key ?? null,
      zone.now_playing.length ?? null,
      zone.now_playing.three_line ?? null,
    ]),
  };
}

function scheduleReconnectWithTimeout(reconnect: () => void): () => void {
  const timeout = setTimeout(reconnect, 10_000);
  return () => clearTimeout(timeout);
}

function fingerprintKey(key: string): string {
  return createHash("sha256").update(key, "utf8").digest("hex");
}

function sameTimeline(
  left: SynchronizedLyrics,
  right: SynchronizedLyrics,
): boolean {
  return (
    left.cues.length === right.cues.length &&
    left.cues.every(
      (cue, index) =>
        cue.atSeconds === right.cues[index]?.atSeconds &&
        cue.text === right.cues[index]?.text,
    )
  );
}
