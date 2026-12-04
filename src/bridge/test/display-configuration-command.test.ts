import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";

import {
  runDisplayConfigurationCommand,
  type DiscoverableTrackedOutput,
} from "../src/display-configuration-command.js";
import {
  FileDisplayConfigurationStore,
  type DisplayConfiguration,
  type DisplayConfigurationStore,
} from "../src/display-configuration.js";
import { withTaskDirectory } from "./support.js";

test("lists discoverable Tracked Outputs with the IDs needed for host selection", async () => {
  const lines: string[] = [];
  const outputs: DiscoverableTrackedOutput[] = [
    {
      trackedOutputId: "output-speaker-system",
      trackedOutputName: "Speaker System",
      trackedZoneName: "Living Room",
    },
    {
      trackedOutputId: "output-kitchen",
      trackedOutputName: "Kitchen Speaker",
      trackedZoneName: "Kitchen",
    },
  ];

  const exitCode = await runDisplayConfigurationCommand(["list"], {
    configurationStore: unusedConfigurationStore(),
    discoverTrackedOutputs: async () => outputs,
    writeLine: (line) => lines.push(line),
  });

  assert.equal(exitCode, 0);
  assert.deepEqual(lines, [
    "TRACKED OUTPUT ID\tTRACKED OUTPUT\tTRACKED ZONE",
    "output-speaker-system\tSpeaker System\tLiving Room",
    "output-kitchen\tKitchen Speaker\tKitchen",
  ]);
});

test("saves the selected Tracked Output name without changing Roon", async () => {
  let saved: DisplayConfiguration | undefined;
  const lines: string[] = [];
  const configurationStore: DisplayConfigurationStore = {
    load: () => null,
    save: (configuration) => {
      saved = configuration;
    },
  };

  const exitCode = await runDisplayConfigurationCommand(
    ["select", "output-speaker-system"],
    {
      configurationStore,
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          trackedZoneName: "Living Room",
        },
      ],
      writeLine: (line) => lines.push(line),
    },
  );

  assert.equal(exitCode, 0);
  assert.deepEqual(saved, {
    trackedOutputId: "output-speaker-system",
    trackedOutputName: "Speaker System",
    lyricsEnabled: true,
  });
  assert.deepEqual(lines, ["Selected Tracked Output: output-speaker-system"]);
});

test("preserves lyrics choice and OLED protection settings when changing the Tracked Output", async () => {
  const oledProtection = {
    inactivityGracePeriodSeconds: 240,
    inactivityDimmedOpacity: 0.3,
    pixelShiftCadenceSeconds: 45,
    layoutFlipDwellSeconds: 1200,
    darkPaletteOnly: true,
  };
  let saved: DisplayConfiguration | undefined;

  const exitCode = await runDisplayConfigurationCommand(
    ["select", "output-library"],
    {
      configurationStore: {
        load: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: false,
          oledProtection,
        }),
        save: (configuration) => {
          saved = configuration;
        },
      },
      discoverTrackedOutputs: async () => [
        {
          trackedOutputId: "output-library",
          trackedOutputName: "Library Speaker",
          trackedZoneName: "Library",
        },
      ],
      writeLine: () => {},
    },
  );

  assert.equal(exitCode, 0);
  assert.deepEqual(saved, {
    trackedOutputId: "output-library",
    trackedOutputName: "Library Speaker",
    lyricsEnabled: false,
    oledProtection,
  });
});

test("rejects an unresolved Tracked Output without replacing Display Configuration", async () => {
  let saved = false;
  const lines: string[] = [];

  const exitCode = await runDisplayConfigurationCommand(
    ["select", "output-unavailable"],
    {
      configurationStore: {
        load: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
        save: () => {
          saved = true;
        },
      },
      discoverTrackedOutputs: async () => [],
      writeLine: (line) => lines.push(line),
    },
  );

  assert.equal(exitCode, 1);
  assert.equal(saved, false);
  assert.deepEqual(lines, ["Tracked Output not found: output-unavailable"]);
});

test("configures all OLED protection settings without changing other choices", async () => {
  let saved: DisplayConfiguration | undefined;
  const lines: string[] = [];

  const exitCode = await runDisplayConfigurationCommand(
    ["oled-protection", "240", "0.3", "45", "off", "true"],
    {
      configurationStore: {
        load: () => ({
          trackedOutputId: "output-speaker-system",
          trackedOutputName: "Speaker System",
          lyricsEnabled: false,
        }),
        save: (configuration) => {
          saved = configuration;
        },
      },
      discoverTrackedOutputs: async () => [],
      writeLine: (line) => lines.push(line),
    },
  );

  assert.equal(exitCode, 0);
  assert.deepEqual(saved, {
    trackedOutputId: "output-speaker-system",
    trackedOutputName: "Speaker System",
    lyricsEnabled: false,
    oledProtection: {
      inactivityGracePeriodSeconds: 240,
      inactivityDimmedOpacity: 0.3,
      pixelShiftCadenceSeconds: 45,
      layoutFlipDwellSeconds: null,
      darkPaletteOnly: true,
    },
  });
  assert.deepEqual(lines, [
    "OLED protection: dim after 240s, dimmed opacity 0.3, pixel shift every 45s, layout mirroring off, dark palette only true",
  ]);
});

test("inspects effective OLED protection defaults without a saved block or file", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationStore = new FileDisplayConfigurationStore(
      path.join(taskDirectory, "display.json"),
    );
    const args = ["oled-protection"];
    const lines: string[] = [];
    const dependencies = {
      configurationStore,
      discoverTrackedOutputs: async () => [],
      writeLine: (line: string) => lines.push(line),
    };
    const summary =
      "OLED protection: dim after 300s, dimmed opacity 0.35, pixel shift every 60s, layout mirroring dwell 900s, dark palette only false";

    assert.equal(await runDisplayConfigurationCommand(args, dependencies), 0);
    assert.deepEqual(lines, [summary]);
    assert.equal(configurationStore.load(), null);

    configurationStore.save({
      trackedOutputId: "output-speaker-system",
      trackedOutputName: "Speaker System",
      lyricsEnabled: false,
    });
    assert.equal(await runDisplayConfigurationCommand(args, dependencies), 0);
    assert.deepEqual(lines, [summary, summary]);
  });
});

test("rejects invalid OLED protection arguments without rewriting Display Configuration", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "display.json");
    const configurationStore = new FileDisplayConfigurationStore(
      configurationFile,
    );
    configurationStore.save({
      trackedOutputId: "output-speaker-system",
      trackedOutputName: "Speaker System",
      lyricsEnabled: false,
    });
    const original = await readFile(configurationFile, "utf8");

    for (const operands of [
      ["240", "0.3", "45"],
      ["0", "0.3", "45", "1200", "false"],
      ["240", "Infinity", "45", "1200", "false"],
      ["240", "0.3", "1.5", "1200", "false"],
      ["240", "0.3", "45", "0", "false"],
      ["240", "0.3", "45", "1200", "maybe"],
    ]) {
      const lines: string[] = [];
      assert.equal(
        await runDisplayConfigurationCommand(["oled-protection", ...operands], {
          configurationStore,
          discoverTrackedOutputs: async () => [],
          writeLine: (line) => lines.push(line),
        }),
        2,
      );
      assert.match(lines.join("\n"), /positive whole seconds|true or false/);
      assert.equal(await readFile(configurationFile, "utf8"), original);
    }
  });
});

function unusedConfigurationStore(): DisplayConfigurationStore {
  return {
    load: () => null,
    save: () => {
      throw new Error("list must not change Display Configuration");
    },
  };
}
