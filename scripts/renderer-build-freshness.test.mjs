import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import {
  chmodSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { inputKey, record, restore } from "./renderer-build-freshness.mjs";

const manifest = "target/renderer-sources.json";
const library = "src/renderer/src/lib.rs";
const header = "src/renderer/native/window.h";

test("unchanged inputs get back the times their outputs were built from", (t) => {
  const checkout = createCheckout(t);
  const built = times(checkout);
  record(checkout.root);
  checkout.checkOut();
  assert.notDeepEqual(times(checkout), built);

  assert.equal(restore(checkout.root).restored, 9);
  assert.deepEqual(times(checkout), built);
});

test("an edited input keeps its new time, even at the same size", (t) => {
  for (const file of [library, header, "src/shared/schema/a.json"]) {
    const checkout = createCheckout(t);
    const built = times(checkout);
    record(checkout.root);
    const content = readFileSync(checkout.at(file), "utf8");
    checkout.write(file, content.replace("1", "2"));
    checkout.checkOut();
    const fresh = times(checkout);

    assert.deepEqual(restore(checkout.root).changed, [file]);
    assert.deepEqual(times(checkout), { ...built, [file]: fresh[file] });
  }
});

test("changes that Cargo might not notice restore nothing", (t) => {
  const changes = {
    "added source": (c) => c.write("src/renderer/tests/new.rs", ""),
    "added header": (c) => c.write("src/renderer/native/new.h", ""),
    "added lint settings": (c) => c.write("clippy.toml", ""),
    "added Cargo settings": (c) => c.write(".cargo/config.toml", ""),
    "added unknown directory": (c) => c.write("src/new/file", ""),
    "deleted source": (c) => rmSync(c.at(library)),
    "deleted header": (c) => rmSync(c.at(header)),
    "renamed header": (c) =>
      renameSync(c.at(header), c.at("src/renderer/native/renamed.h")),
    "changed mode": (c) => chmodSync(c.at(library), 0o755),
    "edited manifest": (c) => c.write("src/renderer/Cargo.toml", "# edited"),
    "edited build script": (c) => c.write("src/renderer/build.rs", "// edited"),
    "edited toolchain": (c) => c.write("rust-toolchain.toml", "# edited"),
    "edited lockfile": (c) => c.write("Cargo.lock", "# edited"),
    "outputs of another run": (c) =>
      c.write("target/debug/.fingerprint/sample/invoked.timestamp", "later"),
    "missing record": (c) => rmSync(c.at(manifest)),
    "truncated record": (c) =>
      writeFileSync(
        c.at(manifest),
        readFileSync(c.at(manifest)).subarray(0, -9),
      ),
    "altered record": (c) =>
      writeFileSync(
        c.at(manifest),
        readFileSync(c.at(manifest), "utf8").replace("mtimeMs", "mtimeMS"),
      ),
  };
  for (const [name, change] of Object.entries(changes)) {
    const checkout = createCheckout(t);
    record(checkout.root);
    change(checkout);
    checkout.checkOut();
    const fresh = times(checkout);

    const result = restore(checkout.root);

    assert.equal(result.restored, 0, name);
    assert.notEqual(result.reason, "", name);
    assert.deepEqual(times(checkout), fresh, name);
  }
});

test("a record from the future restores nothing", (t) => {
  const checkout = createCheckout(t);
  const later = Date.now() / 1000 + 3600;
  utimesSync(checkout.at(library), later, later);
  record(checkout.root);
  checkout.checkOut();
  assert.equal(restore(checkout.root).restored, 0);
});

test("a record is used once, so a failed run cannot leave it behind", (t) => {
  const checkout = createCheckout(t);
  record(checkout.root);
  assert.equal(restore(checkout.root).reason, "");
  assert.notEqual(restore(checkout.root).reason, "");
});

test("the cache key follows input paths and content only", (t) => {
  const checkout = createCheckout(t);
  const key = inputKey(checkout.root);
  checkout.write("docs/guide.md", "edited");
  checkout.write("src/bridge/index.ts", "edited");
  checkout.checkOut();
  assert.equal(inputKey(checkout.root), key);

  renameSync(checkout.at(header), checkout.at("src/renderer/native/window2.h"));
  checkout.checkOut();
  const renamed = inputKey(checkout.root);
  assert.notEqual(renamed, key);
  checkout.write(library, "pub fn value() -> u32 { 3 }\n");
  checkout.checkOut();
  assert.notEqual(inputKey(checkout.root), renamed);
});

test("Cargo rebuilds exactly what restored times leave out of date", (t) => {
  const checkout = createCheckout(t);
  const build = (...arguments_) => {
    const { status, stderr } = spawnSync(
      "cargo",
      ["build", "--offline", "--verbose", ...arguments_],
      {
        cwd: checkout.root,
        encoding: "utf8",
        env: {
          ...process.env,
          // Verification points this at the worktree's own outputs.
          CARGO_TARGET_DIR: checkout.at("target"),
          CARGO_TERM_COLOR: "never",
          CARGO_INCREMENTAL: "0",
        },
      },
    );
    assert.equal(status, 0, stderr);
    return {
      script: /Running `[^`]*build-script-build`/.test(stderr),
      crates: [...stderr.matchAll(/--crate-name (\w+)/g)]
        .map((match) => match[1])
        .sort(),
    };
  };
  const nextRun = () => {
    checkout.checkOut();
    return restore(checkout.root).reason;
  };
  const both = ["--lib", "--example", "probe"];
  assert.equal(build(...both).script, true);
  record(checkout.root);

  assert.equal(nextRun(), "");
  assert.deepEqual(build(...both), { script: false, crates: [] });
  record(checkout.root);

  // The build script watches the directory, not this file.
  checkout.write(header, "#define VALUE 2\n");
  assert.equal(nextRun(), "");
  assert.equal(build(...both).script, true);
  record(checkout.root);

  // This run leaves the example built from the previous library.
  checkout.write(library, "pub fn value() -> u32 { 2 }\n");
  assert.equal(nextRun(), "");
  assert.deepEqual(build("--lib"), { script: false, crates: ["sample"] });
  record(checkout.root);

  assert.equal(nextRun(), "");
  assert.deepEqual(build(...both), { script: false, crates: ["probe"] });
});

function createCheckout(t) {
  const root = mkdtempSync(path.join(tmpdir(), "renderer-freshness-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const git = (...arguments_) =>
    execFileSync("git", ["-c", "core.fileMode=true", ...arguments_], {
      cwd: root,
    });
  const at = (file) => path.join(root, file);
  const checkout = {
    root,
    at,
    write(file, content) {
      mkdirSync(path.dirname(at(file)), { recursive: true });
      writeFileSync(at(file), content);
    },
    // Gives everything one new time, as a fresh checkout does.
    checkOut(clock = Date.now() - 1) {
      git("add", "--all");
      for (const name of readdirSync(root, { recursive: true }))
        if (!/^(?:\.git|target)(?:\/|$)/.test(name))
          utimesSync(at(name), clock / 1000, clock / 1000);
    },
  };
  git("init", "--quiet");
  for (const [file, content] of Object.entries({
    ".gitignore": "target/\n",
    "Cargo.toml": '[workspace]\nmembers = ["src/renderer"]\nresolver = "2"\n',
    "Cargo.lock":
      'version = 4\n\n[[package]]\nname = "sample"\nversion = "0.0.0"\n',
    "rust-toolchain.toml": readFileSync(
      new URL("../rust-toolchain.toml", import.meta.url),
      "utf8",
    ),
    "src/renderer/Cargo.toml":
      '[package]\nname = "sample"\nversion = "0.0.0"\nedition = "2024"\n',
    "src/renderer/build.rs":
      'fn main() { println!("cargo:rerun-if-changed=native"); }\n',
    "src/renderer/examples/probe.rs":
      "fn main() { assert!(sample::value() > 0); }\n",
    [library]: "pub fn value() -> u32 { 1 }\n",
    [header]: "#define VALUE 1\n",
    "src/shared/schema/a.json": "[1]\n",
  }))
    checkout.write(file, content);
  checkout.write("target/debug/.fingerprint/sample/invoked.timestamp", "");
  checkout.checkOut(Date.now() - 1_000_000);
  return checkout;
}

function times({ root }) {
  return Object.fromEntries(
    readdirSync(root, { recursive: true })
      .filter((name) => /^(?:src|Cargo|rust)/.test(name))
      .map((name) => [name, lstatSync(path.join(root, name)).mtimeMs]),
  );
}
