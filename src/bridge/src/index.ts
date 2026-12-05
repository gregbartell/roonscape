import path from "node:path";

import {
  BridgeCapture,
  defaultCaptureBudgetBytes,
  type BridgeCaptureOptions,
} from "./bridge-capture.js";
import { parseLaunchOptions } from "./roonscape-command.js";
import { ArtworkFileStore } from "./artwork-file-store.js";
import {
  FileAuthorizationStore,
  authorizationFilePath,
} from "./authorization-store.js";
import {
  FileConfigurationStore,
  configurationFilePath,
} from "./configuration.js";
import { attemptAllCleanup } from "./cleanup.js";
import { installProcessLifecycle } from "./process-lifecycle.js";
import { startSnapshotPublisher } from "./fixture-publisher.js";
import { initialAvailabilitySnapshot, startRoonBridge } from "./roon-bridge.js";
import { createSupportedRoonServices } from "./roon-services.js";
import type { RoonServerHost } from "./roon-server-host.js";

const socketPath = process.env.ROONSCAPE_SOCKET;

if (socketPath === undefined || socketPath.length === 0) {
  throw new Error("ROONSCAPE_SOCKET must name the private Unix socket");
}

const bridgeOptions = parseBridgeOptions(process.argv.slice(2));
const bridgeCapture =
  bridgeOptions.bridgeCapture === undefined
    ? undefined
    : new BridgeCapture(bridgeOptions.bridgeCapture);

const authorizationStore = new FileAuthorizationStore(
  bridgeOptions.authorizationFile ?? authorizationFilePath(),
);
const configurationStore = new FileConfigurationStore(
  bridgeOptions.configurationFile ?? configurationFilePath(),
);
const artworkFiles = await ArtworkFileStore.open(
  path.join(path.dirname(socketPath), "artwork"),
);
const bridgeOwner: { current?: ReturnType<typeof startRoonBridge> } = {};
const publisher = await startSnapshotPublisher(
  initialAvailabilitySnapshot(authorizationStore),
  socketPath,
  {
    onLyricsVisible: (revision) => bridgeOwner.current?.lyricsVisible(revision),
  },
);
const bridge = startRoonBridge({
  bridgeCapture,
  authorizationStore,
  artworkFiles,
  configurationStore,
  createRoonServices: createSupportedRoonServices,
  roonServerHost: bridgeOptions.roonServerHost,
  publish: (snapshot) => publisher.publish(snapshot),
});
bridgeOwner.current = bridge;

process.stdout.write(`Bridge listening at ${socketPath}\n`);

installProcessLifecycle({
  cleanup: async () => {
    try {
      await attemptAllCleanup("Could not stop Bridge", [
        () => bridge.stop(),
        () => publisher.close(),
      ]);
    } finally {
      await bridgeCapture?.close();
    }
  },
  failureMessage: "Could not stop Bridge",
});

function parseBridgeOptions(arguments_: string[]): {
  authorizationFile?: string;
  configurationFile?: string;
  roonServerHost?: RoonServerHost;
  bridgeCapture?: BridgeCaptureOptions;
} {
  if (arguments_.length === 0) return {};
  if (
    arguments_[0] !== "--config" ||
    !arguments_[1] ||
    arguments_[2] !== "--authorization" ||
    !arguments_[3]
  ) {
    throw new Error("Invalid launcher-provided bridge file options");
  }
  const options = parseLaunchOptions([
    arguments_[0],
    arguments_[1],
    ...arguments_.slice(4),
  ]);
  if (options === null || options.setupRequested)
    throw new Error("Invalid launcher-provided bridge options");
  return {
    authorizationFile: path.resolve(arguments_[3]),
    configurationFile: path.resolve(arguments_[1]),
    roonServerHost: options.roonServerHost,
    bridgeCapture:
      options.captureDirectory === undefined
        ? undefined
        : {
            directory: path.resolve(options.captureDirectory),
            budgetBytes:
              options.captureBudgetBytes ?? defaultCaptureBudgetBytes,
          },
  };
}
