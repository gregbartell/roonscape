import path from "node:path";
import { fileURLToPath } from "node:url";
import { runVerification } from "./verification-runner.mjs";

async function main() {
  const options = process.argv.slice(2);
  if (options.includes("--help")) {
    console.log(
      "Usage: npm run verify -- [--design]\nAlways runs repository checks; --design also runs the design suite.",
    );
    return;
  }
  if (options.some((option) => option !== "--design"))
    throw new Error("Unknown verification option; use --help");
  const commands = [{ command: "npm", arguments: ["run", "check"] }];
  if (options.includes("--design"))
    commands.push({ command: "npm", arguments: ["run", "test:design"] });
  process.exitCode = await runVerification({
    root: path.resolve(fileURLToPath(new URL("..", import.meta.url))),
    commands,
    designRequested: options.includes("--design"),
  });
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
