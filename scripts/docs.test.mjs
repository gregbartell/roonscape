import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const repositoryRoot = fileURLToPath(new URL("..", import.meta.url));
const ignoredDirectories = new Set([
  ".git",
  "node_modules",
  "target",
  "dist",
  "build",
]);

function walkMarkdownFiles(directory) {
  const results = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!ignoredDirectories.has(entry.name)) {
        results.push(...walkMarkdownFiles(path.join(directory, entry.name)));
      }
    } else if (entry.name.endsWith(".md")) {
      results.push(path.join(directory, entry.name));
    }
  }
  return results.sort();
}

function stripFencedCode(content) {
  return content.replace(/^```[\s\S]*?^```/gm, "");
}

function headingSlug(heading) {
  return heading
    .trim()
    .toLowerCase()
    .replace(/`/g, "")
    .replace(/[^\p{L}\p{N}\s-]/gu, "")
    .replace(/\s+/g, "-");
}

function collectAnchors(content) {
  const anchors = new Set();
  const counts = new Map();
  for (const line of stripFencedCode(content).split("\n")) {
    const match = /^#{1,6}\s+(.+?)\s*$/.exec(line);
    if (!match) continue;
    const base = headingSlug(match[1]);
    const seen = counts.get(base) ?? 0;
    counts.set(base, seen + 1);
    anchors.add(seen === 0 ? base : `${base}-${seen}`);
  }
  return anchors;
}

function collectRelativeLinks(content) {
  const cleaned = stripFencedCode(content);
  const links = [];
  for (const match of cleaned.matchAll(
    /\[[^\]]+\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g,
  )) {
    links.push(match[1]);
  }
  for (const match of cleaned.matchAll(/^\[[^\]]+\]:\s*(\S+)/gm)) {
    links.push(match[1]);
  }
  return links.filter(
    (target) =>
      target.length > 0 &&
      target !== "#" &&
      !/^(?:https?:|mailto:)/.test(target),
  );
}

test("all relative Markdown links and heading anchors resolve", () => {
  const files = walkMarkdownFiles(repositoryRoot);
  assert.ok(files.length > 0, "expected repository Markdown files");
  const anchorsByFile = new Map(
    files.map((file) => [file, collectAnchors(readFileSync(file, "utf8"))]),
  );

  const broken = [];
  for (const file of files) {
    const relativeFile = path.relative(repositoryRoot, file);
    for (const target of collectRelativeLinks(readFileSync(file, "utf8"))) {
      if (target.startsWith("#")) {
        const fragment = target.slice(1);
        if (!anchorsByFile.get(file).has(fragment)) {
          broken.push(`${relativeFile}: missing local anchor ${target}`);
        }
        continue;
      }
      const [filePart, fragment] = target.split("#", 2);
      const resolved = path.resolve(path.dirname(file), filePart);
      if (!existsSync(resolved)) {
        broken.push(`${relativeFile}: missing link target ${target}`);
        continue;
      }
      if (fragment !== undefined && resolved.endsWith(".md")) {
        const targetAnchors = anchorsByFile.get(resolved);
        if (!targetAnchors?.has(fragment)) {
          broken.push(`${relativeFile}: missing anchor ${target}`);
        }
      }
    }
  }

  assert.deepEqual(broken, []);
});

test("GLOSSARY.md Language terms stay alphabetized within each subsection", () => {
  const content = readFileSync(
    path.join(repositoryRoot, "GLOSSARY.md"),
    "utf8",
  );
  const languageBody = content.split(/^## Language\s*$/m)[1];
  assert.ok(languageBody, "expected ## Language section in GLOSSARY.md");
  const languageSection = languageBody.split(/^## /m)[0];
  const parts = languageSection.split(/^### (.+)\s*$/m);
  const preamble = parts[0] ?? "";
  assert.deepEqual(
    [...preamble.matchAll(/^\*\*([^*]+)\*\*:/gm)].map((match) => match[1]),
    [],
    "expected all glossary terms to appear inside a ### subsection",
  );
  assert.ok(
    parts.length >= 3,
    "expected at least one ### subsection under ## Language in GLOSSARY.md",
  );
  for (let index = 1; index < parts.length; index += 2) {
    const heading = parts[index].trim();
    const subsection = parts[index + 1] ?? "";
    const terms = [...subsection.matchAll(/^\*\*([^*]+)\*\*:/gm)].map(
      (match) => match[1],
    );
    assert.ok(
      terms.length > 0,
      `expected glossary terms in subsection ### ${heading}`,
    );
    const sorted = [...terms].sort((a, b) =>
      a.toLowerCase().localeCompare(b.toLowerCase(), "en"),
    );
    assert.deepEqual(
      terms,
      sorted,
      `terms in subsection ### ${heading} must be alphabetized`,
    );
  }
});

test("explicit-only skills stay consistent across SKILL.md and openai.yaml", () => {
  const skillsRoot = path.join(repositoryRoot, ".agents/skills");
  if (!existsSync(skillsRoot)) return;
  for (const entry of readdirSync(skillsRoot, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const skillDir = path.join(skillsRoot, entry.name);
    const skillMd = path.join(skillDir, "SKILL.md");
    assert.ok(existsSync(skillMd), `missing SKILL.md in ${entry.name}`);
    const frontmatter = /^---\n([\s\S]*?)\n---/.exec(
      readFileSync(skillMd, "utf8"),
    )?.[1];
    assert.ok(
      frontmatter,
      `missing YAML frontmatter in ${entry.name}/SKILL.md`,
    );
    const disableModel = /^disable-model-invocation:\s*true\s*$/m.test(
      frontmatter,
    );
    const openAiYaml = path.join(skillDir, "agents/openai.yaml");
    const disallowImplicit =
      existsSync(openAiYaml) &&
      /^\s*allow_implicit_invocation:\s*false\s*$/m.test(
        readFileSync(openAiYaml, "utf8"),
      );
    assert.equal(
      disableModel,
      disallowImplicit,
      `${entry.name}: disable-model-invocation in SKILL.md and allow_implicit_invocation: false in agents/openai.yaml must agree`,
    );
  }
});
