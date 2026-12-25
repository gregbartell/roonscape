// Caches what `apt-get install` did to a runner, so a later job on the same
// runner image can replay it instead of installing again. The caller owns the
// cache key and the install itself; see
// .github/actions/setup-native-test-environment/action.yml.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  appendFileSync,
  createReadStream,
  lstatSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  rmdirSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const scannedRoots = ["usr", "etc", "var", "opt"];
// Merged-/usr aliases: dpkg lists these names, the scan sees them under usr.
const packageRoots = [...scannedRoots, "bin", "sbin", "lib", "lib64"];
// Runners keep large SDKs here, so scan only the top and capture nothing.
const shallowRoots = ["usr/local", "opt"];
const dpkgStatus = "var/lib/dpkg/status";
const archiveName = "tree.tar.zst";
const manifestName = "tree.json";
const checksumsName = "checksums.json";

// Belongs to one machine or to a running process. Never captured, even when a
// package owns it, so a restore cannot overwrite it.
const machineState = [
  "etc/.pwd.lock",
  "etc/cloud",
  "etc/fstab",
  "etc/hostname",
  "etc/hosts",
  "etc/machine-id",
  "etc/mtab",
  "etc/netplan",
  "etc/resolv.conf",
  "etc/ssh",
  "etc/ssl/private",
  "etc/sudoers",
  "etc/sudoers.d",
  "var/backups",
  "var/cache/apt",
  "var/cache/debconf/passwords.dat",
  "var/cache/debconf/passwords.dat-old",
  "var/lib/apt/daily_lock",
  "var/lib/apt/lists",
  "var/lib/apt/periodic",
  "var/lib/containerd",
  "var/lib/dbus",
  "var/lib/docker",
  "var/lib/dpkg/lock",
  "var/lib/dpkg/lock-frontend",
  "var/lib/dpkg/triggers/Lock",
  "var/lib/systemd/random-seed",
  "var/log",
  "var/tmp",
];

// Account databases mix package users with runner users and password hashes, so
// an install that changes one cannot be cached.
const accountDatabases =
  /^etc\/(?:passwd|group|shadow|gshadow|subuid|subgid)-?$/;

// Written by maintainer scripts and triggers, so no package owns them.
const generatedState = [
  "etc/X11/fonts",
  "etc/alternatives",
  "etc/fonts",
  "etc/ghostscript",
  "etc/ld.so.cache",
  "etc/sgml",
  "etc/xml",
  "var/cache/debconf",
  "var/cache/fontconfig",
  "var/cache/ldconfig",
  "var/lib/apt/extended_states",
  "var/lib/dpkg",
  "var/lib/ghostscript",
  "var/lib/sgml-base",
  "var/lib/xfonts",
  "var/lib/xml-core",
];

const tarMetadata = [
  "--acls",
  "--xattrs",
  "--xattrs-include=*",
  "--numeric-owner",
];

/** The archive was rejected before anything on the machine changed. */
export class UnusableTreeError extends Error {}

/** Records the state that a later capture compares against. */
export function snapshotTree({ root = "/", snapshotFile }) {
  mkdirSync(path.dirname(snapshotFile), { recursive: true });
  writeFileSync(
    snapshotFile,
    JSON.stringify({
      status: hashFile(path.join(root, dpkgStatus)),
      owned: [...packagePaths(root)],
      entries: [...scan(root)],
    }),
  );
}

/** Archives every package change since the snapshot, or throws. */
export async function captureTree({ root = "/", snapshotFile, directory }) {
  const snapshot = JSON.parse(readFileSync(snapshotFile, "utf8"));
  const before = new Map(snapshot.entries);
  const after = scan(root);
  const owned = packagePaths(root);
  const previouslyOwned = new Set(snapshot.owned);
  const newlyUnscanned = [...owned].filter(
    (entry) =>
      !previouslyOwned.has(entry) &&
      (!packageRoots.includes(entry.split("/")[0]) ||
        isWithin(entry, shallowRoots)),
  );
  const ownedEver = new Set([...owned, ...previouslyOwned]);
  const unexplained = [];
  const dropped = new Set();
  const select = (entries) =>
    entries.filter((entry) => {
      const verdict = classify(entry, ownedEver);
      if (verdict === "unexplained") unexplained.push(entry);
      if (verdict === "machine") dropped.add(entry);
      return verdict === "package";
    });

  // The kernel sets ctime on every content, mode, owner, link and xattr change
  // and programs cannot set it back, unlike the mtime that dpkg restores.
  const changed = select(
    [...after.keys()].filter((entry) => after.get(entry) !== before.get(entry)),
  ).sort();
  // A path that changed type is removed first so tar never merges into it.
  const removed = select(
    [...before.keys()].filter(
      (entry) => after.get(entry)?.[0] !== before.get(entry)[0],
    ),
  ).sort();
  const blocked = [...new Set([...unexplained, ...newlyUnscanned])].sort();
  if (blocked.length > 0)
    throw new Error(
      `the install changed paths that cannot be cached: ${blocked
        .map((entry) => `/${entry}`)
        .join(", ")}`,
    );
  if (changed.length === 0) throw new Error("the install changed nothing");

  rmSync(directory, { force: true, recursive: true });
  mkdirSync(directory, { recursive: true });
  run(
    "tar",
    [
      "--create",
      // pax keeps the sub-second directory times that fontconfig caches check.
      "--format=posix",
      "--pax-option=delete=atime,delete=ctime",
      ...tarMetadata,
      "--use-compress-program=zstd -3 -T0",
      `--file=${path.join(directory, archiveName)}`,
      `--directory=${root}`,
      "--no-recursion",
      "--null",
      "--verbatim-files-from",
      "--files-from=-",
    ],
    { input: changed.map((entry) => `${entry}\0`).join("") },
  );
  writeFileSync(
    path.join(directory, manifestName),
    JSON.stringify({
      statusBefore: snapshot.status,
      statusAfter: hashFile(path.join(root, dpkgStatus)),
      removed,
    }),
  );
  writeFileSync(
    path.join(directory, checksumsName),
    JSON.stringify(await checksums(directory)),
  );
  return {
    changed: changed.length,
    removed: removed.length,
    dropped: [...dropped].sort(),
  };
}

/**
 * Replays a captured tree. Throws UnusableTreeError while the machine is still
 * untouched; any other error means it may be half restored.
 */
export async function restoreTree({ root = "/", directory }) {
  const manifest = await readVerifiedManifest(directory);
  const statusFile = path.join(root, dpkgStatus);
  if (hashFile(statusFile) !== manifest.statusBefore)
    throw new UnusableTreeError(
      "it was captured on a machine with different installed packages",
    );

  // Reverse order empties directories before removing them.
  for (const [target, remove] of plannedRemovals(root, manifest.removed))
    remove(target);
  run("tar", [
    "--extract",
    // Entries are not grouped by directory, so set directory times last.
    "--delay-directory-restore",
    "--preserve-permissions",
    ...tarMetadata,
    "--use-compress-program=zstd",
    `--file=${path.join(directory, archiveName)}`,
    `--directory=${root}`,
  ]);
  if (hashFile(statusFile) !== manifest.statusAfter)
    throw new Error("the restored package database is not the captured one");
}

// Checks every removal up front, because the first one is irreversible.
function plannedRemovals(root, removed) {
  const known = new Set(removed);
  try {
    return removed.toReversed().map((entry) => {
      const target = path.join(root, entry);
      if (!isWithin(path.normalize(entry), scannedRoots))
        throw new Error(`/${entry} is outside the captured directories`);
      if (!lstatSync(target).isDirectory()) return [target, unlinkSync];
      if (readdirSync(target).some((name) => !known.has(`${entry}/${name}`)))
        throw new Error(`/${entry} has unexpected contents`);
      return [target, rmdirSync];
    });
  } catch (error) {
    throw new UnusableTreeError(error.message, { cause: error });
  }
}

function classify(entry, owned) {
  if (accountDatabases.test(entry)) return "unexplained";
  if (isWithin(entry, [...machineState, ...shallowRoots])) return "machine";
  if (owned.has(entry) || isWithin(entry, generatedState)) return "package";
  // Services write to var all the time, so unowned changes there are noise.
  if (entry.startsWith("var/")) return "machine";
  if (isWithin(entry, ["usr"]) || scannedRoots.includes(entry))
    return "package";
  return "unexplained";
}

function isWithin(entry, prefixes) {
  return prefixes.some(
    (prefix) => entry === prefix || entry.startsWith(`${prefix}/`),
  );
}

// Maps each path to its type letter followed by its ctime.
function scan(root) {
  const skipped = [
    ...shallowRoots.map((entry) => `${entry}/*/*`),
    ...machineState,
  ].flatMap((entry) => ["-o", "-path", entry]);
  const { stdout } = run(
    "find",
    [
      ...scannedRoots,
      "-xdev",
      "-ignore_readdir_race",
      "(",
      ...skipped.slice(1),
      ")",
      "-prune",
      "-o",
      "-printf",
      "%y%C@ %p\\0",
    ],
    { cwd: root },
  );
  return new Map(
    stdout
      .split("\0")
      .slice(0, -1)
      .map((line) => {
        const separator = line.indexOf(" ");
        return [line.slice(separator + 1), line.slice(0, separator)];
      }),
  );
}

// Every path in the dpkg file lists, except those under usr that need no owner.
function packagePaths(root) {
  const info = path.join(root, "var/lib/dpkg/info");
  const owned = new Set();
  for (const name of readdirSync(info)) {
    if (!name.endsWith(".list")) continue;
    for (const line of readFileSync(path.join(info, name), "utf8").split("\n"))
      if (
        line.length > 2 &&
        (!line.startsWith("/usr/") || line.startsWith("/usr/local"))
      )
        owned.add(line.slice(1));
  }
  return owned;
}

async function readVerifiedManifest(directory) {
  try {
    const expected = JSON.parse(
      readFileSync(path.join(directory, checksumsName), "utf8"),
    );
    const actual = await checksums(directory);
    for (const name of [archiveName, manifestName])
      if (actual[name] !== expected[name])
        throw new Error(`${name} does not match its checksum`);
    return JSON.parse(readFileSync(path.join(directory, manifestName), "utf8"));
  } catch (error) {
    throw new UnusableTreeError(error.message, { cause: error });
  }
}

async function checksums(directory) {
  const result = {};
  for (const name of [archiveName, manifestName]) {
    const hash = createHash("sha256");
    for await (const chunk of createReadStream(path.join(directory, name), {
      highWaterMark: 1024 * 1024,
    }))
      hash.update(chunk);
    result[name] = hash.digest("hex");
  }
  return result;
}

function hashFile(file) {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {
    encoding: "utf8",
    maxBuffer: 512 * 1024 * 1024,
    ...options,
  });
  if (result.error !== undefined) throw result.error;
  if (result.status !== 0)
    throw new Error(
      `${command} exited with ${result.status ?? result.signal}: ${result.stderr.trim().slice(-500)}`,
    );
  return result;
}

function setOutput(name, value) {
  if (process.env.GITHUB_OUTPUT !== undefined)
    appendFileSync(process.env.GITHUB_OUTPUT, `${name}=${value}\n`);
}

function annotate(level, title, message) {
  process.stdout.write(
    `::${level} title=${title}::${message.replaceAll("%", "%25").replaceAll("\n", "%0A")}\n`,
  );
}

async function main([command, directory, snapshotFile]) {
  if (command === "restore") {
    try {
      await restoreTree({ directory });
      setOutput("restored", "true");
      process.stdout.write("Restored the cached native package tree\n");
    } catch (error) {
      if (error instanceof UnusableTreeError) {
        annotate(
          "warning",
          "Unusable native package tree",
          `Installing with apt instead: ${error.message}. Raise tree_version in the action to replace this cache entry.`,
        );
        return;
      }
      annotate(
        "error",
        "Native package tree restore failed",
        `The runner may be half restored: ${error.message}. If this repeats, raise tree_version in the action.`,
      );
      process.exitCode = 1;
    }
    return;
  }
  // Only the cache depends on these commands, so they must not fail the job.
  try {
    if (command === "snapshot") {
      snapshotTree({ snapshotFile });
    } else if (command === "capture") {
      const { changed, removed, dropped } = await captureTree({
        snapshotFile,
        directory,
      });
      setOutput("captured", "true");
      process.stdout.write(
        `Captured ${changed} changed and ${removed} removed paths\n`,
      );
      if (dropped.length > 0)
        process.stdout.write(
          `Left out ${dropped.length} changed paths that no package owns, such as ${dropped
            .slice(0, 10)
            .map((entry) => `/${entry}`)
            .join(", ")}\n`,
        );
    } else {
      process.stderr.write(
        "Usage: native-package-tree.mjs snapshot|capture|restore DIRECTORY SNAPSHOT\n",
      );
      process.exitCode = 2;
    }
  } catch (error) {
    annotate("warning", "Native package tree not cached", error.message);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href)
  await main(process.argv.slice(2));
