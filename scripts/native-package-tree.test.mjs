import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  appendFileSync,
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  renameSync,
  rmSync,
  symlinkSync,
  truncateSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout } from "node:timers/promises";
import {
  UnusableTreeError,
  captureTree,
  restoreTree,
  snapshotTree,
} from "./native-package-tree.mjs";
import { findExecutable } from "./native-test-environment.mjs";

const needsZstd = {
  skip:
    findExecutable("zstd") === undefined && "zstd is required to build a tree",
};

test(
  "a restored tree matches the install it replaces",
  needsZstd,
  async (t) => {
    const { directory, installed } = await capture(t);
    const restored = createMachine(t);
    write(restored, "etc/hosts", "restored host");
    write(restored, "var/log/syslog", "restored log");

    await restoreTree({ root: restored, directory });

    // Font caches are only valid for the directory times they recorded.
    assert.equal(
      lstatSync(path.join(restored, "usr/share/fonts")).mtimeMs,
      5000,
    );
    assert.equal(read(restored, "etc/hosts"), "restored host");
    assert.equal(read(restored, "var/log/syslog"), "restored log");
    for (const machine of [installed, restored]) {
      rmSync(path.join(machine, "etc/hosts"));
      rmSync(path.join(machine, "var/log"), { recursive: true });
    }
    assert.deepEqual(describe(restored), describe(installed));
  },
);

test("only package changes are captured", needsZstd, async (t) => {
  const { directory, dropped } = await capture(t, (root) => {
    write(root, "var/lib/service/state", "live");
    write(root, "opt/tool/bin", "unowned");
    write(root, "usr/local/bin/tool", "unowned");
    write(root, "var/cache/debconf/passwords.dat", "secret");
    write(root, "etc/machine-id", "changed");
  });
  const restored = createMachine(t);

  await restoreTree({ root: restored, directory });

  for (const entry of ["opt/tool", "usr/local/bin", "var/lib/service/state"])
    assert.ok(dropped.includes(entry), entry);
  assert.equal(existsSync(path.join(restored, "opt/tool")), false);
  assert.equal(read(restored, "etc/machine-id"), "original");
  assert.equal(existsSync(path.join(restored, "var/lib/service")), false);
  assert.equal(
    existsSync(path.join(restored, "var/cache/debconf/passwords.dat")),
    false,
  );
});

for (const [name, change, expected] of [
  [
    "an account change",
    (root) => write(root, "etc/passwd", "root\nnew"),
    /\/etc\/passwd/,
  ],
  [
    "an unowned configuration file",
    (root) => write(root, "etc/runner-token", "secret"),
    /\/etc\/runner-token/,
  ],
  [
    "a package outside the scanned directories",
    (root) => write(root, "var/lib/dpkg/info/new.list", "/.\n/opt/new\n"),
    /\/opt\/new/,
  ],
])
  test(`${name} prevents a capture`, needsZstd, async (t) => {
    await assert.rejects(capture(t, change), expected);
  });

for (const [name, damage] of [
  [
    "a truncated archive",
    (directory) => truncateSync(path.join(directory, "tree.tar.zst"), 64),
  ],
  [
    "a damaged manifest",
    (directory) => appendFileSync(path.join(directory, "tree.json"), " "),
  ],
  [
    "a missing archive",
    (directory) => rmSync(path.join(directory, "tree.tar.zst")),
  ],
  [
    "an empty cache entry",
    (directory) => {
      rmSync(directory, { recursive: true });
      mkdirSync(directory);
    },
  ],
])
  test(`${name} leaves the machine untouched`, needsZstd, async (t) => {
    const { directory } = await capture(t);
    damage(directory);
    const machine = createMachine(t);
    const before = describe(machine);

    await assert.rejects(
      restoreTree({ root: machine, directory }),
      UnusableTreeError,
    );

    assert.deepEqual(describe(machine), before);
  });

test(
  "a tree from different installed packages is rejected",
  needsZstd,
  async (t) => {
    const { directory } = await capture(t);
    const machine = createMachine(t);
    write(machine, "var/lib/dpkg/status", "another image");
    const before = describe(machine);

    await assert.rejects(
      restoreTree({ root: machine, directory }),
      UnusableTreeError,
    );

    assert.deepEqual(describe(machine), before);
  },
);

for (const [name, change] of [
  [
    "a missing removal target",
    (machine) => rmSync(path.join(machine, "etc/obsolete.conf")),
  ],
  [
    "a removed directory with new contents",
    (machine) => write(machine, "usr/lib/plugins/extra", ""),
  ],
  [
    "a removal outside the captured directories",
    (machine, directory) => {
      write(machine, "outside", "");
      const file = path.join(directory, "tree.json");
      const manifest = JSON.parse(readFileSync(file, "utf8"));
      manifest.removed.push("usr/../outside");
      const text = JSON.stringify(manifest);
      writeFileSync(file, text);
      const sums = path.join(directory, "checksums.json");
      writeFileSync(
        sums,
        JSON.stringify({
          ...JSON.parse(readFileSync(sums, "utf8")),
          "tree.json": createHash("sha256").update(text).digest("hex"),
        }),
      );
    },
  ],
])
  test(`${name} is found before anything is removed`, needsZstd, async (t) => {
    const { directory } = await capture(t);
    const machine = createMachine(t);
    change(machine, directory);
    const before = describe(machine);

    await assert.rejects(
      restoreTree({ root: machine, directory }),
      UnusableTreeError,
    );

    assert.deepEqual(describe(machine), before);
  });

test(
  "a failure while writing is not reported as an unusable tree",
  needsZstd,
  async (t) => {
    const { directory } = await capture(t);
    const machine = createMachine(t);
    write(machine, "usr/lib/new.so/blocks-the-new-link", "");

    await assert.rejects(
      restoreTree({ root: machine, directory }),
      (error) => !(error instanceof UnusableTreeError),
    );
  },
);

test("release builds do not opt in to the cached tree", () => {
  const file = (name) =>
    readFileSync(new URL(`../.github/${name}`, import.meta.url), "utf8");
  assert.match(
    file("actions/setup-native-test-environment/action.yml"),
    /cache-package-tree:\n(?: {4}.*\n)*? {4}default: "false"\n/,
  );
  assert.match(file("workflows/ci.yml"), /cache-package-tree:/);
  assert.doesNotMatch(file("workflows/release.yml"), /cache-package-tree/);
});

async function capture(context, alsoChange = () => {}) {
  const installed = createMachine(context);
  const work = temporaryDirectory(context);
  const snapshotFile = path.join(work, "snapshot.json");
  const directory = path.join(work, "tree");
  snapshotTree({ root: installed, snapshotFile });
  // Outlast the kernel's ctime tick; a real install takes seconds.
  await setTimeout(20);
  install(installed);
  alsoChange(installed);
  const { dropped } = await captureTree({
    root: installed,
    snapshotFile,
    directory,
  });
  return { directory, dropped, installed };
}

function createMachine(context) {
  const root = temporaryDirectory(context);
  mkdirSync(path.join(root, "opt"));
  write(root, "etc/hosts", "original");
  write(root, "etc/machine-id", "original");
  write(root, "etc/passwd", "root");
  write(root, "etc/obsolete.conf", "owned by base");
  write(root, "usr/bin/tool", "old");
  write(root, "usr/lib/old.so.1", "old");
  write(root, "usr/lib/plugins/only", "old");
  write(root, "usr/share/mode", "same");
  write(root, "usr/share/becomes-directory", "file");
  write(root, "usr/share/fonts/old.ttf", "old");
  write(root, "var/lib/dpkg/status", "base");
  write(root, "var/lib/dpkg/info/base.list", "/.\n/etc/obsolete.conf\n");
  write(root, "var/log/syslog", "original");
  return root;
}

// Every kind of change apt makes: add, replace by rename with an old mtime,
// chmod, delete, link, change type and update its own database.
function install(root) {
  write(root, "usr/bin/tool.new", "new");
  utimesSync(path.join(root, "usr/bin/tool.new"), 1, 1);
  renameSync(
    path.join(root, "usr/bin/tool.new"),
    path.join(root, "usr/bin/tool"),
  );
  chmodSync(path.join(root, "usr/share/mode"), 0o700);
  rmSync(path.join(root, "usr/lib/old.so.1"));
  rmSync(path.join(root, "usr/lib/plugins"), { recursive: true });
  rmSync(path.join(root, "etc/obsolete.conf"));
  symlinkSync("new.so.2", path.join(root, "usr/lib/new.so"));
  rmSync(path.join(root, "usr/share/becomes-directory"));
  write(root, "usr/share/becomes-directory/nested", "new");
  // "fonts-new" sorts between "fonts" and its contents.
  write(root, "usr/share/fonts/new.ttf", "new");
  write(root, "usr/share/fonts-new/readme", "new");
  utimesSync(path.join(root, "usr/share/fonts"), 5, 5);
  write(root, "etc/new.conf", "owned by new");
  write(root, "etc/ld.so.cache", "generated");
  write(root, "var/lib/dpkg/info/base.list", "/.\n");
  write(root, "var/lib/dpkg/info/new.list", "/.\n/etc/new.conf\n");
  write(root, "var/lib/dpkg/status", "base and new");
  write(root, "var/log/syslog", "install log");
}

function describe(root) {
  return readdirSync(root, { recursive: true })
    .sort()
    .map((name) => {
      const file = path.join(root, name);
      const entry = lstatSync(file);
      const content = entry.isSymbolicLink()
        ? readlinkSync(file)
        : entry.isFile()
          ? readFileSync(file, "utf8")
          : undefined;
      return [name, entry.mode, content];
    });
}

function temporaryDirectory(context) {
  const directory = mkdtempSync(
    path.join(tmpdir(), "roonscape-native-package-tree-test."),
  );
  context.after(() => rmSync(directory, { force: true, recursive: true }));
  return directory;
}

function write(root, name, content) {
  const file = path.join(root, name);
  mkdirSync(path.dirname(file), { recursive: true });
  writeFileSync(file, content);
}

function read(root, name) {
  return readFileSync(path.join(root, name), "utf8");
}
