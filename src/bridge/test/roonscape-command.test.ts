import assert from "node:assert/strict";
import { once } from "node:events";
import {
  access,
  chmod,
  mkdir,
  readFile,
  readdir,
  stat,
  writeFile,
} from "node:fs/promises";
import { statSync } from "node:fs";
import { createConnection } from "node:net";
import path from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";

import { launchChildProcess } from "../src/child-process.js";
import {
  type ChildResult,
  type RoonScapeCommandDependencies,
  type RunningChild,
  runRoonScapeCommand,
} from "../src/roonscape-command.js";
import { FileDisplayConfigurationStore } from "../src/display-configuration.js";
import type { SetupKey } from "../src/first-time-setup.js";
import { openRuntimeSession } from "../src/runtime-session.js";
import type { PresentationSnapshot } from "../src/snapshot.js";
import { withTaskDirectory } from "./support.js";

const bridgeEntry = fileURLToPath(new URL("../src/index.js", import.meta.url));
const maximumAbsoluteHostname = `${"a".repeat(63)}.${"b".repeat(63)}.${"c".repeat(63)}.${"d".repeat(61)}.`;

test("help describes the owner-facing command", async () => {
  const output: string[] = [];
  const dependencies = commandDependencies({
    writeOutput: (line) => output.push(line),
  });

  const result = await runRoonScapeCommand(["--help"], dependencies);

  assert.equal(result, 0);
  assert.match(
    output.join("\n"),
    /Usage: roonscape \[--setup\] \[--config PATH\]/,
  );
  assert.match(
    output.join("\n"),
    /Show what Roon's playing\.\n {2}Display only, no controls\./,
  );
  assert.match(output.join("\n"), /--setup/);
  assert.match(
    output.join("\n"),
    /--roon-server HOST\n {17}Discover this Roon Server Host directly/,
  );
  assert.match(output.join("\n"), /--help/);
  assert.match(output.join("\n"), /--version/);
});

test("version identifies the RoonScape build", async () => {
  const output: string[] = [];
  const dependencies = commandDependencies({
    writeOutput: (line) => output.push(line),
  });

  const result = await runRoonScapeCommand(["--version"], dependencies);

  assert.equal(result, 0);
  assert.deepEqual(output, ["RoonScape 0.1.0-test"]);
});

test("unsupported arguments fail with actionable usage", async () => {
  const errors: string[] = [];
  const dependencies = commandDependencies({
    writeError: (line) => errors.push(line),
  });

  const result = await runRoonScapeCommand(["--unknown"], dependencies);

  assert.equal(result, 2);
  assert.match(errors.join("\n"), /Unknown option: --unknown/);
  assert.match(errors.join("\n"), /Usage: roonscape/);
});

test("configured start launches bridge then renderer as one session", async () => {
  const events: string[] = [];
  const bridge = pendingChild((signal) => events.push(`bridge:${signal}`));
  const renderer = completedChild({ exitCode: 0, signal: null });
  const dependencies = commandDependencies({
    loadConfiguration: (configurationFile) => {
      events.push(`configuration:${configurationFile}`);
      return {
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      };
    },
    openRuntime: async () => ({
      socketPath: "/runtime/roonscape/roonscape.sock",
      cleanup: async () => {
        events.push("runtime:cleanup");
      },
    }),
    launchBridge: (options) => {
      events.push(`bridge:start:${JSON.stringify(options)}`);
      return bridge;
    },
    launchRenderer: (options) => {
      events.push(`renderer:start:${JSON.stringify(options)}`);
      return renderer;
    },
  });

  const result = await runRoonScapeCommand([], dependencies);

  assert.equal(result, 0);
  assert.deepEqual(events, [
    "configuration:/config/roonscape/display.json",
    'bridge:start:{"authorizationFile":"/state/roonscape/authorization.json","configurationFile":"/config/roonscape/display.json","socketPath":"/runtime/roonscape/roonscape.sock"}',
    'renderer:start:{"configurationFile":"/config/roonscape/display.json","socketPath":"/runtime/roonscape/roonscape.sock"}',
    "bridge:SIGTERM",
    "runtime:cleanup",
  ]);
});

for (const [description, roonServerHost] of [
  ["a hostname", "roon-server.example"],
  ["an IPv4 address", "192.0.2.72"],
  ["a maximum-length absolute hostname", maximumAbsoluteHostname],
] as const) {
  test(`--roon-server propagates ${description} to Live Mode`, async () => {
    let bridgeOptions:
      Parameters<RoonScapeCommandDependencies["launchBridge"]>[0] | undefined;
    const bridge = pendingChild(() => undefined);
    const result = await runRoonScapeCommand(
      ["--roon-server", roonServerHost],
      commandDependencies({
        loadConfiguration: () => ({
          trackedOutputId: "output-studio",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        openRuntime: async () => ({
          socketPath: "/runtime/roonscape/roonscape.sock",
          cleanup: async () => undefined,
        }),
        launchBridge: (options) => {
          bridgeOptions = options;
          return bridge;
        },
        launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      }),
    );

    assert.equal(result, 0);
    assert.equal(bridgeOptions?.roonServerHost, roonServerHost);
  });
}

for (const invalidArguments of [
  ["--roon-server"],
  ["--roon-server", ""],
  ["--roon-server", "roon-server.example:9330"],
  ["--roon-server", "https://roon-server.example"],
  ["--roon-server", "999.100.110.72"],
  ["--roon-server", "roon-server..example"],
  ["--roon-server", "roon-server.example", "--roon-server", "other.local"],
]) {
  test(`rejects malformed Roon Server arguments: ${JSON.stringify(invalidArguments)}`, async () => {
    const errors: string[] = [];
    const result = await runRoonScapeCommand(
      invalidArguments,
      commandDependencies({ writeError: (line) => errors.push(line) }),
    );

    assert.equal(result, 2);
    assert.match(errors.join("\n"), /Usage: roonscape/);
  });
}

test("Roon Server Host remains absent from Display Configuration", async () => {
  let bridgeOptions:
    Parameters<RoonScapeCommandDependencies["launchBridge"]>[0] | undefined;
  let savedConfiguration:
    | Parameters<RoonScapeCommandDependencies["saveConfiguration"]>[1]
    | undefined;
  const bridge = pendingChild(() => undefined);
  const result = await runRoonScapeCommand(
    ["--roon-server", "roon-server.example"],
    commandDependencies({
      terminalIsInteractive: () => true,
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-studio",
          trackedOutputName: "Studio DAC",
          trackedZoneName: "Studio",
        },
      ],
      readSetupKey: async () => "enter",
      saveConfiguration: (_file, configuration) => {
        savedConfiguration = configuration;
      },
      openRuntime: async () => ({
        socketPath: "/runtime/roonscape/roonscape.sock",
        cleanup: async () => undefined,
      }),
      launchBridge: (options) => {
        bridgeOptions = options;
        return bridge;
      },
      launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
    }),
  );

  assert.equal(result, 0);
  assert.equal(bridgeOptions?.roonServerHost, "roon-server.example");
  assert.deepEqual(savedConfiguration, {
    trackedOutputId: "output-studio",
    trackedOutputName: "Studio DAC",
    lyricsEnabled: true,
    oledProtection: {
      inactivityGracePeriodSeconds: 300,
      inactivityDimmedOpacity: 0.35,
      pixelShiftCadenceSeconds: 60,
      layoutFlipDwellSeconds: 900,
      darkPaletteOnly: false,
    },
  });
});

test("--config takes precedence over the standard XDG path", async () => {
  const loadedFiles: string[] = [];
  const bridge = pendingChild(() => undefined);
  const dependencies = commandDependencies({
    standardConfigurationFile: () => {
      throw new Error("the standard path should not be selected");
    },
    loadConfiguration: (configurationFile) => {
      loadedFiles.push(configurationFile);
      return {
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      };
    },
    openRuntime: async () => ({
      socketPath: "/runtime/roonscape/roonscape.sock",
      cleanup: async () => undefined,
    }),
    launchBridge: () => bridge,
    launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
  });

  const result = await runRoonScapeCommand(
    ["--config", "settings/display.json"],
    dependencies,
  );

  assert.equal(result, 0);
  assert.deepEqual(loadedFiles, ["/working/settings/display.json"]);
});

test(
  "valid --config without Roon Authorization presents pairing required",
  { timeout: 30_000 },
  async (context) => {
    await withTaskDirectory(async (taskDirectory) => {
      const configurationFile = path.join(taskDirectory, "display.json");
      const authorizationFile = path.join(taskDirectory, "authorization.json");
      const socketPath = path.join(taskDirectory, "roonscape.sock");
      await writeFile(
        configurationFile,
        '{"trackedOutputId":"output-speaker-system","lyricsEnabled":true,"trackedOutputName":"Speaker System"}\n',
      );
      let finishRenderer: ((result: ChildResult) => void) | undefined;
      const renderer: RunningChild = {
        result: new Promise((resolve) => {
          finishRenderer = resolve;
        }),
        sendSignal: () => undefined,
      };
      const bridgeStarted = Promise.withResolvers<RunningChild>();
      const commandResult = runRoonScapeCommand(
        ["--config", configurationFile],
        commandDependencies({
          currentDirectory: taskDirectory,
          authorizationFile: () => authorizationFile,
          loadConfiguration: (file) =>
            new FileDisplayConfigurationStore(file).load(),
          openRuntime: async () => ({
            socketPath,
            cleanup: async () => undefined,
          }),
          launchBridge: (options) => {
            const bridge = launchChildProcess(
              process.execPath,
              [
                bridgeEntry,
                "--config",
                options.configurationFile,
                "--authorization",
                options.authorizationFile,
              ],
              { ...process.env, ROONSCAPE_SOCKET: options.socketPath },
            );
            bridgeStarted.resolve(bridge);
            return bridge;
          },
          launchRenderer: () => renderer,
          delay: (milliseconds) =>
            new Promise((resolve) => {
              const timer = setTimeout(resolve, milliseconds);
              timer.unref();
            }),
        }),
      );

      let commandExit: number;
      let snapshot: PresentationSnapshot;
      try {
        snapshot = await readFirstSnapshot(
          socketPath,
          bridgeStarted.promise.then((bridge) => bridge.result),
          context.signal,
        );
      } finally {
        finishRenderer?.({ exitCode: 0, signal: null });
        commandExit = await commandResult;
      }

      assert.equal(commandExit, 0);
      assert.equal(snapshot.availability, "pairingRequired");
    });
  },
);

test("missing Display Configuration fails promptly without an interactive terminal", async () => {
  const errors: string[] = [];
  const dependencies = commandDependencies({
    writeError: (line) => errors.push(line),
  });

  const result = await runRoonScapeCommand([], dependencies);

  assert.equal(result, 1);
  assert.match(errors.join("\n"), /Display Configuration is missing/);
  assert.match(errors.join("\n"), /interactive terminal/);
  assert.match(errors.join("\n"), /--config PATH/);
});

test("first-time setup saves OLED defaults and continues into the presentation", async () => {
  const output: string[] = [];
  const events: string[] = [];
  let savedConfiguration:
    | Parameters<RoonScapeCommandDependencies["saveConfiguration"]>[1]
    | undefined;
  const bridge = pendingChild((signal) => events.push(`bridge:${signal}`));
  const dependencies = commandDependencies({
    terminalIsInteractive: () => true,
    configurationFileExists: () => false,
    discoverTrackedOutputs: async () => [
      {
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        trackedZoneName: "Living Room",
      },
    ],
    readSetupKey: async () => "enter",
    saveConfiguration: (configurationFile, configuration) => {
      events.push(`configuration:save:${configurationFile}`);
      savedConfiguration = configuration;
    },
    openRuntime: async () => ({
      socketPath: "/runtime/roonscape/roonscape.sock",
      cleanup: async () => {
        events.push("runtime:cleanup");
      },
    }),
    launchBridge: () => {
      events.push("bridge:start");
      return bridge;
    },
    launchRenderer: () => {
      events.push("renderer:start");
      return completedChild({ exitCode: 0, signal: null });
    },
    writeOutput: (line) => output.push(line),
  });

  const result = await runRoonScapeCommand([], dependencies);

  assert.equal(result, 0);
  assert.match(output.join("\n"), /official Roon client/);
  assert.match(output.join("\n"), /Settings.*Extensions/);
  assert.match(output.join("\n"), /Speaker System.*Living Room/);
  assert.doesNotMatch(output.join("\n"), /output-speaker-system/);
  assert.match(output.join("\n"), /5 minutes/);
  assert.match(output.join("\n"), /35 percent/);
  assert.match(output.join("\n"), /1 minute/);
  assert.match(output.join("\n"), /Layout mirroring dwell: 15 minutes/);
  assert.match(output.join("\n"), /Dark palette only: no/);
  assert.match(output.join("\n"), /Ctrl-C.*cancel without saving/);
  assert.doesNotMatch(output.join("\n"), /Retry|Quit|Press Q/);
  assert.deepEqual(savedConfiguration, {
    trackedOutputId: "output-speaker-system",
    trackedOutputName: "Speaker System",
    lyricsEnabled: true,
    oledProtection: {
      inactivityGracePeriodSeconds: 300,
      inactivityDimmedOpacity: 0.35,
      pixelShiftCadenceSeconds: 60,
      layoutFlipDwellSeconds: 900,
      darkPaletteOnly: false,
    },
  });
  assert.deepEqual(events, [
    "configuration:save:/config/roonscape/display.json",
    "bridge:start",
    "renderer:start",
    "bridge:SIGTERM",
    "runtime:cleanup",
  ]);
});

test("--setup preserves the saved choices and exits without launching", async () => {
  const output: string[] = [];
  const savedConfiguration = {
    trackedOutputId: "output-study",
    trackedOutputName: "USB DAC",
    lyricsEnabled: false,
    oledProtection: {
      inactivityGracePeriodSeconds: 240,
      inactivityDimmedOpacity: 0.3,
      pixelShiftCadenceSeconds: 45,
      layoutFlipDwellSeconds: 1200,
      darkPaletteOnly: true,
    },
  };
  let saved: typeof savedConfiguration | undefined;
  const result = await runRoonScapeCommand(
    ["--setup"],
    commandDependencies({
      terminalIsInteractive: () => true,
      loadConfiguration: () => savedConfiguration,
      configurationFileExists: () => true,
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          trackedZoneName: "Living Room",
        },
        {
          trackedOutputId: "output-study",
          trackedOutputName: "USB DAC",
          trackedZoneName: "Study",
        },
      ],
      readSetupKey: scriptedSetupKeys("enter", "enter"),
      readSetupValue: async (prompt, initialValue) => {
        assert.equal(prompt, "Show synchronized lyrics (y/n):");
        assert.equal(initialValue, "n");
        return initialValue;
      },
      saveConfiguration: (_configurationFile, configuration) => {
        saved = configuration as typeof savedConfiguration;
      },
      openRuntime: async () => {
        throw new Error("runtime should not be opened");
      },
      writeOutput: (line) => output.push(line),
    }),
  );

  assert.equal(result, 0);
  assert.match(output.join("\n"), /> USB DAC.*Study/);
  assert.match(output.join("\n"), /4 minutes/);
  assert.match(output.join("\n"), /30 percent/);
  assert.match(output.join("\n"), /45 seconds/);
  assert.match(output.join("\n"), /Layout mirroring dwell: 20 minutes/);
  assert.match(output.join("\n"), /Dark palette only: yes/);
  assert.deepEqual(saved, savedConfiguration);
});

for (const roonServerHost of ["roon-server.example", "192.0.2.72"]) {
  test(`--setup --roon-server uses ${roonServerHost}`, async () => {
    let discoveredWith: string | undefined;
    const result = await runRoonScapeCommand(
      ["--setup", "--roon-server", roonServerHost],
      commandDependencies({
        terminalIsInteractive: () => true,
        loadConfiguration: () => ({
          trackedOutputId: "output-studio",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        configurationFileExists: () => true,
        discoverTrackedOutputs: async (_authorizationFile, _signal, host) => {
          discoveredWith = host;
          return [
            {
              trackedOutputId: "output-studio",
              trackedOutputName: "Studio DAC",
              trackedZoneName: "Studio",
            },
          ];
        },
        readSetupKey: scriptedSetupKeys("enter", "enter"),
        saveConfiguration: () => undefined,
      }),
    );

    assert.equal(result, 0);
    assert.equal(discoveredWith, roonServerHost);
  });
}

test("--setup refuses to wait for input without an interactive terminal", async () => {
  const errors: string[] = [];
  let inputRead = false;
  const result = await runRoonScapeCommand(
    ["--setup"],
    commandDependencies({
      loadConfiguration: () => ({
        trackedOutputId: "output-study",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
      readSetupKey: async () => {
        inputRead = true;
        return "enter";
      },
      writeError: (line) => errors.push(line),
    }),
  );

  assert.equal(result, 1);
  assert.equal(inputRead, false);
  assert.match(errors.join("\n"), /requires an interactive terminal/);
});

test("--setup prefills OLED values and corrects invalid custom entries", async () => {
  const errors: string[] = [];
  const prompts: Array<{ prompt: string; initialValue: string }> = [];
  const answers = [
    "y",
    "0",
    "390",
    "100",
    "25",
    "1.5",
    "90",
    "-1",
    "off",
    "maybe",
    "n",
  ];
  let savedConfiguration:
    | Parameters<RoonScapeCommandDependencies["saveConfiguration"]>[1]
    | undefined;
  const result = await runRoonScapeCommand(
    ["--setup"],
    commandDependencies({
      terminalIsInteractive: () => true,
      loadConfiguration: () => ({
        trackedOutputId: "output-study",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
        oledProtection: {
          inactivityGracePeriodSeconds: 240,
          inactivityDimmedOpacity: 0.3,
          pixelShiftCadenceSeconds: 45,
          layoutFlipDwellSeconds: 1200,
          darkPaletteOnly: true,
        },
      }),
      configurationFileExists: () => true,
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-study",
          trackedOutputName: "USB DAC",
          trackedZoneName: "Study",
        },
      ],
      readSetupKey: scriptedSetupKeys("enter", "customize"),
      readSetupValue: async (prompt, initialValue) => {
        prompts.push({ prompt, initialValue });
        const answer = answers.shift();
        if (answer === undefined) {
          throw new Error("an OLED answer was not scripted");
        }
        return answer;
      },
      saveConfiguration: (_configurationFile, configuration) => {
        savedConfiguration = configuration;
      },
      writeError: (line) => errors.push(line),
    }),
  );

  assert.equal(result, 0);
  assert.deepEqual(prompts, [
    { prompt: "Show synchronized lyrics (y/n):", initialValue: "y" },
    { prompt: "Inactivity grace period in seconds:", initialValue: "240" },
    { prompt: "Inactivity grace period in seconds:", initialValue: "240" },
    { prompt: "Dimmed opacity in percent:", initialValue: "30" },
    { prompt: "Dimmed opacity in percent:", initialValue: "30" },
    { prompt: "Pixel-shift cadence in seconds:", initialValue: "45" },
    { prompt: "Pixel-shift cadence in seconds:", initialValue: "45" },
    {
      prompt: "Layout mirroring dwell in seconds (or off):",
      initialValue: "1200",
    },
    {
      prompt: "Layout mirroring dwell in seconds (or off):",
      initialValue: "1200",
    },
    { prompt: "Dark palette only (y/n):", initialValue: "y" },
    { prompt: "Dark palette only (y/n):", initialValue: "y" },
  ]);
  assert.match(
    errors.join("\n"),
    /Inactivity grace period must be a positive whole number/,
  );
  assert.match(errors.join("\n"), /less than 100 percent/);
  assert.match(
    errors.join("\n"),
    /Pixel-shift cadence must be a positive whole number/,
  );
  assert.match(
    errors.join("\n"),
    /Layout mirroring dwell must be a positive whole number of seconds or off/,
  );
  assert.match(errors.join("\n"), /Enter y for yes or n for no/);
  assert.deepEqual(savedConfiguration, {
    trackedOutputId: "output-study",
    trackedOutputName: "USB DAC",
    lyricsEnabled: true,
    oledProtection: {
      inactivityGracePeriodSeconds: 390,
      inactivityDimmedOpacity: 0.25,
      pixelShiftCadenceSeconds: 90,
      layoutFlipDwellSeconds: null,
      darkPaletteOnly: false,
    },
  });
});

test("--setup presents saved opacity in familiar percentage units", async () => {
  const output: string[] = [];
  let opacityInitialValue: string | undefined;
  const result = await runRoonScapeCommand(
    ["--setup"],
    commandDependencies({
      terminalIsInteractive: () => true,
      loadConfiguration: () => ({
        trackedOutputId: "output-study",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
        oledProtection: {
          inactivityGracePeriodSeconds: 240,
          inactivityDimmedOpacity: 0.29,
          pixelShiftCadenceSeconds: 45,
          layoutFlipDwellSeconds: 1200,
          darkPaletteOnly: true,
        },
      }),
      configurationFileExists: () => true,
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-study",
          trackedOutputName: "USB DAC",
          trackedZoneName: "Study",
        },
      ],
      readSetupKey: scriptedSetupKeys("enter", "customize"),
      readSetupValue: async (prompt, initialValue) => {
        if (prompt === "Dimmed opacity in percent:") {
          opacityInitialValue = initialValue;
        }
        return initialValue;
      },
      saveConfiguration: () => undefined,
      writeOutput: (line) => output.push(line),
    }),
  );

  assert.equal(result, 0);
  assert.match(output.join("\n"), /Use 29 percent dimmed opacity/);
  assert.equal(opacityInitialValue, "29");
});

test("--setup --config changes only the Tracked Output with a private atomic replacement", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "settings/display.json");
    await mkdir(path.dirname(configurationFile), { recursive: true });
    await writeFile(
      configurationFile,
      '{"trackedOutputId":"output-speaker-system","lyricsEnabled":true,"trackedOutputName":"Speaker System","oledProtection":{"inactivityGracePeriodSeconds":240,"inactivityDimmedOpacity":0.3,"pixelShiftCadenceSeconds":45,"layoutFlipDwellSeconds":1200,"darkPaletteOnly":true}}\n',
      { mode: 0o644 },
    );
    const configurationStore = new FileDisplayConfigurationStore(
      configurationFile,
    );
    const result = await runRoonScapeCommand(
      ["--setup", "--config", "settings/display.json"],
      commandDependencies({
        currentDirectory: taskDirectory,
        standardConfigurationFile: () => {
          throw new Error("the standard path should not be selected");
        },
        terminalIsInteractive: () => true,
        loadConfiguration: (selectedFile) => {
          assert.equal(selectedFile, configurationFile);
          return configurationStore.load();
        },
        configurationFileExists: (selectedFile) =>
          selectedFile === configurationFile,
        discoverTrackedOutputs: async () => [
          {
            trackedOutputId: "output-speaker-system",
            trackedOutputName: "Speaker System",
            trackedZoneName: "Living Room",
          },
          {
            trackedOutputId: "output-study",
            trackedOutputName: "USB DAC",
            trackedZoneName: "Study",
          },
        ],
        readSetupKey: scriptedSetupKeys("down", "enter", "enter"),
        saveConfiguration: (selectedFile, configuration) => {
          assert.equal(selectedFile, configurationFile);
          configurationStore.save(configuration);
        },
      }),
    );

    assert.equal(result, 0);
    assert.deepEqual(configurationStore.load(), {
      trackedOutputId: "output-study",
      trackedOutputName: "USB DAC",
      lyricsEnabled: true,
      oledProtection: {
        inactivityGracePeriodSeconds: 240,
        inactivityDimmedOpacity: 0.3,
        pixelShiftCadenceSeconds: 45,
        layoutFlipDwellSeconds: 1200,
        darkPaletteOnly: true,
      },
    });
    assert.match(await readFile(configurationFile, "utf8"), /output-study/);
    assert.equal((await stat(configurationFile)).mode & 0o777, 0o600);
    assert.deepEqual(await readdir(path.dirname(configurationFile)), [
      "display.json",
    ]);
  });
});

for (const cancelAt of ["lyrics", "OLED"]) {
  test(`cancelling ${cancelAt} reconfiguration leaves the Display Configuration byte-for-byte intact`, async () => {
    await withTaskDirectory(async (taskDirectory) => {
      const configurationFile = path.join(taskDirectory, "display.json");
      const original = `{
  "trackedOutputId": "output-study",
  "trackedOutputName": "USB DAC",
  "lyricsEnabled": false,
  "oledProtection": {
    "inactivityGracePeriodSeconds": 240,
    "inactivityDimmedOpacity": 0.3,
    "pixelShiftCadenceSeconds": 45,
    "layoutFlipDwellSeconds": 1200,
    "darkPaletteOnly": true
  }
}
`;
      await writeFile(configurationFile, original, { mode: 0o600 });
      const configurationStore = new FileDisplayConfigurationStore(
        configurationFile,
      );
      const result = await runRoonScapeCommand(
        ["--setup", "--config", configurationFile],
        commandDependencies({
          terminalIsInteractive: () => true,
          loadConfiguration: () => configurationStore.load(),
          configurationFileExists: () => true,
          discoverTrackedOutputs: async () => [
            {
              trackedOutputId: "output-study",
              trackedOutputName: "USB DAC",
              trackedZoneName: "Study",
            },
          ],
          readSetupKey: scriptedSetupKeys("enter", "customize"),
          readSetupValue: async (prompt) => {
            if (
              cancelAt === "OLED" &&
              prompt === "Show synchronized lyrics (y/n):"
            )
              return "y";
            throw new DOMException("cancelled", "AbortError");
          },
          saveConfiguration: (_selectedFile, configuration) =>
            configurationStore.save(configuration),
        }),
      );

      assert.equal(result, 130);
      assert.equal(await readFile(configurationFile, "utf8"), original);
    });
  });
}

test("failed reconfiguration leaves the Display Configuration byte-for-byte intact", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "config/display.json");
    const original =
      '{"trackedOutputId":"output-study","lyricsEnabled":true,"trackedOutputName":"Speaker System","oledProtection":{"inactivityGracePeriodSeconds":240,"inactivityDimmedOpacity":0.3,"pixelShiftCadenceSeconds":45,"layoutFlipDwellSeconds":1200,"darkPaletteOnly":true}}\n';
    await mkdir(path.dirname(configurationFile), { recursive: true });
    await writeFile(configurationFile, original, { mode: 0o600 });
    const configurationStore = new FileDisplayConfigurationStore(
      configurationFile,
    );
    const errors: string[] = [];
    await chmod(path.dirname(configurationFile), 0o500);

    try {
      const result = await runRoonScapeCommand(
        ["--setup", "--config", configurationFile],
        commandDependencies({
          terminalIsInteractive: () => true,
          loadConfiguration: () => configurationStore.load(),
          configurationFileExists: () => true,
          discoverTrackedOutputs: async () => [
            {
              trackedOutputId: "output-study",
              trackedOutputName: "USB DAC",
              trackedZoneName: "Study",
            },
          ],
          readSetupKey: scriptedSetupKeys("enter", "enter"),
          saveConfiguration: (_selectedFile, configuration) =>
            configurationStore.save(configuration),
          writeError: (line) => errors.push(line),
        }),
      );

      assert.equal(result, 1);
      assert.match(errors.join("\n"), /Could not complete setup/);
      assert.equal(await readFile(configurationFile, "utf8"), original);
    } finally {
      await chmod(path.dirname(configurationFile), 0o700);
    }
  });
});

test("setup atomically publishes a private Display Configuration before launch", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "config/display.json");
    const configurationStore = new FileDisplayConfigurationStore(
      configurationFile,
    );
    let configurationAtLaunch:
      ReturnType<FileDisplayConfigurationStore["load"]> | undefined;
    const bridge = pendingChild(() => undefined);

    const result = await runRoonScapeCommand(
      [],
      commandDependencies({
        standardConfigurationFile: () => configurationFile,
        terminalIsInteractive: () => true,
        configurationFileExists: () => false,
        discoverTrackedOutputs: async () => [
          {
            trackedOutputId: "output-speaker-system",
            trackedOutputName: "Speaker System",
            trackedZoneName: "Living Room",
          },
        ],
        readSetupKey: async () => "enter",
        saveConfiguration: (_configurationFile, configuration) =>
          configurationStore.save(configuration),
        openRuntime: async () => ({
          socketPath: "/runtime/roonscape/roonscape.sock",
          cleanup: async () => undefined,
        }),
        launchBridge: () => {
          configurationAtLaunch = configurationStore.load();
          return bridge;
        },
        launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      }),
    );

    assert.equal(result, 0);
    assert.equal(
      configurationAtLaunch?.trackedOutputId,
      "output-speaker-system",
    );
    assert.equal((await stat(configurationFile)).mode & 0o777, 0o600);
    assert.deepEqual(await readdir(path.dirname(configurationFile)), [
      "display.json",
    ]);
  });
});

test("waiting for Roon Authorization keeps one discovery attempt active", async () => {
  const output: string[] = [];
  const discoveryAuthorizations: string[] = [];
  let keyRead = 0;
  let finishDiscovery:
    | ((
        outputs: Array<{
          trackedOutputId: string;
          trackedOutputName: string;
          trackedZoneName: string;
        }>,
      ) => void)
    | undefined;
  const result = await runRoonScapeCommand(
    ["--setup"],
    commandDependencies({
      terminalIsInteractive: () => true,
      discoverTrackedOutputs: (authorizationFile, signal) => {
        discoveryAuthorizations.push(authorizationFile);
        return new Promise((resolve, reject) => {
          finishDiscovery = resolve;
          signal.addEventListener(
            "abort",
            () => reject(new DOMException("cancelled", "AbortError")),
            { once: true },
          );
        });
      },
      readSetupKey: async () => {
        keyRead += 1;
        return "enter";
      },
      delay: async () => undefined,
      writeOutput: (line) => {
        output.push(line);
        if (line.startsWith("Still waiting")) {
          finishDiscovery?.([
            {
              trackedOutputId: "output-speaker-system",
              trackedOutputName: "Speaker System",
              trackedZoneName: "Living Room",
            },
          ]);
        }
      },
      saveConfiguration: () => undefined,
    }),
  );

  assert.equal(result, 0);
  assert.equal(keyRead, 2);
  assert.deepEqual(discoveryAuthorizations, [
    "/state/roonscape/authorization.json",
  ]);
  assert.match(output.join("\n"), /Still waiting/);
  assert.match(output.join("\n"), /same network/);
  assert.doesNotMatch(output.join("\n"), /Retry|Quit/);
});

test("Ctrl-C while waiting for Roon Authorization leaves Display Configuration untouched", async () => {
  let discoveryCancelled = false;
  let saved = false;
  let launched = false;
  let interruptSetup: ((signal: "SIGINT") => void) | undefined;
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      terminalIsInteractive: () => true,
      discoverTrackedOutputs: (_authorizationFile, signal) => {
        queueMicrotask(() => interruptSetup?.("SIGINT"));
        return new Promise((_, reject) => {
          signal.addEventListener(
            "abort",
            () => {
              discoveryCancelled = true;
              reject(new DOMException("cancelled", "AbortError"));
            },
            { once: true },
          );
        });
      },
      delay: () => new Promise(() => undefined),
      saveConfiguration: () => {
        saved = true;
      },
      openRuntime: async () => {
        launched = true;
        throw new Error("runtime should not be opened");
      },
      subscribeToTermination: (handler) => {
        interruptSetup = handler;
        return () => undefined;
      },
    }),
  );

  assert.equal(result, 130);
  assert.equal(discoveryCancelled, true);
  assert.equal(saved, false);
  assert.equal(launched, false);
});

test("arrow-key selection disambiguates identical Tracked Output choices", async () => {
  const output: string[] = [];
  let selectedTrackedOutput = "";
  const bridge = pendingChild(() => undefined);
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      terminalIsInteractive: () => true,
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-usb-dac-left",
          trackedOutputName: "USB DAC",
          trackedZoneName: "Living Room",
        },
        {
          trackedOutputId: "output-usb-dac-right",
          trackedOutputName: "USB DAC",
          trackedZoneName: "Living Room",
        },
      ],
      readSetupKey: scriptedSetupKeys("down", "enter", "enter"),
      saveConfiguration: (_configurationFile, configuration) => {
        selectedTrackedOutput = configuration.trackedOutputId;
      },
      openRuntime: async () => ({
        socketPath: "/runtime/roonscape/roonscape.sock",
        cleanup: async () => undefined,
      }),
      launchBridge: () => bridge,
      launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      writeSetupLines: (lines, replacePrevious) => {
        if (replacePrevious) {
          output.splice(output.length - lines.length, lines.length);
        }
        output.push(...lines);
      },
      writeOutput: (line) => output.push(line),
    }),
  );

  assert.equal(result, 0);
  assert.equal(selectedTrackedOutput, "output-usb-dac-right");
  assert.equal(
    output.filter((line) => line.startsWith("Choose the Tracked Output"))
      .length,
    1,
  );
  assert.match(output.join("\n"), /USB DAC.*Living Room.*output-usb-dac-left/);
  assert.match(output.join("\n"), /USB DAC.*Living Room.*output-usb-dac-right/);
});

test("OLED defaults require explicit acceptance before saving", async () => {
  let keyRead = 0;
  let saved = false;
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      terminalIsInteractive: () => true,
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          trackedZoneName: "Living Room",
        },
      ],
      readSetupKey: () => {
        keyRead += 1;
        if (keyRead === 1) {
          return Promise.resolve("enter");
        }
        if (keyRead === 2) {
          return Promise.resolve("down");
        }
        return Promise.reject(new DOMException("cancelled", "AbortError"));
      },
      saveConfiguration: () => {
        saved = true;
      },
    }),
  );

  assert.equal(result, 130);
  assert.equal(saved, false);
});

test("empty discovery exits with guidance to rerun setup", async () => {
  const errors: string[] = [];
  let discoveryAttempt = 0;
  let saved = false;
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      terminalIsInteractive: () => true,
      discoverTrackedOutputs: async () => {
        discoveryAttempt += 1;
        return [];
      },
      saveConfiguration: () => {
        saved = true;
      },
      writeError: (line) => errors.push(line),
    }),
  );

  assert.equal(result, 1);
  assert.equal(discoveryAttempt, 1);
  assert.equal(saved, false);
  assert.match(errors.join("\n"), /No Tracked Outputs/);
  assert.match(errors.join("\n"), /rerun roonscape --setup/);
});

test("failed discovery exits with guidance to rerun setup", async () => {
  const errors: string[] = [];
  const result = await runRoonScapeCommand(
    ["--setup"],
    commandDependencies({
      terminalIsInteractive: () => true,
      discoverTrackedOutputs: async () => {
        throw new Error("network unavailable");
      },
      writeError: (line) => errors.push(line),
    }),
  );

  assert.equal(result, 1);
  assert.match(errors.join("\n"), /network unavailable/);
  assert.match(errors.join("\n"), /Rerun roonscape --setup to try again/);
});

test("malformed interactive Display Configuration is reported before repair is offered", async () => {
  const events: string[] = [];
  let saved = false;
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      terminalIsInteractive: () => true,
      configurationFileExists: () => true,
      readSetupKey: async () => {
        throw new DOMException("cancelled", "AbortError");
      },
      writeError: (line) => events.push(`error:${line}`),
      writeOutput: (line) => events.push(`output:${line}`),
      saveConfiguration: () => {
        saved = true;
      },
    }),
  );

  assert.equal(result, 130);
  assert.equal(saved, false);
  assert.match(events[0] ?? "", /Display Configuration is invalid/);
  assert.match(events[1] ?? "", /repair/);
});

test("malformed noninteractive Display Configuration never enters setup", async () => {
  const errors: string[] = [];
  let inputRead = false;
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      configurationFileExists: () => true,
      terminalIsInteractive: () => false,
      readSetupKey: async () => {
        inputRead = true;
        return "enter";
      },
      writeError: (line) => errors.push(line),
    }),
  );

  assert.equal(result, 1);
  assert.equal(inputRead, false);
  assert.match(errors.join("\n"), /missing or invalid/);
  assert.match(errors.join("\n"), /interactive terminal/);
});

test("configured start owns private XDG runtime state and removes it on exit", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const runtimeRoot = path.join(taskDirectory, "runtime");
    await mkdir(runtimeRoot);
    await chmod(runtimeRoot, 0o700);
    const events: string[] = [];
    const bridge = pendingChild((signal) => events.push(`bridge:${signal}`));
    const environment = { XDG_RUNTIME_DIR: runtimeRoot };
    const dependencies = commandDependencies({
      environment,
      loadConfiguration: () => ({
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
      openRuntime: async () =>
        openRuntimeSession({
          environment,
          processId: process.pid,
          userId: process.getuid?.() ?? 1_000,
        }),
      launchBridge: ({ socketPath }) => {
        events.push(
          `runtime-mode:${(statSync(path.dirname(socketPath)).mode & 0o777).toString(8)}`,
        );
        return bridge;
      },
      launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
    });

    const result = await runRoonScapeCommand([], dependencies);

    assert.equal(result, 0);
    assert.deepEqual(events, ["runtime-mode:700", "bridge:SIGTERM"]);
    await assert.rejects(access(path.join(runtimeRoot, "roonscape")), {
      code: "ENOENT",
    });
    assert.equal((await stat(runtimeRoot)).mode & 0o777, 0o700);
  });
});

test("uses a validated per-user runtime directory when XDG_RUNTIME_DIR is absent", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const runtimeRoot = path.join(taskDirectory, "run-user-1000");
    await mkdir(runtimeRoot, { mode: 0o700 });
    const bridge = pendingChild(() => undefined);
    let selectedSocket = "";
    const result = await runRoonScapeCommand(
      [],
      commandDependencies({
        environment: {},
        loadConfiguration: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        openRuntime: async () =>
          openRuntimeSession({
            environment: {},
            processId: process.pid,
            userId: process.getuid?.() ?? 1_000,
            fallbackRuntimeRoot: () => runtimeRoot,
          }),
        launchBridge: ({ socketPath }) => {
          selectedSocket = socketPath;
          return bridge;
        },
        launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      }),
    );

    assert.equal(result, 0);
    assert.equal(
      selectedSocket,
      path.join(runtimeRoot, "roonscape/roonscape.sock"),
    );
  });
});

test("fails with remediation when no safe runtime directory is available", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const unavailableRoot = path.join(taskDirectory, "missing-runtime");
    const environment = { XDG_RUNTIME_DIR: unavailableRoot };
    const errors: string[] = [];
    const result = await runRoonScapeCommand(
      [],
      commandDependencies({
        environment,
        loadConfiguration: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        openRuntime: async () =>
          openRuntimeSession({
            environment,
            processId: process.pid,
            userId: process.getuid?.() ?? 1_000,
          }),
        writeError: (line) => errors.push(line),
      }),
    );

    assert.equal(result, 1);
    assert.match(
      errors.join("\n"),
      /set XDG_RUNTIME_DIR to a private runtime directory/,
    );
    await assert.rejects(access(unavailableRoot), { code: "ENOENT" });
  });
});

test("a live RoonScape session excludes a second invocation", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const runtimeRoot = path.join(taskDirectory, "runtime");
    await mkdir(runtimeRoot, { mode: 0o700 });
    const environment = { XDG_RUNTIME_DIR: runtimeRoot };
    const runtimeOptions = {
      environment,
      processId: process.pid,
      userId: process.getuid?.() ?? 1_000,
    };
    const firstSession = openRuntimeSession(runtimeOptions);
    const errors: string[] = [];

    try {
      const result = await runRoonScapeCommand(
        [],
        commandDependencies({
          environment,
          loadConfiguration: () => ({
            trackedOutputId: "output-speaker-system",
            trackedOutputName: "Speaker System",
            lyricsEnabled: true,
          }),
          openRuntime: async () => openRuntimeSession(runtimeOptions),
          writeError: (line) => errors.push(line),
        }),
      );

      assert.equal(result, 1);
      assert.match(errors.join("\n"), /already running/);
    } finally {
      await firstSession.cleanup();
    }
  });
});

test("stale runtime artifacts are reclaimed only after their owner is gone", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const runtimeRoot = path.join(taskDirectory, "runtime");
    await mkdir(runtimeRoot, { mode: 0o700 });
    const environment = { XDG_RUNTIME_DIR: runtimeRoot };
    const userId = process.getuid?.() ?? 1_000;
    const staleSession = openRuntimeSession({
      environment,
      processId: 424_242,
      userId,
      observeProcessIdentity: () => ({
        status: "observed",
        processStartTimeTicks: "stale-start",
      }),
    });
    await writeFile(staleSession.socketPath, "stale socket artifact");
    const bridge = pendingChild(() => undefined);
    let staleArtifactWasRemoved = false;

    const result = await runRoonScapeCommand(
      [],
      commandDependencies({
        environment,
        loadConfiguration: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        openRuntime: async () =>
          openRuntimeSession({
            environment,
            processId: process.pid,
            userId,
            observeProcessIdentity: (processId) =>
              processId === process.pid
                ? {
                    status: "observed",
                    processStartTimeTicks: "current-start",
                  }
                : { status: "absent" },
          }),
        launchBridge: ({ socketPath }) => {
          try {
            statSync(socketPath);
          } catch (error) {
            staleArtifactWasRemoved =
              error instanceof Error &&
              "code" in error &&
              (error as NodeJS.ErrnoException).code === "ENOENT";
          }
          return bridge;
        },
        launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      }),
    );

    assert.equal(result, 0);
    assert.equal(staleArtifactWasRemoved, true);
  });
});

test("runtime artifacts without verifiable ownership are preserved", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const runtimeRoot = path.join(taskDirectory, "runtime");
    const runtimeDirectory = path.join(runtimeRoot, "roonscape");
    const unknownArtifact = path.join(runtimeDirectory, "roonscape.sock");
    await mkdir(runtimeDirectory, { mode: 0o700, recursive: true });
    await chmod(runtimeRoot, 0o700);
    await writeFile(unknownArtifact, "unknown owner");
    const environment = { XDG_RUNTIME_DIR: runtimeRoot };
    const errors: string[] = [];

    const result = await runRoonScapeCommand(
      [],
      commandDependencies({
        environment,
        loadConfiguration: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        openRuntime: async () =>
          openRuntimeSession({
            environment,
            processId: process.pid,
            userId: process.getuid?.() ?? 1_000,
          }),
        writeError: (line) => errors.push(line),
      }),
    );

    assert.equal(result, 1);
    assert.match(errors.join("\n"), /Cannot verify runtime artifacts/);
    assert.equal(await access(unknownArtifact), undefined);
  });
});

test("an ownership directory without a record fails without spinning", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const runtimeRoot = path.join(taskDirectory, "runtime");
    const ownershipDirectory = path.join(runtimeRoot, "roonscape/owner");
    await mkdir(ownershipDirectory, { mode: 0o700, recursive: true });
    await chmod(runtimeRoot, 0o700);
    await chmod(path.dirname(ownershipDirectory), 0o700);
    await writeFile(path.join(ownershipDirectory, "unknown"), "unverified");
    const environment = { XDG_RUNTIME_DIR: runtimeRoot };
    const errors: string[] = [];

    const result = await runRoonScapeCommand(
      [],
      commandDependencies({
        environment,
        loadConfiguration: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        openRuntime: async () =>
          openRuntimeSession({
            environment,
            processId: process.pid,
            userId: process.getuid?.() ?? 1_000,
          }),
        writeError: (line) => errors.push(line),
      }),
    );

    assert.equal(result, 1);
    assert.match(
      errors.join("\n"),
      /Cannot verify existing RoonScape runtime ownership/,
    );
    assert.equal(await access(ownershipDirectory), undefined);
  });
});

test("an interrupted runtime recovery is reclaimed after its owner is gone", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const runtimeRoot = path.join(taskDirectory, "runtime");
    const runtimeDirectory = path.join(runtimeRoot, "roonscape");
    const interruptedRecovery = path.join(runtimeDirectory, ".recovering");
    await mkdir(interruptedRecovery, { mode: 0o700, recursive: true });
    await chmod(runtimeRoot, 0o700);
    await chmod(runtimeDirectory, 0o700);
    await writeFile(
      path.join(interruptedRecovery, "session.json"),
      '{"processId":424242,"processStartTimeTicks":"stale-start","token":"interrupted"}\n',
      { mode: 0o600 },
    );
    const environment = { XDG_RUNTIME_DIR: runtimeRoot };
    const bridge = pendingChild(() => undefined);
    let bridgeStarted = false;

    const result = await runRoonScapeCommand(
      [],
      commandDependencies({
        environment,
        loadConfiguration: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        openRuntime: async () =>
          openRuntimeSession({
            environment,
            processId: process.pid,
            userId: process.getuid?.() ?? 1_000,
            observeProcessIdentity: (processId) =>
              processId === process.pid
                ? {
                    status: "observed",
                    processStartTimeTicks: "current-start",
                  }
                : { status: "absent" },
          }),
        launchBridge: () => {
          bridgeStarted = true;
          return bridge;
        },
        launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      }),
    );

    assert.equal(result, 0);
    assert.equal(bridgeStarted, true);
  });
});

test("a child failure determines the session result and stops its peer", async () => {
  const events: string[] = [];
  const renderer = pendingChild((signal) => events.push(`renderer:${signal}`));
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      loadConfiguration: () => ({
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
      openRuntime: async () => ({
        socketPath: "/runtime/roonscape/roonscape.sock",
        cleanup: async () => {
          events.push("runtime:cleanup");
        },
      }),
      launchBridge: () => completedChild({ exitCode: 7, signal: null }),
      launchRenderer: () => renderer,
    }),
  );

  assert.equal(result, 7);
  assert.deepEqual(events, ["renderer:SIGTERM", "runtime:cleanup"]);
});

test("a child signal remains observable as a launcher failure", async () => {
  const errors: string[] = [];
  const bridge = pendingChild(() => undefined);
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      loadConfiguration: () => ({
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
      openRuntime: async () => ({
        socketPath: "/runtime/roonscape/roonscape.sock",
        cleanup: async () => undefined,
      }),
      launchBridge: () => bridge,
      launchRenderer: () =>
        completedChild({ exitCode: null, signal: "SIGSEGV" }),
      writeError: (line) => errors.push(line),
    }),
  );

  assert.equal(result, 1);
  assert.match(errors.join("\n"), /renderer exited from SIGSEGV/);
});

test("launcher termination stops both children and cleans runtime state", async () => {
  const events: string[] = [];
  const bridge = pendingChild((signal) => events.push(`bridge:${signal}`));
  const renderer = pendingChild((signal) => events.push(`renderer:${signal}`));
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      loadConfiguration: () => ({
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
      openRuntime: async () => ({
        socketPath: "/runtime/roonscape/roonscape.sock",
        cleanup: async () => {
          events.push("runtime:cleanup");
        },
      }),
      launchBridge: () => bridge,
      launchRenderer: () => renderer,
      subscribeToTermination: (handler) => {
        queueMicrotask(() => handler("SIGTERM"));
        return () => events.push("signals:unsubscribe");
      },
    }),
  );

  assert.equal(result, 0);
  assert.deepEqual(events, [
    "bridge:SIGTERM",
    "renderer:SIGTERM",
    "signals:unsubscribe",
    "runtime:cleanup",
  ]);
});

test("a child still running after five seconds is forcibly terminated", async () => {
  const events: string[] = [];
  const bridge = stubbornChild((signal) => events.push(`bridge:${signal}`));
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      loadConfiguration: () => ({
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
      openRuntime: async () => ({
        socketPath: "/runtime/roonscape/roonscape.sock",
        cleanup: async () => undefined,
      }),
      launchBridge: () => bridge,
      launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      delay: async (milliseconds) => {
        events.push(`delay:${milliseconds}`);
      },
    }),
  );

  assert.equal(result, 0);
  assert.deepEqual(events, ["bridge:SIGTERM", "delay:5000", "bridge:SIGKILL"]);
});

test("shutdown remains bounded when a child never reports exit", async () => {
  const events: string[] = [];
  const errors: string[] = [];
  const result = await runRoonScapeCommand(
    [],
    commandDependencies({
      loadConfiguration: () => ({
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
      openRuntime: async () => ({
        socketPath: "/runtime/roonscape/roonscape.sock",
        cleanup: async () => {
          events.push("runtime:cleanup");
        },
      }),
      launchBridge: () =>
        unresponsiveChild((signal) => events.push(`bridge:${signal}`)),
      launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      delay: async (milliseconds) => {
        events.push(`delay:${milliseconds}`);
      },
      writeError: (line) => errors.push(line),
    }),
  );

  assert.equal(result, 1);
  assert.deepEqual(events, [
    "bridge:SIGTERM",
    "delay:5000",
    "bridge:SIGKILL",
    "delay:1000",
    "runtime:cleanup",
  ]);
  assert.match(errors.join("\n"), /did not report exit after SIGKILL/);
});

function commandDependencies(
  overrides: Partial<RoonScapeCommandDependencies> = {},
): RoonScapeCommandDependencies {
  const writeOutput = overrides.writeOutput ?? (() => undefined);
  return {
    version: "0.1.0-test",
    environment: {},
    currentDirectory: "/working",
    standardConfigurationFile: () => "/config/roonscape/display.json",
    authorizationFile: () => "/state/roonscape/authorization.json",
    loadConfiguration: () => null,
    configurationFileExists: () => false,
    terminalIsInteractive: () => false,
    discoverTrackedOutputs: async () => {
      throw new Error("Tracked Outputs should not be discovered");
    },
    readSetupKey: async () => {
      throw new Error("setup input should not be read");
    },
    readSetupValue: async (_prompt, initialValue) => initialValue,
    saveConfiguration: () => {
      throw new Error("Display Configuration should not be saved");
    },
    openRuntime: async () => {
      throw new Error("runtime should not be opened");
    },
    launchBridge: () => {
      throw new Error("bridge should not be launched");
    },
    launchRenderer: () => {
      throw new Error("renderer should not be launched");
    },
    subscribeToTermination: () => () => undefined,
    delay: async () => undefined,
    writeSetupLines: (lines) => lines.forEach(writeOutput),
    writeOutput,
    writeError: () => undefined,
    ...overrides,
  };
}

async function readFirstSnapshot(
  socketPath: string,
  bridgeResult: Promise<ChildResult>,
  testSignal: AbortSignal,
): Promise<PresentationSnapshot> {
  const stopSnapshotObservation = new AbortController();
  const snapshotSignal = AbortSignal.any([
    testSignal,
    stopSnapshotObservation.signal,
  ]);
  try {
    return await Promise.race([
      readSnapshotWhenAvailable(socketPath, snapshotSignal),
      bridgeResult.then((result) => {
        throw new Error(
          `RoonScape Bridge exited before publishing a snapshot (${result.exitCode ?? result.signal})`,
        );
      }),
    ]);
  } finally {
    stopSnapshotObservation.abort();
  }
}

async function readSnapshotWhenAvailable(
  socketPath: string,
  signal: AbortSignal,
): Promise<PresentationSnapshot> {
  for (;;) {
    signal.throwIfAborted();
    try {
      await access(socketPath);
      const client = createConnection(socketPath);
      const lines = createInterface({ input: client });
      try {
        const [line] = (await once(lines, "line", { signal })) as [string];
        return JSON.parse(line) as PresentationSnapshot;
      } finally {
        client.destroy();
      }
    } catch (error) {
      if (!isMissingPathError(error)) {
        throw error;
      }
    }
    await wait(10, undefined, { signal });
  }
}

function isMissingPathError(error: unknown): boolean {
  return error instanceof Error && "code" in error && error.code === "ENOENT";
}

function completedChild(result: ChildResult): RunningChild {
  return {
    result: Promise.resolve(result),
    sendSignal: () => undefined,
  };
}

function scriptedSetupKeys(
  ...keys: SetupKey[]
): RoonScapeCommandDependencies["readSetupKey"] {
  let keyRead = 0;
  return async () => {
    const key = keys[keyRead];
    keyRead += 1;
    if (key === undefined) {
      throw new Error("a setup key was not scripted");
    }
    return key;
  };
}

function pendingChild(
  observeSignal: (signal: "SIGTERM" | "SIGKILL") => void,
): RunningChild {
  let finish: ((result: ChildResult) => void) | undefined;
  const result = new Promise<ChildResult>((resolve) => {
    finish = resolve;
  });
  return {
    result,
    sendSignal: (signal) => {
      observeSignal(signal);
      finish?.({ exitCode: 0, signal: null });
    },
  };
}

function stubbornChild(
  observeSignal: (signal: "SIGTERM" | "SIGKILL") => void,
): RunningChild {
  let finish: ((result: ChildResult) => void) | undefined;
  const result = new Promise<ChildResult>((resolve) => {
    finish = resolve;
  });
  return {
    result,
    sendSignal: (signal) => {
      observeSignal(signal);
      if (signal === "SIGKILL") {
        finish?.({ exitCode: null, signal });
      }
    },
  };
}

function unresponsiveChild(
  observeSignal: (signal: "SIGTERM" | "SIGKILL") => void,
): RunningChild {
  return {
    result: new Promise(() => undefined),
    sendSignal: observeSignal,
  };
}

for (const savedChoice of [null, true, false]) {
  for (const answer of [" Y ", " n "]) {
    test(`setup lyrics choice ${savedChoice} accepts ${JSON.stringify(answer)} after invalid input`, async () => {
      const errors: string[] = [];
      const prompts: string[] = [];
      const answers = ["", "yes", "1", answer];
      let saved:
        | Parameters<RoonScapeCommandDependencies["saveConfiguration"]>[1]
        | undefined;
      const result = await runRoonScapeCommand(
        ["--setup"],
        commandDependencies({
          terminalIsInteractive: () => true,
          loadConfiguration: () =>
            savedChoice === null
              ? null
              : {
                  trackedOutputId: "output-old",
                  trackedOutputName: "Old Speaker",
                  lyricsEnabled: savedChoice,
                },
          discoverTrackedOutputs: async () => [
            {
              trackedOutputId: "output-new",
              trackedOutputName: "New Speaker",
              trackedZoneName: "Study",
            },
          ],
          readSetupKey: async () => {
            prompts.push("key");
            return "enter";
          },
          readSetupValue: async (prompt, initialValue) => {
            assert.equal(prompt, "Show synchronized lyrics (y/n):");
            assert.equal(initialValue, savedChoice === false ? "n" : "y");
            prompts.push("lyrics");
            return answers.shift()!;
          },
          saveConfiguration: (_file, configuration) => {
            saved = configuration;
          },
          writeError: (line) => errors.push(line),
        }),
      );
      assert.equal(result, 0);
      assert.equal(saved?.lyricsEnabled, answer.trim().toLowerCase() === "y");
      assert.equal(saved?.trackedOutputId, "output-new");
      assert.deepEqual(prompts, [
        "key",
        "lyrics",
        "lyrics",
        "lyrics",
        "lyrics",
        "key",
      ]);
      assert.deepEqual(errors, Array(3).fill("Enter y for yes or n for no."));
    });
  }
}

for (const [arguments_, expected] of [
  [[], undefined],
  [
    ["--capture-bridge", "evidence"],
    { directory: "/worktree/evidence", budgetBytes: 104857600 },
  ],
  [
    ["--capture-budget-mib", "8", "--capture-bridge", "/evidence"],
    { directory: "/evidence", budgetBytes: 8388608 },
  ],
] as const) {
  test(`Bridge Diagnostic Capture launch options: ${JSON.stringify(arguments_)}`, async () => {
    let launched: unknown;
    const result = await runRoonScapeCommand(
      [...arguments_],
      commandDependencies({
        currentDirectory: "/worktree",
        loadConfiguration: () => ({
          trackedOutputId: "speaker",
          trackedOutputName: "Speaker",
          lyricsEnabled: false,
        }),
        openRuntime: async () => ({
          socketPath: "/runtime/socket",
          cleanup: async () => undefined,
        }),
        launchBridge: (options) => {
          launched = options;
          return pendingChild(() => undefined);
        },
        launchRenderer: () => completedChild({ exitCode: 0, signal: null }),
      }),
    );
    assert.equal(result, 0);
    assert.deepEqual(
      (launched as { diagnosticCapture?: unknown }).diagnosticCapture,
      expected,
    );
  });
}

for (const arguments_ of [
  ["--capture-bridge"],
  ["--capture-bridge", ""],
  ["--capture-bridge", "--setup"],
  ["--capture-budget-mib", "8"],
  ["--capture-bridge", "/evidence", "--capture-budget-mib", "0"],
  ["--capture-bridge", "/evidence", "--capture-budget-mib", "NaN"],
  ["--capture-bridge", "/evidence", "--capture-budget-mib", "1.5"],
  [
    "--capture-bridge",
    "/evidence",
    "--capture-budget-mib",
    "99999999999999999",
  ],
  ["--capture-bridge", "/a", "--capture-bridge", "/b"],
  ["--setup", "--capture-bridge", "/evidence"],
]) {
  test(`rejects invalid capture launch: ${JSON.stringify(arguments_)}`, async () => {
    assert.equal(
      await runRoonScapeCommand(arguments_, commandDependencies()),
      2,
    );
  });
}
