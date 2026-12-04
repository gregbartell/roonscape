import {
  defaultOledProtection,
  isDisplayConfiguration,
  type DisplayConfigurationStore,
  type OledProtectionConfiguration,
} from "./display-configuration.js";

export interface DiscoverableTrackedOutput {
  trackedOutputId: string;
  trackedOutputName: string;
  trackedZoneName: string;
}

interface DisplayConfigurationCommandDependencies {
  configurationStore: DisplayConfigurationStore;
  discoverTrackedOutputs(): Promise<DiscoverableTrackedOutput[]>;
  writeLine(line: string): void;
}

export async function runDisplayConfigurationCommand(
  arguments_: string[],
  dependencies: DisplayConfigurationCommandDependencies,
): Promise<number> {
  const [command, ...operands] = arguments_;

  if (command === "list" && operands.length === 0) {
    const outputs = await dependencies.discoverTrackedOutputs();
    dependencies.writeLine("TRACKED OUTPUT ID\tTRACKED OUTPUT\tTRACKED ZONE");
    for (const output of outputs) {
      dependencies.writeLine(
        `${output.trackedOutputId}\t${output.trackedOutputName}\t${output.trackedZoneName}`,
      );
    }
    return 0;
  }

  if (command === "select" && operands.length === 1 && operands[0]) {
    const trackedOutputId = operands[0];
    const trackedOutput = (await dependencies.discoverTrackedOutputs()).find(
      (output) => output.trackedOutputId === trackedOutputId,
    );
    if (trackedOutput === undefined) {
      dependencies.writeLine(`Tracked Output not found: ${trackedOutputId}`);
      return 1;
    }
    const existing = dependencies.configurationStore.load();
    dependencies.configurationStore.save({
      ...existing,
      trackedOutputId,
      trackedOutputName: trackedOutput.trackedOutputName,
      lyricsEnabled: existing?.lyricsEnabled ?? true,
    });
    dependencies.writeLine(`Selected Tracked Output: ${trackedOutputId}`);
    return 0;
  }

  if (command === "oled-protection") {
    return configureOledProtection(operands, dependencies);
  }

  dependencies.writeLine(
    "Usage: npm run configure -- list | select <tracked-output-id> | oled-protection [<grace-seconds> <dimmed-opacity> <pixel-shift-seconds> <layout-flip-dwell-seconds|off> <true|false>]",
  );
  return 2;
}

function configureOledProtection(
  operands: string[],
  { configurationStore, writeLine }: DisplayConfigurationCommandDependencies,
): number {
  const existing = configurationStore.load();
  if (operands.length === 0) {
    writeLine(
      describeOledProtection(existing?.oledProtection ?? defaultOledProtection),
    );
    return 0;
  }

  const [grace, opacity, cadence, dwell, darkOnly] = operands;
  if (operands.length !== 5 || (darkOnly !== "true" && darkOnly !== "false")) {
    writeLine(
      "OLED protection requires grace seconds, dimmed opacity, pixel-shift seconds, layout dwell seconds or off, and true or false for dark palette only.",
    );
    return 2;
  }
  if (existing === null) {
    writeLine(
      "Run setup or select a Tracked Output before configuring OLED protection.",
    );
    return 1;
  }
  const oledProtection = {
    inactivityGracePeriodSeconds: Number(grace),
    inactivityDimmedOpacity: Number(opacity),
    pixelShiftCadenceSeconds: Number(cadence),
    layoutFlipDwellSeconds: dwell === "off" ? null : Number(dwell),
    darkPaletteOnly: darkOnly === "true",
  };
  const configuration = { ...existing, oledProtection };
  if (!isDisplayConfiguration(configuration)) {
    writeLine(
      "Use positive whole seconds for grace, pixel-shift cadence, and layout dwell (or off), and a dimmed opacity greater than 0 and less than 1.",
    );
    return 2;
  }
  configurationStore.save(configuration);
  writeLine(describeOledProtection(oledProtection));
  return 0;
}

function describeOledProtection(settings: OledProtectionConfiguration): string {
  const mirroring =
    settings.layoutFlipDwellSeconds === null
      ? "off"
      : `dwell ${settings.layoutFlipDwellSeconds}s`;
  return `OLED protection: dim after ${settings.inactivityGracePeriodSeconds}s, dimmed opacity ${settings.inactivityDimmedOpacity}, pixel shift every ${settings.pixelShiftCadenceSeconds}s, layout mirroring ${mirroring}, dark palette only ${settings.darkPaletteOnly}`;
}
