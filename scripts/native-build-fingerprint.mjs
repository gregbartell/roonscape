import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  appendFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const nativeSource = "src/renderer/native/window.cpp";
const buildScript = "src/renderer/build.rs";

const environmentInputs =
  /^(?:(?:HOST_|TARGET_)?(?:CC|CXX|AR|CFLAGS|CXXFLAGS|ARFLAGS|LDFLAGS|PKG_CONFIG.*)(?:_.+)?|CPATH|C_INCLUDE_PATH|CPLUS_INCLUDE_PATH|GCC_EXEC_PREFIX|COMPILER_PATH|LIBRARY_PATH|LD_LIBRARY_PATH|LD_RUN_PATH|QMAKE.*|SYSTEM_DEPS_.*|RUSTC.*|RUSTFLAGS|CARGO_(?:BUILD|ENCODED|PROFILE|TARGET|INCREMENTAL).*)$/;

const neutralLibrary =
  /^(?:ld-linux[^/]*|lib(?:c|m|dl|pthread|rt|stdc\+\+|gcc_s|z|zstd))\.so/;

export function run(command, arguments_, options = {}) {
  const result = spawnSync(command, arguments_, {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
    ...options,
    env: { ...process.env, LC_ALL: "C" },
  });
  if (result.error) throw result.error;
  if (result.status !== 0 && !options.allowFailure)
    throw new Error(`${command} ${arguments_.join(" ")}\n${result.stderr}`);
  return result;
}

const sha256 = (data) => createHash("sha256").update(data).digest("hex");
const words = (text) => text.split(/\s+/).filter(Boolean);

export function systemHeaders(rule, root, generated = ["shaders.h"]) {
  const [, ...files] = words(rule.replace(/\\\n/g, " "));
  const missing = files.filter(
    (file) =>
      !generated.includes(file) && !existsSync(path.resolve(root, file)),
  );
  if (missing.length)
    throw new Error(`Cannot locate headers: ${missing.join(", ")}`);
  return files.filter((file) => path.isAbsolute(file));
}

export function pkgConfigModules(metadata) {
  const modules = new Set();
  for (const { metadata: extra } of metadata.packages)
    for (const [key, value] of Object.entries(extra?.["system-deps"] ?? {}))
      modules.add(value?.name ?? key);
  return modules;
}

export function exportedInterfaces(readelf) {
  const interfaces = new Map();
  for (const section of readelf.split(/^File: /m).slice(1)) {
    const lines = section.split("\n");
    const summary = [];
    for (const line of lines.slice(1)) {
      const dynamic = /\((SONAME|NEEDED)\)\s+(.*)/.exec(line);
      const header = /^\s+(?:Class|Data|Machine|Flags):/.test(line);
      const symbol =
        /^\s*\d+:\s+[0-9a-f]+\s+(\S+)\s+(\S+)\s+(\S+)\s+(\S+)\s+(.*)$/.exec(
          line,
        );
      if (dynamic) summary.push(`${dynamic[1]} ${dynamic[2]}`);
      else if (header) summary.push(line.trim());
      else if (symbol) {
        const [, size, type, bind, visibility, rest] = symbol;
        const [index, ...name] = words(rest);
        if (index === "UND") continue;
        const extent = type === "FUNC" || type === "IFUNC" ? "" : size;
        summary.push([type, extent, bind, visibility, ...name].join(" "));
      }
    }
    interfaces.set(lines[0].trim(), summary.sort().join("\n"));
  }
  return interfaces;
}

function findTool(name) {
  for (const directory of (process.env.PATH ?? "").split(path.delimiter)) {
    const candidate = path.join(directory, name);
    if (directory && existsSync(candidate)) return candidate;
  }
  throw new Error(`${name} is not on PATH`);
}

function sharedLibraries(files) {
  const { stdout } = run("ldd", [...files], { allowFailure: true });
  if (/not found/.test(stdout)) throw new Error(`ldd\n${stdout}`);
  return new Set(
    [...stdout.matchAll(/(\/\S+) \(0x/g)].map(([, library]) =>
      realpathSync(library),
    ),
  );
}

export function collectInputs(root) {
  const inputs = new Map();
  const addFile = (file) => {
    const real = realpathSync(file);
    inputs.set(`file ${real}`, sha256(readFileSync(real)));
  };
  const isElf = (file) =>
    readFileSync(file).subarray(0, 4).toString("latin1") === "\x7fELF";

  const release = readFileSync("/etc/os-release", "utf8");
  inputs.set(
    "system",
    [
      ...release.split("\n").filter((line) => /^(?:ID|VERSION_ID)=/.test(line)),
      run("uname", ["-m"]).stdout.trim(),
    ].join(" "),
  );
  for (const [name, value] of Object.entries(process.env))
    if (environmentInputs.test(name)) inputs.set(`env ${name}`, value);

  const tools = ["cc", "c++", "gcc", "g++", "as", "ld", "ar", "pkg-config"].map(
    findTool,
  );
  for (const program of ["cc1", "cc1plus", "collect2", "as", "ld"]) {
    const found = run("c++", [`-print-prog-name=${program}`]).stdout.trim();
    tools.push(path.isAbsolute(found) ? found : findTool(found));
  }
  tools.push(run("c++", ["-print-file-name=liblto_plugin.so"]).stdout.trim());
  const realTools = [...new Set(tools.map((tool) => realpathSync(tool)))];
  for (const tool of tools) inputs.set(`tool ${tool}`, realpathSync(tool));
  realTools.forEach(addFile);
  for (const library of sharedLibraries(realTools))
    if (!neutralLibrary.test(path.basename(library))) addFile(library);

  const query = run("qmake6", ["-query"]).stdout;
  inputs.set("qmake6 -query", query);
  const qt = Object.fromEntries(
    query
      .split("\n")
      .filter(Boolean)
      .map((line) => {
        const colon = line.indexOf(":");
        return [line.slice(0, colon), line.slice(colon + 1).trim()];
      }),
  );
  const metadata = JSON.parse(
    run("cargo", ["metadata", "--format-version=1", "--locked"], {
      cwd: root,
    }).stdout,
  );
  const probes = [
    ...readFileSync(path.join(root, buildScript), "utf8").matchAll(
      /\.probe\("([^"]+)"\)/g,
    ),
  ].map((match) => match[1]);
  const modules = pkgConfigModules(metadata);
  if (!modules.size || !probes.length)
    throw new Error("Found no pkg-config modules");
  probes.forEach((name) => modules.add(name));
  const linkFlags = [];
  for (const name of [...modules].sort()) {
    const answer = run("pkg-config", ["--cflags", "--libs", name], {
      allowFailure: true,
    });
    inputs.set(`pkg-config ${name}`, `${answer.status} ${answer.stdout}`);
    if (answer.status !== 0) continue;
    linkFlags.push(...words(answer.stdout));
    const directory = run("pkg-config", ["--variable=pcfiledir", name]);
    addFile(path.join(directory.stdout.trim(), `${name}.pc`));
  }

  const include = ["", "QtOpenGL", "QtGui", "QtCore"].map(
    (module) => `-I${path.join(qt.QT_INSTALL_HEADERS, module)}`,
  );
  const jpeg = probes.flatMap((name) =>
    words(run("pkg-config", ["--cflags", name]).stdout),
  );
  for (const optimization of ["-O0", "-O3"])
    systemHeaders(
      run(
        "c++",
        [
          "-std=c++17",
          "-fPIC",
          optimization,
          "-M",
          "-MG",
          ...include,
          ...jpeg,
          nativeSource,
        ],
        { cwd: root },
      ).stdout,
      root,
    ).forEach(addFile);

  const linked = new Set();
  const scratch = mkdtempSync(path.join(tmpdir(), "native-build-"));
  try {
    const source = path.join(scratch, "probe.cpp");
    writeFileSync(source, "int main() { return 0; }\n");
    for (const mode of ["-pie", "-shared"])
      for (const line of run("c++", [
        "-fPIC",
        mode,
        "-Wl,--trace",
        source,
        "-o",
        path.join(scratch, "probe"),
      ]).stdout.split("\n"))
        if (path.isAbsolute(line) && !line.startsWith(tmpdir()))
          linked.add(realpathSync(line));
  } finally {
    rmSync(scratch, { force: true, recursive: true });
  }
  for (const name of ["c", "dl", "m", "pthread", "rt", "util"]) {
    const found = ["so", "a"]
      .map((kind) =>
        run("c++", [`-print-file-name=lib${name}.${kind}`]).stdout.trim(),
      )
      .find((file) => path.isAbsolute(file));
    if (!found) throw new Error(`Cannot locate lib${name}`);
    linked.add(realpathSync(found));
  }
  const directories = linkFlags
    .filter((flag) => flag.startsWith("-L"))
    .map((flag) => flag.slice(2));
  for (const name of new Set(
    linkFlags
      .filter((flag) => flag.startsWith("-l"))
      .map((flag) => flag.slice(2)),
  )) {
    const file = `lib${name}.so`;
    const found =
      directories
        .map((directory) => path.join(directory, file))
        .find((candidate) => existsSync(candidate)) ??
      run("c++", [`-print-file-name=${file}`]).stdout.trim();
    if (!path.isAbsolute(found)) throw new Error(`Cannot locate ${file}`);
    linked.add(realpathSync(found));
  }
  const qtLibraries = readdirSync(qt.QT_INSTALL_LIBS).filter((name) =>
    /^libQt6(?:Core|Gui|OpenGL)\.so$/.test(name),
  );
  if (qtLibraries.length !== 3) throw new Error("Cannot locate Qt libraries");
  for (const name of qtLibraries)
    linked.add(realpathSync(path.join(qt.QT_INSTALL_LIBS, name)));

  const libraries = [...linked].filter(isElf).filter((f) => !f.endsWith(".o"));
  for (const file of linked) if (!libraries.includes(file)) addFile(file);
  const interfaces = exportedInterfaces(
    run("readelf", [
      "--file-header",
      "--dynamic",
      "--dyn-syms",
      "--wide",
      ...new Set([...libraries, ...sharedLibraries(libraries)]),
    ]).stdout,
  );
  for (const [file, summary] of interfaces) {
    if (!summary) throw new Error(`${file} exports nothing`);
    inputs.set(`exports ${file}`, sha256(summary));
  }
  return inputs;
}

export function fingerprintOf(inputs) {
  return sha256(
    JSON.stringify([...inputs].sort(([a], [b]) => (a < b ? -1 : 1))),
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const inputs = collectInputs(root);
  if (process.argv.includes("--list"))
    for (const [name, value] of [...inputs].sort())
      console.log(`${name}\t${value.replaceAll("\n", " ")}`);
  const fingerprint = fingerprintOf(inputs);
  console.log(`${inputs.size} native build inputs: ${fingerprint}`);
  if (process.env.GITHUB_OUTPUT)
    appendFileSync(process.env.GITHUB_OUTPUT, `fingerprint=${fingerprint}\n`);
}
