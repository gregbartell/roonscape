import { mkdirSync, mkdtempSync } from "node:fs";
import { mkdir, mkdtemp } from "node:fs/promises";
import path from "node:path";

export const defaultScratchRoot = "/var/tmp/roonscape";

export function scratchRoot(environment = process.env) {
  const configured = environment.ROONSCAPE_SCRATCH_DIR?.trim();
  return configured ? path.resolve(configured) : defaultScratchRoot;
}

export async function ensureScratchRoot(environment = process.env) {
  const root = scratchRoot(environment);
  await mkdir(root, { recursive: true });
  return root;
}

export async function createScratchDirectory(
  prefix = "task.",
  environment = process.env,
) {
  const root = await ensureScratchRoot(environment);
  return mkdtemp(path.join(root, prefix));
}

export function createScratchDirectorySync(
  prefix = "task.",
  environment = process.env,
) {
  const root = scratchRoot(environment);
  mkdirSync(root, { recursive: true });
  return mkdtempSync(path.join(root, prefix));
}
