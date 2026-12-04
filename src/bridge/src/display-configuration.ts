import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";

import { Ajv2020 } from "ajv/dist/2020.js";

import { isMissingFile, writePrivateJsonFile } from "./private-json-file.js";
import { repositoryRoot } from "./repository-root.js";

export interface DisplayConfiguration {
  trackedOutputId: string;
  trackedOutputName: string;
  lyricsEnabled: boolean;
  oledProtection?: OledProtectionConfiguration;
}

export interface OledProtectionConfiguration {
  inactivityGracePeriodSeconds: number;
  inactivityDimmedOpacity: number;
  pixelShiftCadenceSeconds: number;
  layoutFlipDwellSeconds: number | null;
  darkPaletteOnly: boolean;
}

export const defaultOledProtection: Readonly<OledProtectionConfiguration> = {
  inactivityGracePeriodSeconds: 300,
  inactivityDimmedOpacity: 0.35,
  pixelShiftCadenceSeconds: 60,
  layoutFlipDwellSeconds: 900,
  darkPaletteOnly: false,
};

export interface DisplayConfigurationStore {
  load(): DisplayConfiguration | null;
  save(configuration: DisplayConfiguration): void;
}

const displayConfigurationValidator = new Ajv2020({
  allErrors: true,
}).compile<DisplayConfiguration>(
  JSON.parse(
    readFileSync(
      path.resolve(
        repositoryRoot,
        "src/shared/schema/display-configuration.schema.json",
      ),
      "utf8",
    ),
  ) as object,
);

export class FileDisplayConfigurationStore implements DisplayConfigurationStore {
  readonly #configurationFile: string;

  constructor(configurationFile: string) {
    this.#configurationFile = configurationFile;
  }

  load(): DisplayConfiguration | null {
    try {
      const candidate: unknown = JSON.parse(
        readFileSync(this.#configurationFile, "utf8"),
      );
      return isDisplayConfiguration(candidate) ? candidate : null;
    } catch (error) {
      if (isMissingFile(error) || error instanceof SyntaxError) {
        return null;
      }

      throw error;
    }
  }

  save(configuration: DisplayConfiguration): void {
    if (!isDisplayConfiguration(configuration)) {
      throw new Error("Display Configuration is invalid");
    }
    writePrivateJsonFile(
      this.#configurationFile,
      configuration,
      "Could not persist Display Configuration",
    );
  }
}

export function displayConfigurationFilePath(
  environment: NodeJS.ProcessEnv = process.env,
): string {
  const configRoot =
    environment.XDG_CONFIG_HOME ?? path.join(homedir(), ".config");
  return path.join(configRoot, "roonscape", "display.json");
}

export function isDisplayConfiguration(
  candidate: unknown,
): candidate is DisplayConfiguration {
  return displayConfigurationValidator(candidate);
}
