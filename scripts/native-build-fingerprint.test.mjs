import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import {
  exportedInterfaces,
  fingerprintOf,
  pkgConfigModules,
  systemHeaders,
} from "./native-build-fingerprint.mjs";

const library = ({
  soname = "libsample.so.1",
  address = "0000000000001100",
  functionSize = "24",
  dataSize = "8",
  imported = "malloc@GLIBC_2.2.5 (2)",
  extra = "",
} = {}) => `
File: /usr/lib/libsample.so.1.0
ELF Header:
  Class:                             ELF64
  Machine:                           Advanced Micro Devices X86-64
  Entry point address:               0x${address}

Dynamic section at offset 0x2df8 contains 24 entries:
  Tag        Type                         Name/Value
 0x000000000000000e (SONAME)             Library soname: [${soname}]
 0x000000000000000c (INIT)               0x${address}

Symbol table '.dynsym' contains 4 entries:
   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND ${imported}
     2: ${address}    ${functionSize} FUNC    GLOBAL DEFAULT   13 sample_draw@@SAMPLE_1
     3: 0000000000004010     ${dataSize} OBJECT  GLOBAL DEFAULT   24 sample_table
${extra}`;
const interfaceOf = (options) =>
  exportedInterfaces(library(options)).get("/usr/lib/libsample.so.1.0");

test("a library patch that keeps its exports keeps the fingerprint", () => {
  assert.equal(
    interfaceOf({
      address: "0000000000002200",
      functionSize: "96",
      imported: "calloc@GLIBC_2.2.5 (2)",
    }),
    interfaceOf(),
  );
});

test("a library whose linkable interface changes is a different input", () => {
  const added =
    "     4: 0000000000001300    24 FUNC    GLOBAL DEFAULT   13 sample_new\n";
  for (const change of [
    { soname: "libsample.so.2" },
    { dataSize: "16" },
    { extra: added },
  ])
    assert.notEqual(interfaceOf(change), interfaceOf(), JSON.stringify(change));
});

test("libraries are told apart when one readelf run describes several", () => {
  const both = `${library()}\n${library().replace("File: /usr/lib/libsample", "File: /usr/lib/libother")}`;
  assert.deepEqual(
    [...exportedInterfaces(both).keys()],
    ["/usr/lib/libsample.so.1.0", "/usr/lib/libother.so.1.0"],
  );
});

test("compiler dependencies include every system header", () => {
  const root = path.resolve(import.meta.dirname, "..");
  const rule = `window.o: src/renderer/native/window.cpp ${process.execPath} \\\n src/renderer/native/window.h shaders.h`;
  assert.deepEqual(systemHeaders(rule, root), [process.execPath]);
  assert.throws(
    () => systemHeaders(`${rule} QtWidgets/QWidget`, root),
    /QtWidgets\/QWidget/,
  );
});

test("pkg-config modules come from the resolved crates", () => {
  assert.deepEqual(
    [
      ...pkgConfigModules({
        packages: [
          { metadata: null },
          { metadata: { docs: {} } },
          {
            metadata: {
              "system-deps": {
                gtk4: { name: "gtk4", version: "4.0.0" },
                cairo_gobject: { name: "cairo-gobject", version: "1.14" },
                zlib: "1.2",
              },
            },
          },
        ],
      }),
    ],
    ["gtk4", "cairo-gobject", "zlib"],
  );
});

test("the fingerprint depends on content and not on discovery order", () => {
  const first = new Map([
    ["file /a", "1"],
    ["file /b", "2"],
  ]);
  assert.equal(
    fingerprintOf(new Map([...first].reverse())),
    fingerprintOf(first),
  );
  assert.notEqual(
    fingerprintOf(new Map([...first, ["file /c", "3"]])),
    fingerprintOf(first),
  );
});

test("releases restore only build outputs that releases saved", () => {
  const release = readFileSync(
    new URL("../.github/workflows/release.yml", import.meta.url),
    "utf8",
  );
  const caches = new Set(release.match(/\bcargo-[a-z-]+-(?=\$\{\{)/g));
  assert.deepEqual(
    caches,
    new Set(["cargo-downloads-", "cargo-release-target-"]),
  );
  assert.doesNotMatch(release, /native-build-fingerprint|build-freshness/);
});
