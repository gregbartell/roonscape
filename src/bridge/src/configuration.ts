import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";

import { Ajv2020 } from "ajv/dist/2020.js";

import { isMissingFile, writePrivateJsonFile } from "./private-json-file.js";
import { repositoryRoot } from "./repository-root.js";

export interface Configuration {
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
  pixelShiftCadenceSeconds: 20,
  layoutFlipDwellSeconds: 900,
  darkPaletteOnly: false,
};

export interface ConfigurationStore {
  load(): Configuration | null;
  save(configuration: Configuration): void;
}

const configurationValidator = new Ajv2020({
  allErrors: true,
}).compile<Configuration>(
  JSON.parse(
    readFileSync(
      path.resolve(
        repositoryRoot,
        "src/shared/schema/configuration.schema.json",
      ),
      "utf8",
    ),
  ) as object,
);

export class FileConfigurationStore implements ConfigurationStore {
  readonly #configurationFile: string;

  constructor(configurationFile: string) {
    this.#configurationFile = configurationFile;
  }

  load(): Configuration | null {
    try {
      const candidate: unknown = JSON.parse(
        readFileSync(this.#configurationFile, "utf8"),
      );
      return isConfiguration(candidate) ? candidate : null;
    } catch (error) {
      if (isMissingFile(error) || error instanceof SyntaxError) {
        return null;
      }

      throw error;
    }
  }

  save(configuration: Configuration): void {
    if (!isConfiguration(configuration)) {
      throw new Error("Configuration is invalid");
    }
    writePrivateJsonFile(
      this.#configurationFile,
      configuration,
      "Could not persist Configuration",
    );
  }
}

export function configurationFilePath(
  environment: NodeJS.ProcessEnv = process.env,
): string {
  const configRoot =
    environment.XDG_CONFIG_HOME ?? path.join(homedir(), ".config");
  return path.join(configRoot, "roonscape", "display.json");
}

export function isConfiguration(
  candidate: unknown,
): candidate is Configuration {
  return configurationValidator(candidate);
}
