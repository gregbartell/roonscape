import {
  FileAuthorizationStore,
  authorizationFilePath,
} from "./authorization-store.js";
import { runConfigurationCommand } from "./configuration-command.js";
import {
  FileConfigurationStore,
  configurationFilePath,
} from "./configuration.js";
import { discoverTrackedOutputs } from "./tracked-output-discovery.js";
import { createSupportedRoonServices } from "./roon-services.js";

const authorizationStore = new FileAuthorizationStore(authorizationFilePath());
const configurationStore = new FileConfigurationStore(configurationFilePath());

try {
  process.exitCode = await runConfigurationCommand(process.argv.slice(2), {
    configurationStore,
    discoverTrackedOutputs: () =>
      discoverTrackedOutputs({
        authorizationStore,
        createRoonServices: createSupportedRoonServices,
      }),
    writeLine: (line) => process.stdout.write(`${line}\n`),
  });
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  process.stderr.write(`RoonScape configuration: ${message}\n`);
  process.exitCode = 1;
}
