// Lets Cargo recognize restored target/ outputs in a fresh CI checkout. Cargo
// compares modification times, and a checkout gives every file a new one.
//
//   key      print a hash of every tracked file that can affect target/
//   record   after a build, store content hashes and times in target/
//   restore  put back the recorded time of each file that has not changed
//
// A file keeps its new checkout time, and so rebuilds what depends on it,
// unless its content matches the record. Times come from the run that built
// the outputs, never from a constant: a restored target/ can hold units that an
// earlier run built from other sources, and those must stay out of date.
//
// Cargo only watches files that a build already read. A new path can change a
// build without touching any of them (clippy.toml, .cargo/config.toml, a header
// that shadows another), so any added, deleted, renamed or retyped input
// restores nothing. Neither does a change outside ordinary sources.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  appendFileSync,
  existsSync,
  lstatSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  renameSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const manifestPath = "target/renderer-sources.json";
const manifestVersion = 1;

// Tracked files that no Cargo build reads. Anything not listed is an input.
const unrelated =
  /^(?:\.agents|\.github|docs|scripts|src\/bridge|src\/launcher)\/|^(?:[^/]+\.md|LICENSE|\.editorconfig|\.gitignore|\.node-version|eslint\.config\.js|package(?:-lock)?\.json)$/;

// An edit to one of these is seen by every unit that read it. Edits to other
// inputs, such as manifests and build.rs, rebuild everything.
const ordinarySource =
  /^src\/(?:renderer\/(?:src|tests|examples|native|assets)|shared)\//;

const sha256 = (data) => createHash("sha256").update(data).digest("hex");

function trackedInputs(root) {
  const result = spawnSync("git", ["ls-files", "-z", "--stage"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(result.stderr);
  return result.stdout
    .split("\0")
    .filter(Boolean)
    .map((entry) => {
      const tab = entry.indexOf("\t");
      const [mode, object] = entry.slice(0, tab).split(" ");
      return { file: entry.slice(tab + 1), mode, object };
    })
    .filter(({ file }) => !unrelated.test(file));
}

// Every directory above an input, because rerun-if-changed on a directory
// compares the times of the directories inside it as well.
function parentDirectories(files) {
  const directories = new Set();
  for (const file of files)
    for (
      let directory = path.dirname(file);
      directory !== ".";
      directory = path.dirname(directory)
    )
      directories.add(directory);
  return [...directories].sort();
}

function describe(root, { file, mode }) {
  const absolute = path.join(root, file);
  const status = lstatSync(absolute);
  const content = status.isSymbolicLink()
    ? readlinkSync(absolute)
    : readFileSync(absolute);
  return { mode, hash: sha256(content), mtimeMs: status.mtimeMs };
}

export function inputKey(root) {
  return sha256(
    trackedInputs(root)
      .map(({ file, mode, object }) => `${mode} ${object} ${file}\0`)
      .join(""),
  );
}

// Identifies the outputs that a record describes. Cargo writes to this
// directory whenever it builds a unit.
function outputIdentity(root) {
  const target = path.join(root, "target");
  const entries = [];
  for (const profile of readdirSync(target).sort()) {
    const directory = path.join(target, profile, ".fingerprint");
    if (!existsSync(directory)) continue;
    for (const name of readdirSync(directory, { recursive: true }).sort()) {
      const status = lstatSync(path.join(directory, name), { bigint: true });
      if (status.isFile())
        entries.push(`${profile}/${name} ${status.size} ${status.mtimeNs}`);
    }
  }
  return sha256(entries.join("\n"));
}

export function record(root) {
  const inputs = trackedInputs(root);
  const files = Object.fromEntries(
    inputs.map((input) => [input.file, describe(root, input)]),
  );
  const directories = Object.fromEntries(
    parentDirectories(Object.keys(files)).map((directory) => [
      directory,
      lstatSync(path.join(root, directory)).mtimeMs,
    ]),
  );
  const body = JSON.stringify({
    version: manifestVersion,
    outputs: outputIdentity(root),
    files,
    directories,
  });
  const manifest = path.join(root, manifestPath);
  writeFileSync(`${manifest}.new`, `${sha256(body)}\n${body}`);
  renameSync(`${manifest}.new`, manifest);
  return inputs.length;
}

function readManifest(root) {
  const text = readFileSync(path.join(root, manifestPath), "utf8");
  const newline = text.indexOf("\n");
  const body = text.slice(newline + 1);
  if (text.slice(0, newline) !== sha256(body))
    throw new Error("the record is damaged");
  const manifest = JSON.parse(body);
  if (manifest.version !== manifestVersion)
    throw new Error("the record has another version");
  if (manifest.outputs !== outputIdentity(root))
    throw new Error("the record describes other outputs");
  return manifest;
}

export function restore(root) {
  let manifest;
  try {
    manifest = readManifest(root);
  } catch (error) {
    return { restored: 0, changed: [], reason: error.message };
  } finally {
    // Only a completed run may describe the outputs it leaves behind.
    rmSync(path.join(root, manifestPath), { force: true });
  }
  const current = new Map(
    trackedInputs(root).map((input) => [input.file, describe(root, input)]),
  );
  const recorded = new Map(Object.entries(manifest.files));
  const nothing = (reason, changed) => ({ restored: 0, changed, reason });

  const moved = [
    ...[...current.keys()].filter((file) => !recorded.has(file)),
    ...[...recorded.keys()].filter((file) => !current.has(file)),
    ...[...current].flatMap(([file, { mode }]) =>
      recorded.has(file) && recorded.get(file).mode !== mode ? [file] : [],
    ),
  ];
  if (moved.length)
    return nothing("inputs were added, deleted or renamed", moved);
  const changed = [...current]
    .filter(([file, { hash }]) => recorded.get(file).hash !== hash)
    .map(([file]) => file);
  const structural = changed.filter((file) => !ordinarySource.test(file));
  if (structural.length) return nothing("build settings changed", structural);

  // A time at or after this checkout would hide edits made since.
  const now = Date.now();
  const times = [...recorded.values()].map(({ mtimeMs }) => mtimeMs);
  times.push(...Object.values(manifest.directories));
  if (!times.every((time) => Number.isFinite(time) && time > 0 && time < now))
    return nothing("the record has impossible times", []);

  let restored = 0;
  const setTime = (name, mtimeMs) =>
    // Rounded up, so a file never looks older than it was.
    utimesSync(path.join(root, name), now / 1000, Math.ceil(mtimeMs) / 1000);
  for (const [file, { mode }] of current) {
    // Cargo reads through links, whose targets are inputs of their own.
    if (changed.includes(file) || mode === "120000") continue;
    setTime(file, recorded.get(file).mtimeMs);
    restored += 1;
  }
  for (const directory of parentDirectories([...current.keys()]))
    setTime(directory, manifest.directories[directory]);
  return { restored, changed, reason: "" };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const command = process.argv[2];
  if (command === "key") {
    const key = inputKey(root);
    console.log(key);
    if (process.env.GITHUB_OUTPUT)
      appendFileSync(process.env.GITHUB_OUTPUT, `key=${key}\n`);
  } else if (command === "record") {
    console.log(`Recorded ${record(root)} Renderer build inputs`);
  } else if (command === "restore") {
    const { restored, changed, reason } = restore(root);
    console.log(
      `Restored the times of ${restored} Renderer build inputs${reason && `: ${reason}`}`,
    );
    for (const file of changed) console.log(`  changed: ${file}`);
  } else {
    throw new Error("Usage: renderer-build-freshness.mjs key|record|restore");
  }
}
