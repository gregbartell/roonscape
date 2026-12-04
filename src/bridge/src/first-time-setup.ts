import type { DiscoverableTrackedOutput } from "./display-configuration-command.js";
import {
  defaultOledProtection,
  type DisplayConfiguration,
  type OledProtectionConfiguration,
} from "./display-configuration.js";
import type { RoonServerHost } from "./roon-server-host.js";

export type SetupKey = "up" | "down" | "enter" | "customize";

export interface SetupDependencies {
  authorizationFile(): string;
  configurationFileExists(configurationFile: string): boolean;
  discoverTrackedOutputs(
    authorizationFile: string,
    signal: AbortSignal,
    roonServerHost?: RoonServerHost,
  ): Promise<DiscoverableTrackedOutput[]>;
  readSetupKey(signal: AbortSignal): Promise<SetupKey>;
  readSetupValue(
    prompt: string,
    initialValue: string,
    signal: AbortSignal,
  ): Promise<string>;
  saveConfiguration(
    configurationFile: string,
    configuration: DisplayConfiguration,
  ): void;
  delay(milliseconds: number): Promise<void>;
  writeSetupLines(lines: readonly string[], replacePrevious: boolean): void;
  writeOutput(line: string): void;
  writeError(line: string): void;
}

export async function runSetup(
  configurationFile: string,
  dependencies: SetupDependencies,
  existingConfiguration: DisplayConfiguration | null,
  signal: AbortSignal,
  roonServerHost?: RoonServerHost,
): Promise<void> {
  if (
    existingConfiguration === null &&
    dependencies.configurationFileExists(configurationFile)
  ) {
    dependencies.writeError(
      `Display Configuration is invalid: ${configurationFile}`,
    );
    dependencies.writeOutput("Press Enter to repair it with setup.");
    await readAllowedSetupKey(dependencies, ["enter"], signal);
  }

  dependencies.writeOutput(
    existingConfiguration === null
      ? "RoonScape first-time setup"
      : "RoonScape setup",
  );
  dependencies.writeOutput(
    "Press Ctrl-C at any time to cancel without saving.",
  );
  dependencies.writeOutput(
    "In an official Roon client, open Settings → Extensions and enable RoonScape.",
  );
  dependencies.writeOutput("Waiting for Roon Authorization.");

  const outputs = await waitForTrackedOutputs(
    dependencies,
    signal,
    roonServerHost,
  );

  const selected = await chooseTrackedOutput(
    outputs,
    dependencies,
    signal,
    existingConfiguration?.trackedOutputId,
  );

  const lyricsEnabled = await readValidatedSetupValue(
    dependencies,
    "Show synchronized lyrics (y/n):",
    (existingConfiguration?.lyricsEnabled ?? true) ? "y" : "n",
    parseYesOrNo,
    "Enter y for yes or n for no.",
    signal,
  );

  const oledProtection =
    existingConfiguration?.oledProtection ?? defaultOledProtection;
  dependencies.writeOutput(
    existingConfiguration === null
      ? "OLED protection defaults:"
      : "OLED protection settings:",
  );
  dependencies.writeOutput(
    `  Dim after ${formatDuration(oledProtection.inactivityGracePeriodSeconds)}`,
  );
  dependencies.writeOutput(
    `  Use ${formatPercentage(oledProtection.inactivityDimmedOpacity)} percent dimmed opacity`,
  );
  dependencies.writeOutput(
    `  Pixel shift every ${formatDuration(oledProtection.pixelShiftCadenceSeconds)}`,
  );
  dependencies.writeOutput(
    oledProtection.layoutFlipDwellSeconds === null
      ? "  Layout mirroring: off"
      : `  Layout mirroring dwell: ${formatDuration(oledProtection.layoutFlipDwellSeconds)}`,
  );
  dependencies.writeOutput(
    `  Dark palette only: ${oledProtection.darkPaletteOnly ? "yes" : "no"}`,
  );
  dependencies.writeOutput(
    existingConfiguration === null
      ? "Press Enter to accept all defaults, or C to customize."
      : "Press Enter to keep these settings, or C to customize.",
  );
  const oledChoice = await readAllowedSetupKey(
    dependencies,
    ["enter", "customize"],
    signal,
  );
  dependencies.saveConfiguration(configurationFile, {
    trackedOutputId: selected.trackedOutputId,
    trackedOutputName: selected.trackedOutputName,
    lyricsEnabled,
    oledProtection:
      oledChoice === "customize"
        ? await customizeOledProtection(oledProtection, dependencies, signal)
        : oledProtection,
  });
  dependencies.writeOutput(`Display Configuration saved: ${configurationFile}`);
}

async function waitForTrackedOutputs(
  dependencies: SetupDependencies,
  signal: AbortSignal,
  roonServerHost?: RoonServerHost,
): Promise<DiscoverableTrackedOutput[]> {
  const discovery = dependencies
    .discoverTrackedOutputs(
      dependencies.authorizationFile(),
      signal,
      roonServerHost,
    )
    .catch((error: unknown) => {
      if (isAbortError(error)) {
        throw error;
      }
      throw new Error(
        `Roon discovery failed: ${error instanceof Error ? error.message : String(error)}. Rerun roonscape --setup to try again.`,
        { cause: error },
      );
    });
  const firstOutcome = await Promise.race([
    discovery.then((outputs) => ({ kind: "outputs" as const, outputs })),
    dependencies
      .delay(15_000)
      .then(() => ({ kind: "troubleshooting" as const })),
  ]);

  let outputs: DiscoverableTrackedOutput[];
  if (firstOutcome.kind === "outputs") {
    outputs = firstOutcome.outputs;
  } else {
    dependencies.writeOutput(
      "Still waiting. Confirm Roon is running, this host is on the same network, and RoonScape is enabled under Settings → Extensions.",
    );
    outputs = await discovery;
  }
  if (outputs.length === 0) {
    throw new Error(
      "No Tracked Outputs are available. Make an output available in Roon, then rerun roonscape --setup.",
    );
  }
  return outputs;
}

async function chooseTrackedOutput(
  outputs: DiscoverableTrackedOutput[],
  dependencies: SetupDependencies,
  signal: AbortSignal,
  trackedOutputId?: string,
): Promise<DiscoverableTrackedOutput> {
  const savedIndex = outputs.findIndex(
    (output) => output.trackedOutputId === trackedOutputId,
  );
  let selectedIndex = savedIndex < 0 ? 0 : savedIndex;
  const duplicateLabels = duplicateOutputLabels(outputs);
  let selectionRendered = false;

  while (true) {
    const lines = ["Choose the Tracked Output with ↑/↓ and Enter:"];
    for (const [index, output] of outputs.entries()) {
      const baseLabel = trackedOutputLabel(output);
      const label = duplicateLabels.has(baseLabel)
        ? `${baseLabel} (${output.trackedOutputId})`
        : baseLabel;
      lines.push(`${index === selectedIndex ? ">" : " "} ${label}`);
    }
    dependencies.writeSetupLines(lines, selectionRendered);
    selectionRendered = true;
    const key = await readAllowedSetupKey(
      dependencies,
      ["up", "down", "enter"],
      signal,
    );
    if (key === "enter") {
      const selected = outputs[selectedIndex];
      if (selected === undefined) {
        throw new Error("Tracked Output selection is unavailable");
      }
      return selected;
    }
    if (key === "up") {
      selectedIndex = (selectedIndex - 1 + outputs.length) % outputs.length;
    } else if (key === "down") {
      selectedIndex = (selectedIndex + 1) % outputs.length;
    }
  }
}

function duplicateOutputLabels(
  outputs: DiscoverableTrackedOutput[],
): ReadonlySet<string> {
  const counts = new Map<string, number>();
  for (const output of outputs) {
    const label = trackedOutputLabel(output);
    counts.set(label, (counts.get(label) ?? 0) + 1);
  }
  return new Set(
    [...counts.entries()]
      .filter(([, count]) => count > 1)
      .map(([label]) => label),
  );
}

function trackedOutputLabel(output: DiscoverableTrackedOutput): string {
  return `${output.trackedOutputName} — ${output.trackedZoneName}`;
}

function formatDuration(seconds: number): string {
  if (seconds % 60 !== 0) {
    return `${seconds} ${seconds === 1 ? "second" : "seconds"}`;
  }
  const minutes = seconds / 60;
  return `${minutes} ${minutes === 1 ? "minute" : "minutes"}`;
}

function formatPercentage(opacity: number): string {
  const percentage = opacity * 100;
  const rounded = Number(percentage.toPrecision(15));
  return String(rounded < 100 ? rounded : percentage);
}

async function customizeOledProtection(
  settings: OledProtectionConfiguration,
  dependencies: SetupDependencies,
  signal: AbortSignal,
): Promise<OledProtectionConfiguration> {
  const inactivityGracePeriodSeconds = await readValidatedSetupValue(
    dependencies,
    "Inactivity grace period in seconds:",
    String(settings.inactivityGracePeriodSeconds),
    parsePositiveWholeNumber,
    "Inactivity grace period must be a positive whole number of seconds.",
    signal,
  );

  const initialOpacity = formatPercentage(settings.inactivityDimmedOpacity);
  const inactivityDimmedOpacity = await readValidatedSetupValue(
    dependencies,
    "Dimmed opacity in percent:",
    initialOpacity,
    (value) =>
      value.trim() === initialOpacity
        ? settings.inactivityDimmedOpacity
        : parsePercentageAsOpacity(value),
    "Dimmed opacity must be greater than 0 and less than 100 percent.",
    signal,
  );

  const pixelShiftCadenceSeconds = await readValidatedSetupValue(
    dependencies,
    "Pixel-shift cadence in seconds:",
    String(settings.pixelShiftCadenceSeconds),
    parsePositiveWholeNumber,
    "Pixel-shift cadence must be a positive whole number of seconds.",
    signal,
  );

  const dwell = await readValidatedSetupValue(
    dependencies,
    "Layout mirroring dwell in seconds (or off):",
    String(settings.layoutFlipDwellSeconds ?? "off"),
    (value) =>
      value.trim().toLowerCase() === "off"
        ? "off"
        : parsePositiveWholeNumber(value),
    "Layout mirroring dwell must be a positive whole number of seconds or off.",
    signal,
  );

  const darkPaletteOnly = await readValidatedSetupValue(
    dependencies,
    "Dark palette only (y/n):",
    settings.darkPaletteOnly ? "y" : "n",
    parseYesOrNo,
    "Enter y for yes or n for no.",
    signal,
  );

  return {
    inactivityGracePeriodSeconds,
    inactivityDimmedOpacity,
    pixelShiftCadenceSeconds,
    layoutFlipDwellSeconds: dwell === "off" ? null : dwell,
    darkPaletteOnly,
  };
}

async function readValidatedSetupValue<T>(
  dependencies: SetupDependencies,
  prompt: string,
  initialValue: string,
  parse: (value: string) => T | null,
  validationMessage: string,
  signal: AbortSignal,
): Promise<T> {
  while (true) {
    const value = await dependencies.readSetupValue(
      prompt,
      initialValue,
      signal,
    );
    const parsed = parse(value);
    if (parsed !== null) {
      return parsed;
    }
    dependencies.writeError(validationMessage);
  }
}

function parseYesOrNo(value: string): boolean | null {
  const answer = value.trim().toLowerCase();
  if (answer === "y") return true;
  if (answer === "n") return false;
  return null;
}

function parsePercentageAsOpacity(value: string): number | null {
  const opacity = Number(value) / 100;
  return opacity > 0 && opacity < 1 ? opacity : null;
}

function parsePositiveWholeNumber(value: string): number | null {
  const parsed = Number(value);
  return value.trim() !== "" && Number.isSafeInteger(parsed) && parsed > 0
    ? parsed
    : null;
}

async function readAllowedSetupKey(
  dependencies: SetupDependencies,
  allowed: readonly SetupKey[],
  signal: AbortSignal,
): Promise<SetupKey> {
  while (true) {
    const key = await dependencies.readSetupKey(signal);
    if (allowed.includes(key)) {
      return key;
    }
  }
}

function isAbortError(error: unknown): boolean {
  return error instanceof Error && error.name === "AbortError";
}
