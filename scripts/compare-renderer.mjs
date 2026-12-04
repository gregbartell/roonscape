import path from "node:path";
import { pathToFileURL } from "node:url";
import { coverage, profiles } from "./renderer-comparison-workloads.mjs";

export const compareUsage =
  "Usage: npm run compare:renderer -- --baseline SOURCE --candidate SOURCE [OPTIONS]\n" +
  "Sources: ref:REVISION | worktree:PATH | build:PATH\n" +
  `Profiles: ${Object.keys(profiles).join(", ")} (default: default)\n` +
  `Workloads: ${coverage.join(", ")}\n` +
  "Options: --profile NAME --workloads LIST --output DIR --resolution WIDTHxHEIGHT --repeats 1..20 --warmup-seconds 0.1..60 --measurement-seconds 0.2..300\n";

export function options(arguments_) {
  const values = {};
  for (let index = 0; index < arguments_.length; index += 2) {
    const key = arguments_[index];
    if (
      ![
        "--baseline",
        "--candidate",
        "--profile",
        "--workloads",
        "--output",
        "--resolution",
        "--repeats",
        "--warmup-seconds",
        "--measurement-seconds",
      ].includes(key)
    )
      throw new Error(`unknown option: ${key}`);
    const value = arguments_[index + 1];
    if (!value || value.startsWith("--") || values[key])
      throw new Error(`missing or duplicate value: ${key}`);
    values[key] = value;
  }
  if (!values["--baseline"] || !values["--candidate"])
    throw new Error(
      "--baseline and --candidate are required (ref:REVISION, worktree:PATH, or build:PATH)",
    );
  const profile = values["--profile"] ?? "default";
  if (!["default", "thorough", "smoke"].includes(profile))
    throw new Error("unknown profile");
  const resolution = values["--resolution"] ?? "1280x720";
  if (!/^\d+x\d+$/.test(resolution)) throw new Error("invalid resolution");
  const [width, height] = resolution.split("x").map(Number);
  if (width < 1280 || height < 720 || width <= height || width > 8192)
    throw new Error(
      "resolution must be landscape, at least 1280x720, at most 8192 wide",
    );
  const overrides = {};
  for (const [flag, key, min, max, multiplier] of [
    ["--repeats", "repeats", 1, 20, 1],
    ["--warmup-seconds", "warmupMs", 0.1, 60, 1000],
    ["--measurement-seconds", "measurementMs", 0.2, 300, 1000],
  ]) {
    if (values[flag] === undefined) continue;
    const value = Number(values[flag]);
    if (
      !Number.isFinite(value) ||
      value < min ||
      value > max ||
      (key === "repeats" && !Number.isInteger(value))
    )
      throw new Error(`invalid ${flag}`);
    overrides[key] = value * multiplier;
  }
  return {
    overrides,
    baseline: values["--baseline"],
    candidate: values["--candidate"],
    profile,
    workloads: values["--workloads"]?.split(","),
    output: values["--output"] ? path.resolve(values["--output"]) : undefined,
    width,
    height,
  };
}
if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(process.argv[1]).href
) {
  const args = process.argv.slice(2);
  if (args.length === 1 && args[0] === "--help") {
    process.stdout.write(compareUsage);
  } else {
    let selected;
    try {
      selected = options(args);
    } catch (error) {
      console.error(error.message);
      process.exitCode = 2;
    }
    if (selected) {
      const { compare } = await import("./renderer-comparison.mjs");
      process.exitCode = await compare(selected);
    }
  }
}
