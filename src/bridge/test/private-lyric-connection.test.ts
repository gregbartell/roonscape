import assert from "node:assert/strict";
import { once } from "node:events";
import test, { type TestContext } from "node:test";

import {
  createPrivateLyricFeedConnection,
  lyricFeedIdentity,
  type PrivateRoonApi,
  type PrivateRoonApiOptions,
  type PrivateZoneSubscriptionEvent,
} from "../src/private-lyric-connection.js";
import { type PeerSocket, WebSocketServer, roonMessage } from "./support.js";

test("uses the authorized Roon Server, first-party identity, and inert display service", () => {
  let options: PrivateRoonApiOptions | undefined;
  let initialized:
    { required_services: unknown[]; provided_services: unknown[] } | undefined;
  let endpoint: unknown;
  const methodNames: string[] = [];
  const extension: PrivateRoonApi = {
    init_services: (services) => {
      initialized = services;
    },
    register_service: (_name, specification) => {
      methodNames.push(...Object.keys(specification.methods));
      return { name: "com.roonlabs.zonedisplay:1" };
    },
    ws_connect: (nextEndpoint) => {
      endpoint = { host: nextEndpoint.host, port: nextEndpoint.port };
      return { transport: { close: () => undefined } };
    },
  };

  createPrivateLyricFeedConnection(
    {
      endpoint: { host: "roon.local", port: 9330 },
      expectedCoreId: "core-1",
      onEvent: () => undefined,
      onZoneStopped: () => undefined,
      onConnected: () => undefined,
      onDisconnect: () => undefined,
    },
    (nextOptions) => {
      options = nextOptions;
      return {
        extension,
        requiredServices: [
          { services: [{ name: "com.roonlabs.image:1" }] },
          { services: [{ name: "com.roonlabs.transport:2" }] },
        ],
      };
    },
  );

  assert.deepEqual(
    {
      identity: {
        extension_id: options?.extension_id,
        display_name: options?.display_name,
        display_version: options?.display_version,
        publisher: options?.publisher,
      },
      endpoint,
      required: initialized?.required_services,
      provided: initialized?.provided_services,
      methods: methodNames.sort(),
    },
    {
      identity: lyricFeedIdentity,
      endpoint: { host: "roon.local", port: 9330 },
      required: [
        { services: [{ name: "com.roonlabs.image:1" }] },
        { services: [{ name: "com.roonlabs.transport:2" }] },
      ],
      provided: [{ services: [{ name: "com.roonlabs.zonedisplay:1" }] }],
      methods: [
        "activate",
        "deactivate",
        "get_displays",
        "subscribe_displays",
        "unsubscribe_displays",
        "update_settings",
      ],
    },
  );
});

test("keeps registration state in memory and never reports or activates implicitly", () => {
  let options: PrivateRoonApiOptions | undefined;
  let closeCount = 0;
  let disconnectCount = 0;
  const requests: Array<{ name: string; body: unknown }> = [];
  const extension: PrivateRoonApi = {
    init_services: () => undefined,
    register_service: () => ({ name: "com.roonlabs.zonedisplay:1" }),
    ws_connect: () => ({
      transport: {
        close: () => {
          closeCount += 1;
        },
      },
    }),
  };
  const connection = createPrivateLyricFeedConnection(
    {
      endpoint: { host: "roon.local", port: 9330 },
      expectedCoreId: "core-1",
      onEvent: () => undefined,
      onZoneStopped: () => undefined,
      onConnected: () => undefined,
      onDisconnect: () => {
        disconnectCount += 1;
      },
    },
    (nextOptions) => {
      options = nextOptions;
      return {
        extension,
        requiredServices: [],
      };
    },
  );

  options?.set_persisted_state({ tokens: { "core-1": "memory-only" } });
  assert.deepEqual(options?.get_persisted_state(), {
    tokens: { "core-1": "memory-only" },
  });
  const core = {
    core_id: "core-1",
    services: {
      RoonApiTransport: {
        subscribe_zones: () => undefined,
      },
    },
    moo: {
      send_request: (name: string, body: unknown) =>
        requests.push({ name, body }),
    },
  };
  options?.core_paired(core);
  connection.reportViewed("lyric-key");
  options?.core_unpaired(core);
  assert.deepEqual(options?.get_persisted_state(), {});
  connection.stop();

  assert.deepEqual(requests, [
    {
      name: "com.roonlabs.transport:2/report_lrc_viewed",
      body: { key: "lyric-key" },
    },
  ]);
  assert.equal(closeCount, 1);
  assert.equal(disconnectCount, 1);
});

test("correlates lyrics with Now Playing from the same private zone subscription", () => {
  let options: PrivateRoonApiOptions | undefined;
  let zoneListener:
    | ((response: string, event: PrivateZoneSubscriptionEvent) => void)
    | undefined;
  let disconnected = false;
  const stoppedZones: string[] = [];
  const observed: Array<{
    event: unknown;
    nowPlayingIdentity?: string | null;
  }> = [];
  const extension: PrivateRoonApi = {
    init_services: () => undefined,
    register_service: () => ({ name: "com.roonlabs.zonedisplay:1" }),
    ws_connect: () => ({ transport: { close: () => undefined } }),
  };
  createPrivateLyricFeedConnection(
    {
      endpoint: { host: "roon.local", port: 9330 },
      expectedCoreId: "core-1",
      onEvent: (event, nowPlayingIdentity) =>
        observed.push({ event, nowPlayingIdentity }),
      onZoneStopped: (id) => stoppedZones.push(id),
      onConnected: () => undefined,
      onDisconnect: () => {
        disconnected = true;
      },
    },
    (nextOptions) => {
      options = nextOptions;
      return { extension, requiredServices: [] };
    },
  );
  options?.core_paired({
    core_id: "core-1",
    services: {
      RoonApiTransport: {
        subscribe_zones: (listener) => {
          zoneListener = listener;
        },
      },
    },
  });
  const zone = {
    zone_id: "zone-a",
    state: "playing",
    now_playing: {
      image_key: "track-b-artwork",
      length: 140,
      three_line: { line1: "Track B", line2: "Artist" },
    },
  };
  zoneListener?.("Subscribed", { zones: [zone] });
  const lyricEvent = {
    zone_id: "zone-a",
    key: "track-b-key",
    lrc: "[00:01.00]Track B cue",
  };
  zoneListener?.("LyricsChanged", lyricEvent);

  zoneListener?.("Changed", { zones_changed: [{ ...zone, state: "stopped" }] });
  assert.deepEqual(stoppedZones, ["zone-a"]);
  zoneListener?.("Unsubscribed", {});
  assert.equal(disconnected, true);
  assert.deepEqual(observed, [
    {
      event: lyricEvent,
      nowPlayingIdentity: JSON.stringify([
        "track-b-artwork",
        140,
        { line1: "Track B", line2: "Artist" },
      ]),
    },
  ]);
});

// The stubbed SDK cannot reenter its own cleanup, so these cases use the real one.
async function connectToSyntheticRoonServer(
  context: TestContext,
  whenConnected: (socket: PeerSocket, subscriptionId: string) => void,
): Promise<string[]> {
  const server = new WebSocketServer({ host: "127.0.0.1", port: 0 });
  context.after(() => server.close());
  await once(server, "listening");
  let subscription: { socket: PeerSocket; id: string } | undefined;
  server.on("connection", (socket: PeerSocket) => {
    socket.on("message", (data: Buffer) => {
      const text = data.toString();
      const id = /Request-Id: (\d+)/.exec(text)![1]!;
      const reply = (verb: string, name: string, body: unknown): void =>
        socket.send(roonMessage(verb, name, id, body));
      const request = text.split("\n")[0]!;
      if (request.endsWith("registry:1/info")) {
        reply("COMPLETE", "Success", { core_id: "core-1" });
      } else if (request.endsWith("registry:1/register")) {
        reply("CONTINUE", "Registered", {
          core_id: "core-1",
          token: "synthetic-token",
          provided_services: ["com.roonlabs.transport:2"],
        });
      } else if (request.endsWith("transport:2/subscribe_zones")) {
        subscription = { socket, id };
        reply("CONTINUE", "Subscribed", { zones: [] });
      }
    });
  });
  const events: string[] = [];
  await new Promise<void>((resolve) => {
    createPrivateLyricFeedConnection({
      endpoint: { host: "127.0.0.1", port: server.address().port },
      expectedCoreId: "core-1",
      onEvent: () => undefined,
      onZoneStopped: () => undefined,
      onConnected: () => {
        events.push("connected");
        whenConnected(subscription!.socket, subscription!.id);
      },
      onDisconnect: () => {
        events.push("disconnected");
        resolve();
      },
    });
  });
  // Any further SDK close callbacks run before the next event-loop turn.
  await new Promise((resolve) => setImmediate(resolve));
  return events;
}

test("reports one disconnect when the Roon Server drops the connection", async (context) => {
  const events = await connectToSyntheticRoonServer(context, (socket) =>
    socket.terminate(),
  );

  assert.deepEqual(events, ["connected", "disconnected"]);
});

test("reports one disconnect when the Roon Server ends the zone subscription", async (context) => {
  const events = await connectToSyntheticRoonServer(context, (socket, id) =>
    socket.send(roonMessage("COMPLETE", "Unsubscribed", id, {})),
  );

  assert.deepEqual(events, ["connected", "disconnected"]);
});
