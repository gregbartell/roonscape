import assert from "node:assert/strict";
import { stat, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import test from "node:test";

import {
  FileDisplayConfigurationStore,
  displayConfigurationFilePath,
} from "../src/display-configuration.js";
import { withTaskDirectory } from "./support.js";

const repositoryRoot = fileURLToPath(new URL("../../../../", import.meta.url));

test("persists Display Configuration in a private dedicated file", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configDirectory = path.join(taskDirectory, "config");
    const configurationFile = path.join(configDirectory, "display.json");
    const store = new FileDisplayConfigurationStore(configurationFile);
    const configuration = {
      trackedOutputId: "output-speaker-system",
      trackedOutputName: "Speaker System",
      lyricsEnabled: true,
    };

    assert.equal(store.load(), null);
    store.save(configuration);

    assert.deepEqual(
      {
        configuration: store.load(),
        directoryMode: (await stat(configDirectory)).mode & 0o777,
        fileMode: (await stat(configurationFile)).mode & 0o777,
      },
      {
        configuration,
        directoryMode: 0o700,
        fileMode: 0o600,
      },
    );
  });
});

test("loads Display Configuration with OLED protection omitted", async () => {
  const store = new FileDisplayConfigurationStore(
    path.join(
      repositoryRoot,
      "src/shared/fixtures/display-configuration-default-oled-protection.json",
    ),
  );

  assert.deepEqual(store.load(), {
    trackedOutputId: "output-speaker-system",
    trackedOutputName: "Speaker System",
    lyricsEnabled: true,
  });
});

test("persists all OLED protection settings with layout mirroring disabled", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const store = new FileDisplayConfigurationStore(
      path.join(taskDirectory, "display.json"),
    );
    const configuration = {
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
    };

    store.save(configuration);
    assert.deepEqual(store.load(), configuration);
  });
});

test("rejects invalid Display Configuration before creating a file", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "display.json");
    const store = new FileDisplayConfigurationStore(configurationFile);

    assert.throws(
      () =>
        store.save({
          trackedOutputId: "",
          trackedOutputName: "Speaker System",
          lyricsEnabled: true,
        }),
      /Display Configuration is invalid/,
    );
    assert.equal(store.load(), null);
  });
});

test("loads all OLED settings from the shared Display Configuration fixture", () => {
  const store = new FileDisplayConfigurationStore(
    path.join(
      repositoryRoot,
      "src/shared/fixtures/display-configuration-oled-protection.json",
    ),
  );

  assert.deepEqual(store.load(), {
    trackedOutputId: "output-speaker-system",
    trackedOutputName: "Speaker System",
    lyricsEnabled: true,
    oledProtection: {
      inactivityGracePeriodSeconds: 240,
      inactivityDimmedOpacity: 0.3,
      pixelShiftCadenceSeconds: 45,
      layoutFlipDwellSeconds: 1200,
      darkPaletteOnly: true,
    },
  });
});

test("uses a Display Configuration path separate from Roon authorization", () => {
  assert.equal(
    displayConfigurationFilePath({
      HOME: "/home/owner",
      XDG_CONFIG_HOME: "/var/config",
      XDG_STATE_HOME: "/var/state",
    }),
    "/var/config/roonscape/display.json",
  );
});

test("treats malformed or invalid Display Configuration as unavailable", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "display.json");
    const store = new FileDisplayConfigurationStore(configurationFile);

    for (const contents of [
      "not JSON",
      JSON.stringify({
        trackedOutputId: "",
        trackedOutputName: "Speaker System",
        lyricsEnabled: true,
      }),
    ]) {
      await writeFile(configurationFile, contents);
      assert.equal(store.load(), null);
    }
  });
});

test("rejects unknown OLED settings and invalid values before replacing a saved file", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "display.json");
    const store = new FileDisplayConfigurationStore(configurationFile);
    const configuration = {
      trackedOutputId: "output-speaker-system",
      trackedOutputName: "Speaker System",
      lyricsEnabled: false,
      oledProtection: {
        inactivityGracePeriodSeconds: 240,
        inactivityDimmedOpacity: 0.3,
        pixelShiftCadenceSeconds: 45,
        layoutFlipDwellSeconds: 1200,
        darkPaletteOnly: true,
      },
    };
    store.save(configuration);

    for (const overrides of [
      { inactivityGracePeriodSeconds: 0 },
      { inactivityGracePeriodSeconds: Number.MAX_SAFE_INTEGER + 1 },
      { inactivityDimmedOpacity: 0 },
      { inactivityDimmedOpacity: 1 },
      { inactivityDimmedOpacity: Number.NaN },
      { inactivityDimmedOpacity: Number.POSITIVE_INFINITY },
      { pixelShiftCadenceSeconds: -1 },
      { pixelShiftCadenceSeconds: 1.5 },
      { layoutFlipDwellSeconds: 0 },
      { layoutFlipDwellSeconds: 1.5 },
      { darkPaletteOnly: 1 },
      { unknownSetting: true },
    ]) {
      const invalid = {
        ...configuration,
        oledProtection: { ...configuration.oledProtection, ...overrides },
      };
      assert.throws(
        () => store.save(invalid as typeof configuration),
        /Display Configuration is invalid/,
        JSON.stringify(overrides),
      );
      assert.deepEqual(store.load(), configuration);
    }

    await writeFile(
      configurationFile,
      JSON.stringify({
        ...configuration,
        oledProtection: { darkPaletteOnly: true },
      }),
    );
    assert.equal(store.load(), null);

    await writeFile(
      configurationFile,
      JSON.stringify({
        ...configuration,
        unknownSetting: true,
      }),
    );
    assert.equal(store.load(), null);
  });
});

test("requires an explicit boolean lyrics preference", async () => {
  await withTaskDirectory(async (taskDirectory) => {
    const configurationFile = path.join(taskDirectory, "display.json");
    const store = new FileDisplayConfigurationStore(configurationFile);
    for (const lyricsEnabled of [undefined, null, "true", 1, true, false]) {
      const configuration = {
        trackedOutputId: "output-speaker-system",
        trackedOutputName: "Speaker System",
        lyricsEnabled,
      };
      await writeFile(configurationFile, JSON.stringify(configuration));
      assert.deepEqual(
        store.load(),
        typeof lyricsEnabled === "boolean" ? configuration : null,
      );
    }
  });
});
