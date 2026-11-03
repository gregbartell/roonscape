import path from "node:path";
import { fileURLToPath } from "node:url";
import { runVerification } from "./verification-runner.mjs";

async function main() {
  const [command, ...arguments_] = process.argv.slice(2);
  if (command === "--help") {
    console.log(
      "Usage: npm run test:native -- COMMAND [ARGUMENTS...]\nRun one command in a private native session in a prepared worktree.",
    );
    return;
  }
  if (command === undefined || command.startsWith("-"))
    throw new Error("A command is required; use --help");
  process.exitCode = await runVerification({
    root: path.resolve(fileURLToPath(new URL("..", import.meta.url))),
    commands: [{ command, arguments: arguments_ }],
  });
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
