import {spawn} from "node:child_process";
import crypto from "node:crypto";

const GIT = "/usr/bin/git";
const GIT_OBJECT = /^[0-9a-f]{40}$/u;

export const DEEPWELL_EMBEDDED_SEEDER_FILES = Object.freeze([
  "deepwell/seeder/_admin.ftml",
  "deepwell/seeder/admin-manage.ftml",
  "deepwell/seeder/join.ftml",
  "deepwell/seeder/list-all-pages.ftml",
  "deepwell/seeder/members.ftml",
  "deepwell/seeder/page-tags.ftml",
  "deepwell/seeder/platform-activity.ftml",
  "deepwell/seeder/platform-sites.ftml",
  "deepwell/seeder/recent-changes.ftml",
  "deepwell/seeder/roles.json",
  "deepwell/seeder/search-site.ftml",
  "deepwell/seeder/sidebar.ftml",
  "deepwell/seeder/template-start.ftml",
  "deepwell/seeder/topbar.ftml",
]);

export const DEEPWELL_EMBEDDED_MISC_FILES = Object.freeze([
  "deepwell/misc/ftml-standard.css",
  "deepwell/misc/corpus_delta.sql",
]);

const embeddedSeederFiles = new Set(DEEPWELL_EMBEDDED_SEEDER_FILES);
const embeddedMiscFiles = new Set(DEEPWELL_EMBEDDED_MISC_FILES);
const DEEPWELL_BINARY_NONINPUT_FILES = new Set([
  "deepwell/.clippy.toml",
  "deepwell/.editorconfig",
  "deepwell/.env.example",
  "deepwell/.gitattributes",
  "deepwell/.gitignore",
  "deepwell/.rustfmt.toml",
  "deepwell/.tarpaulin.toml",
  "deepwell/README.md",
  "deepwell/config.example.toml",
]);
const DEEPWELL_BINARY_NONINPUT_PREFIXES = Object.freeze([
  "deepwell/.config/",
  "deepwell/importer/",
  "deepwell/migrations/",
  "deepwell/scripts/",
  "deepwell/shell/tests/",
]);
const CRATE_ROOTS = new Set([
  "deepwell/src/lib.rs",
  "deepwell/shell/src/lib.rs",
  "deepwell/shell/src/main.rs",
  "deepwell/relation-impl-derive/src/lib.rs",
]);
const ITEM_BLOCKS = new Set(["fn", "struct", "enum", "union", "trait", "impl"]);
const RECURSIVE_BODIES = new Set(["impl", "trait"]);

function fail(message) {
  throw new Error(message);
}

export function deepwellBinaryInputPath(filePath) {
  if (filePath === "rust-toolchain.toml") return true;
  if (!filePath.startsWith("deepwell/")) return false;
  if (DEEPWELL_BINARY_NONINPUT_FILES.has(filePath)) return false;
  if (DEEPWELL_BINARY_NONINPUT_PREFIXES.some((prefix) => filePath.startsWith(prefix))) return false;
  if (filePath.startsWith("deepwell/seeder/")) return embeddedSeederFiles.has(filePath);
  if (filePath.startsWith("deepwell/misc/")) return embeddedMiscFiles.has(filePath);
  if (filePath.startsWith("deepwell/relation-impl-derive/")) {
    return filePath === "deepwell/relation-impl-derive/Cargo.toml"
      || filePath === "deepwell/relation-impl-derive/build.rs"
      || filePath.startsWith("deepwell/relation-impl-derive/src/");
  }
  return true;
}

function isIdentStart(char) {
  return /[A-Za-z_]/u.test(char);
}

function isIdentCont(char) {
  return /[A-Za-z0-9_]/u.test(char);
}

function skipBlockComment(source, index, end) {
  let depth = 0;
  let cursor = index;
  while (cursor < end - 1) {
    if (source[cursor] === "/" && source[cursor + 1] === "*") {
      depth += 1;
      cursor += 2;
      continue;
    }
    if (source[cursor] === "*" && source[cursor + 1] === "/") {
      depth -= 1;
      cursor += 2;
      if (depth === 0) return cursor;
      continue;
    }
    cursor += 1;
  }
  return null;
}

function skipIgnored(source, index, end) {
  let cursor = index;
  while (cursor < end) {
    const char = source[cursor];
    if (char === " " || char === "\t" || char === "\r" || char === "\n") {
      cursor += 1;
      continue;
    }
    if (char === "/" && source[cursor + 1] === "/") {
      while (cursor < end && source[cursor] !== "\n") cursor += 1;
      continue;
    }
    if (char === "/" && source[cursor + 1] === "*") {
      const close = skipBlockComment(source, cursor, end);
      if (close === null) return cursor;
      cursor = close;
      continue;
    }
    break;
  }
  return cursor;
}

function skipPlainString(source, index, end) {
  let cursor = index + 1;
  while (cursor < end) {
    if (source[cursor] === "\\") {
      cursor += 2;
      continue;
    }
    if (source[cursor] === "\n") return null;
    if (source[cursor] === '"') return cursor + 1;
    cursor += 1;
  }
  return null;
}

function skipRawString(source, index, end) {
  let cursor = index;
  let hashes = 0;
  while (cursor < end && source[cursor] === "#") {
    hashes += 1;
    cursor += 1;
  }
  if (source[cursor] !== '"') return null;
  cursor += 1;
  const closer = `"${"#".repeat(hashes)}`;
  const at = source.indexOf(closer, cursor);
  if (at === -1 || at >= end) return null;
  return at + closer.length;
}

function skipCharOrLifetime(source, index, end) {
  const next = source[index + 1];
  if (next === undefined) return null;
  if (/[A-Za-z_]/u.test(next)) {
    let cursor = index + 2;
    while (cursor < end && isIdentCont(source[cursor])) cursor += 1;
    return cursor;
  }
  let cursor = index + 1;
  if (source[cursor] === "\\") {
    cursor += 1;
    if (source[cursor] === "u" && source[cursor + 1] === "{") {
      cursor += 2;
      while (cursor < end && source[cursor] !== "}") cursor += 1;
      if (source[cursor] === "}") cursor += 1;
    } else if (source[cursor] === "x") {
      cursor += 3;
    } else {
      cursor += 1;
    }
  } else {
    cursor += 1;
  }
  if (source[cursor] !== "'") return null;
  return cursor + 1;
}

function trySkipLiteral(source, index, end) {
  const two = source.slice(index, index + 2);
  let contentAt = null;
  let raw = false;
  let byteChar = false;
  if ((two === "br" || two === "cr") && (source[index + 2] === '"' || source[index + 2] === "#")) {
    contentAt = index + 2;
    raw = true;
  } else if (source[index] === "r" && (source[index + 1] === '"' || source[index + 1] === "#")) {
    contentAt = index + 1;
    raw = true;
  } else if ((source[index] === "b" || source[index] === "c") && source[index + 1] === '"') {
    contentAt = index + 1;
  } else if ((source[index] === "b" || source[index] === "c") && source[index + 1] === "'") {
    contentAt = index + 1;
    byteChar = true;
  } else if (source[index] === '"') {
    contentAt = index;
  } else if (source[index] === "'") {
    return skipCharOrLifetime(source, index, end);
  }
  if (contentAt === null) return null;
  if (byteChar) return skipCharOrLifetime(source, contentAt, end);
  return raw ? skipRawString(source, contentAt, end) : skipPlainString(source, contentAt, end);
}

function matchDelim(source, index, end, open, close) {
  let depth = 0;
  let cursor = index;
  while (cursor < end) {
    cursor = skipIgnored(source, cursor, end);
    if (cursor >= end) return null;
    const literal = trySkipLiteral(source, cursor, end);
    if (literal !== null) {
      cursor = literal;
      continue;
    }
    const char = source[cursor];
    cursor += 1;
    if (char === open) depth += 1;
    else if (char === close) {
      depth -= 1;
      if (depth === 0) return cursor;
    }
  }
  return null;
}

function readIdent(source, index, end) {
  if (source.startsWith("r#", index) && isIdentStart(source[index + 2])) {
    let cursor = index + 3;
    while (cursor < end && isIdentCont(source[cursor])) cursor += 1;
    return {text: source.slice(index + 2, cursor), end: cursor};
  }
  if (!isIdentStart(source[index])) return null;
  let cursor = index + 1;
  while (cursor < end && isIdentCont(source[cursor])) cursor += 1;
  return {text: source.slice(index, cursor), end: cursor};
}

function genericOpen(source, index) {
  let cursor = index - 1;
  while (cursor >= 0 && (source[cursor] === " " || source[cursor] === "\t" || source[cursor] === "\n" || source[cursor] === "\r")) cursor -= 1;
  if (cursor < 0) return false;
  return /[A-Za-z0-9_:]/u.test(source[cursor]);
}

function scanDelimiters(source, index, end, mode) {
  const stack = [];
  let cursor = index;
  while (cursor < end) {
    cursor = skipIgnored(source, cursor, end);
    if (cursor >= end) return null;
    const literal = trySkipLiteral(source, cursor, end);
    if (literal !== null) {
      cursor = literal;
      continue;
    }
    const two = source.slice(cursor, cursor + 2);
    if (two === "->" || two === "=>" || two === ">=" || two === "<<") {
      cursor += 2;
      continue;
    }
    if (two === ">>") {
      if (stack.at(-1) === "<" && stack.at(-2) === "<") {
        stack.pop();
        stack.pop();
        cursor += 2;
        continue;
      }
      if (stack.at(-1) === "<") {
        stack.pop();
        cursor += 1;
        continue;
      }
      cursor += 2;
      continue;
    }
    const char = source[cursor];
    if (char === "<") {
      if (stack.every((item) => item === "<") && genericOpen(source, cursor)) stack.push("<");
      cursor += 1;
      continue;
    }
    if (char === ">") {
      if (stack.at(-1) === "<") stack.pop();
      cursor += 1;
      continue;
    }
    if (char === "(" || char === "[" || char === "{") {
      if (char === "{" && stack.length === 0 && mode === "block") {
        const close = matchDelim(source, cursor, end, "{", "}");
        if (close === null) return null;
        return {end: close, body: {start: cursor + 1, end: close - 1}};
      }
      stack.push(char);
      cursor += 1;
      continue;
    }
    if (char === ")" || char === "]" || char === "}") {
      const open = char === ")" ? "(" : char === "]" ? "[" : "{";
      if (stack.at(-1) !== open) return null;
      stack.pop();
      cursor += 1;
      continue;
    }
    if (char === ";" && stack.length === 0) return {end: cursor + 1, body: null};
    cursor += 1;
  }
  return null;
}

function parseAttribute(source, index, end) {
  if (source[index] !== "#" || source[index + 1] !== "[") return null;
  const close = matchDelim(source, index + 1, end, "[", "]");
  if (close === null) return null;
  const inner = source.slice(index + 2, close - 1);
  const compact = inner.replace(/\/\*[\s\S]*?\*\//gu, "").replace(/\/\/[^\n]*/gu, "").replace(/\s+/gu, "");
  let path = null;
  if (compact.startsWith("path=")) {
    const match = inner.match(/\bpath\s*=\s*"([^"]*)"/u);
    path = match ? match[1] : null;
  }
  return {end: close, exactCfgTest: compact === "cfg(test)", path};
}

function parseDoc(source, index, end) {
  if (source.startsWith("///", index) && source[index + 3] !== "/") {
    let cursor = index;
    while (cursor < end && source[cursor] !== "\n") cursor += 1;
    return {end: cursor};
  }
  if (source.startsWith("/**", index) && source[index + 3] !== "/") {
    const close = skipBlockComment(source, index, end);
    if (close === null) return null;
    return {end: close};
  }
  return null;
}

function parseInnerAttr(source, index, end) {
  if (source[index] !== "#" || source[index + 1] !== "!" || source[index + 2] !== "[") return null;
  const close = matchDelim(source, index + 2, end, "[", "]");
  if (close === null) return null;
  return {end: close};
}

function parseMacro(source, index, end) {
  let cursor = skipIgnored(source, index, end);
  const name = readIdent(source, cursor, end);
  if (name) cursor = skipIgnored(source, name.end, end);
  const open = source[cursor];
  const closeChar = open === "(" ? ")" : open === "[" ? "]" : open === "{" ? "}" : null;
  if (closeChar === null) return null;
  const close = matchDelim(source, cursor, end, open, closeChar);
  if (close === null) return null;
  const after = skipIgnored(source, close, end);
  return {kind: "macro", end: source[after] === ";" ? after + 1 : close, inline: false};
}

function parseMod(source, index, end) {
  let cursor = skipIgnored(source, index, end);
  const name = readIdent(source, cursor, end);
  if (!name) return null;
  cursor = skipIgnored(source, name.end, end);
  if (source[cursor] === ";") return {kind: "mod", name: name.text, end: cursor + 1, inline: false};
  if (source[cursor] === "{") {
    const close = matchDelim(source, cursor, end, "{", "}");
    if (close === null) return null;
    return {kind: "mod", name: name.text, end: close, inline: true, body: {start: cursor + 1, end: close - 1}};
  }
  return null;
}

function parseItem(source, index, end) {
  let cursor = index;
  while (cursor < end) {
    cursor = skipIgnored(source, cursor, end);
    if (cursor >= end) return null;
    const ident = readIdent(source, cursor, end);
    if (!ident) return null;
    if (ident.text === "pub") {
      cursor = skipIgnored(source, ident.end, end);
      if (source[cursor] === "(") {
        const close = matchDelim(source, cursor, end, "(", ")");
        if (close === null) return null;
        cursor = close;
      } else {
        cursor = ident.end;
      }
      continue;
    }
    if (ident.text === "unsafe" || ident.text === "async") {
      cursor = ident.end;
      continue;
    }
    if (ident.text === "extern") {
      let after = skipIgnored(source, ident.end, end);
      if (source[after] === '"') {
        const literal = trySkipLiteral(source, after, end);
        if (literal === null) return null;
        after = skipIgnored(source, literal, end);
      }
      if (source[after] === "{") {
        const close = matchDelim(source, after, end, "{", "}");
        if (close === null) return null;
        return {kind: "extern", end: close, inline: true, body: {start: after + 1, end: close - 1}};
      }
      const next = readIdent(source, after, end);
      if (next?.text === "crate") {
        const scanned = scanDelimiters(source, next.end, end, "semi");
        if (!scanned) return null;
        return {kind: "extern-crate", end: scanned.end, inline: false};
      }
      cursor = ident.end;
      continue;
    }
    if (ident.text === "const") {
      const after = skipIgnored(source, ident.end, end);
      const next = readIdent(source, after, end);
      if (next?.text === "fn") {
        cursor = ident.end;
        continue;
      }
      const scanned = scanDelimiters(source, ident.end, end, "semi");
      if (!scanned) return null;
      return {kind: "const", end: scanned.end, inline: false};
    }
    if (ident.text === "static") {
      const scanned = scanDelimiters(source, ident.end, end, "semi");
      if (!scanned) return null;
      return {kind: "static", end: scanned.end, inline: false};
    }
    if (ident.text === "mod") return parseMod(source, ident.end, end);
    if (ITEM_BLOCKS.has(ident.text)) {
      const scanned = scanDelimiters(source, ident.end, end, "block");
      if (!scanned) return null;
      return {
        kind: ident.text,
        end: scanned.end,
        inline: Boolean(scanned.body),
        body: RECURSIVE_BODIES.has(ident.text) ? scanned.body : null,
      };
    }
    if (ident.text === "use" || ident.text === "type") {
      const scanned = scanDelimiters(source, ident.end, end, "semi");
      if (!scanned) return null;
      return {kind: ident.text, end: scanned.end, inline: false};
    }
    let macroCursor = ident.end;
    while (macroCursor < end) {
      const at = skipIgnored(source, macroCursor, end);
      if (source.startsWith("::", at)) {
        const next = readIdent(source, skipIgnored(source, at + 2, end), end);
        if (!next) return null;
        macroCursor = next.end;
        continue;
      }
      if (source[at] === "!") return parseMacro(source, at + 1, end);
      return null;
    }
    return null;
  }
  return null;
}

function walkRustModule(source, start, end, forceTest, spans, modules) {
  let cursor = start;
  while (cursor < end) {
    const mark = cursor;
    cursor = skipIgnored(source, cursor, end);
    if (cursor >= end) return true;
    const inner = parseInnerAttr(source, cursor, end);
    if (inner) {
      if (inner.end <= cursor) return false;
      cursor = inner.end;
      continue;
    }
    const prefixStart = cursor;
    const attributes = [];
    while (cursor < end) {
      const doc = parseDoc(source, cursor, end);
      if (doc) {
        attributes.push({exactCfgTest: false, path: null});
        cursor = skipIgnored(source, doc.end, end);
        continue;
      }
      const attribute = parseAttribute(source, cursor, end);
      if (!attribute) break;
      attributes.push(attribute);
      cursor = skipIgnored(source, attribute.end, end);
    }
    if (cursor >= end) return attributes.length === 0;
    const item = parseItem(source, cursor, end);
    if (!item || item.end <= cursor) return false;
    const testGated = forceTest || attributes.some((attribute) => attribute.exactCfgTest);
    if (item.kind === "mod" && !item.inline) {
      modules.push({
        name: item.name,
        path: attributes.find((attribute) => attribute.path != null)?.path ?? null,
        testGated,
      });
    }
    if (testGated && !forceTest) spans.push({from: prefixStart, to: item.end});
    if (item.body) {
      if (!walkRustModule(source, item.body.start, item.body.end, testGated, spans, modules)) return false;
    }
    cursor = item.end;
    if (cursor <= mark) return false;
  }
  return true;
}

function sourceLines(source) {
  const lines = source.split("\n");
  if (source.endsWith("\n")) lines.pop();
  return lines;
}

function allSourceLines(source) {
  return sourceLines(source).map((text, index) => ({line: index + 1, text}));
}

function retainedLines(source, spans) {
  const lines = sourceLines(source);
  let offset = 0;
  const kept = [];
  for (let index = 0; index < lines.length; index += 1) {
    const text = lines[index];
    const start = offset;
    let covered = false;
    let hasCode = false;
    for (let column = 0; column < text.length; column += 1) {
      const char = text[column];
      if (char === " " || char === "\t" || char === "\r") continue;
      hasCode = true;
      const position = start + column;
      if (!spans.some((span) => span.from <= position && position < span.to)) {
        covered = false;
        hasCode = true;
        break;
      }
      covered = true;
    }
    const blankInside = !hasCode && spans.some((span) => span.from <= start && start < span.to);
    if (!covered && !blankInside) kept.push({line: index + 1, text});
    offset += text.length + 1;
  }
  return kept;
}

function analyzeDeepwellRustSource(source) {
  const spans = [];
  const modules = [];
  const complete = walkRustModule(source, 0, source.length, false, spans, modules);
  if (!complete) return {complete: false, modules: [], lines: allSourceLines(source)};
  return {complete: true, modules, lines: retainedLines(source, spans)};
}

export function deepwellProductionSourceLines(source) {
  return analyzeDeepwellRustSource(source).lines;
}

export function deepwellRustSourceWalksToCompletion(source) {
  return analyzeDeepwellRustSource(source).complete;
}

function dirnamePosix(filePath) {
  const index = filePath.lastIndexOf("/");
  return index === -1 ? "" : filePath.slice(0, index);
}

function normalizeRepoPath(filePath) {
  const parts = [];
  for (const part of filePath.split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") parts.pop();
    else parts.push(part);
  }
  return parts.join("/");
}

function isCrateRoot(filePath) {
  return CRATE_ROOTS.has(filePath) || (filePath.startsWith("deepwell/shell/src/bin/") && filePath.endsWith(".rs"));
}

function moduleFileCandidates(parent, name, pathAttr) {
  const directory = dirnamePosix(parent);
  if (pathAttr !== null) return [normalizeRepoPath(`${directory}/${pathAttr}`)];
  const base = isCrateRoot(parent) || parent.endsWith("/mod.rs")
    ? directory
    : `${directory}/${parent.slice(directory.length + 1, -3)}`;
  return [`${base}/${name}.rs`, `${base}/${name}/mod.rs`];
}

export function deepwellTestOnlyModulePaths(entries) {
  const paths = new Set(entries.map((entry) => entry.path));
  const contents = new Map(entries.filter((entry) => typeof entry.contents === "string").map((entry) => [entry.path, entry.contents]));
  const edges = [];
  for (const [filePath, source] of contents) {
    const analysis = analyzeDeepwellRustSource(source);
    if (!analysis.complete) continue;
    for (const module of analysis.modules) {
      if (module.path === null && module.name === undefined) continue;
      const candidates = moduleFileCandidates(filePath, module.name, module.path).filter((candidate) => paths.has(candidate));
      if (candidates.length !== 1) continue;
      edges.push({from: filePath, to: candidates[0], testGated: module.testGated});
    }
  }
  const production = new Set([...CRATE_ROOTS].filter((filePath) => paths.has(filePath)));
  const queue = [...production];
  while (queue.length > 0) {
    const filePath = queue.pop();
    for (const edge of edges) {
      if (edge.from === filePath && !edge.testGated && !production.has(edge.to)) {
        production.add(edge.to);
        queue.push(edge.to);
      }
    }
  }
  return [...new Set(edges.map((edge) => edge.to).filter((filePath) => !production.has(filePath)))].sort();
}

function hashRustProduction(hash, entry) {
  const lines = deepwellProductionSourceLines(entry.contents);
  hash.update(String(lines.length));
  for (const line of lines) {
    hash.update("\0");
    hash.update(String(line.line));
    hash.update("\0");
    hash.update(line.text);
  }
}

export function deepwellBinaryInputHash(entries) {
  const selected = entries
    .filter((entry) => deepwellBinaryInputPath(entry.path))
    .sort((left, right) => left.path === right.path ? 0 : left.path < right.path ? -1 : 1);
  if (selected.length === 0) fail("deepwell artifact key found no binary inputs");
  const rustEntries = [];
  for (const entry of selected) {
    if (!entry.path.endsWith(".rs")) continue;
    if (typeof entry.contents !== "string") fail(`deepwell rust binary input is missing source text: ${entry.path}`);
    rustEntries.push(entry);
  }
  const testOnly = new Set(deepwellTestOnlyModulePaths(rustEntries));
  const hash = crypto.createHash("sha256");
  // Promotion images compile `cargo build --bin deepwell` with cfg(test) disabled.
  // Omitted cfg(test) items cannot affect that binary. Original line numbers of the
  // remaining lines stay in the key, and a source file the walker cannot finish is
  // hashed whole.
  hash.update("wikijump-deepwell-binary-inputs-v2");
  let counted = 0;
  for (const entry of selected) {
    if (testOnly.has(entry.path)) continue;
    if (!/^[0-7]{6}$/u.test(entry.mode) || !["blob", "commit"].includes(entry.type) || !GIT_OBJECT.test(entry.objectId) || typeof entry.path !== "string" || entry.path.includes("\0")) {
      fail("deepwell binary input entry is invalid");
    }
    counted += 1;
    hash.update("\0").update(entry.path);
    hash.update("\0").update(entry.mode);
    hash.update("\0").update(entry.type);
    if (entry.path.endsWith(".rs")) hashRustProduction(hash, entry);
    else hash.update("\0").update(entry.objectId);
  }
  if (counted === 0) fail("deepwell artifact key found no binary inputs");
  return hash.digest("hex");
}

function gitCatBlobs(sourceRoot, objectIds) {
  const unique = [...new Set(objectIds)];
  if (unique.length === 0) return Promise.resolve(new Map());
  return new Promise((resolve, reject) => {
    const child = spawn(GIT, ["-C", sourceRoot, "cat-file", "--batch"], {stdio: ["pipe", "pipe", "pipe"]});
    const chunks = [];
    let stderr = "";
    child.stdout.on("data", (chunk) => chunks.push(chunk));
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString();
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code !== 0) {
        reject(new Error(`git cat-file failed: ${stderr.trim()}`));
        return;
      }
      const buffer = Buffer.concat(chunks);
      const map = new Map();
      let offset = 0;
      for (const objectId of unique) {
        const headerEnd = buffer.indexOf(0x0a, offset);
        if (headerEnd === -1) {
          reject(new Error("git cat-file header truncated"));
          return;
        }
        const header = buffer.toString("utf8", offset, headerEnd);
        const match = header.match(/^([0-9a-f]{40}) (\S+) (\d+)$/u);
        if (!match || match[1] !== objectId || match[2] !== "blob") {
          reject(new Error(`git cat-file returned ${header} for ${objectId}`));
          return;
        }
        const size = Number(match[3]);
        const start = headerEnd + 1;
        const blobEnd = start + size;
        if (buffer.length < blobEnd + 1) {
          reject(new Error("git cat-file body truncated"));
          return;
        }
        try {
          map.set(objectId, new TextDecoder("utf-8", {fatal: true}).decode(buffer.subarray(start, blobEnd)));
        } catch {
          map.set(objectId, null);
        }
        offset = blobEnd + 1;
      }
      resolve(map);
    });
    child.stdin.end(`${unique.join("\n")}\n`);
  });
}

async function git(sourceRoot, ...args) {
  const {stdout} = await new Promise((resolve, reject) => {
    const child = spawn(GIT, ["-C", sourceRoot, ...args], {stdio: ["ignore", "pipe", "pipe"]});
    const chunks = [];
    let stderr = "";
    child.stdout.on("data", (chunk) => chunks.push(chunk));
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString();
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code !== 0) reject(new Error(stderr.trim() || `git ${args.join(" ")} failed`));
      else resolve({stdout: Buffer.concat(chunks).toString("utf8")});
    });
  });
  return stdout.trim();
}

function parseGitTreeEntries(output) {
  return output.split("\0").filter(Boolean).map((record) => {
    const match = record.match(/^([0-7]{6}) (\S+) ([0-9a-f]{40})\t([\s\S]+)$/u);
    if (!match) fail("git tree output did not parse as recursive ls-tree entries");
    const [, mode, type, objectId, filePath] = match;
    return {mode, type, objectId, path: filePath};
  });
}

export async function deepwellBinaryInputIdentity(sourceRoot) {
  const output = await git(sourceRoot, "ls-tree", "-r", "-z", "HEAD", "--", "deepwell", "rust-toolchain.toml");
  const entries = parseGitTreeEntries(output);
  const rustIds = entries
    .filter((entry) => deepwellBinaryInputPath(entry.path) && entry.path.endsWith(".rs") && entry.type === "blob")
    .map((entry) => entry.objectId);
  const blobs = await gitCatBlobs(sourceRoot, rustIds);
  for (const entry of entries) {
    if (!rustIds.includes(entry.objectId)) continue;
    const contents = blobs.get(entry.objectId);
    if (typeof contents !== "string") fail(`deepwell rust source is not utf-8: ${entry.path}`);
    entry.contents = contents;
  }
  return deepwellBinaryInputHash(entries);
}
