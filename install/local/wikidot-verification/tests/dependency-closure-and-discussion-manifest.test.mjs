import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { parseArgs, usage, main } from "../scripts/dependency-closure-report.mjs";
import {
  canonicalCorpusPayloadJson,
  canonicalDiscussionJson,
  discussionSha256,
} from "../src/corpus-discussion-manifest.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const scriptsDir = path.join(here, "..", "scripts");
const dependencyReportScript = path.join(scriptsDir, "dependency-closure-report.mjs");
const discussionManifestScript = path.join(scriptsDir, "build-corpus-discussion-manifest.mjs");

function tempDir(t, prefix) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function writeFile(filePath, content) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, content);
}

function readJson(filePath) {
  return JSON.parse(fs.readFileSync(filePath, "utf8"));
}

function runScript(script, args) {
  return spawnSync(process.execPath, [script, ...args], {
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
}

function captureLogs(fn) {
  const logs = [];
  const original = console.log;
  console.log = (...values) => logs.push(values.join(" "));
  try {
    const result = fn();
    return { result, logs };
  } finally {
    console.log = original;
  }
}

function writeMockParser(root, version = "1.2.3") {
  const parserPath = path.join(root, "mock-ftml-parser.mjs");
  const statePath = path.join(root, "mock-ftml-state");
  const source = `#!${process.execPath}
import fs from "node:fs";

let input = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk) => {
  input += chunk;
});
process.stdin.on("end", () => {
  if (input.includes("PARSER_FAIL")) {
    process.stderr.write("simulated parser failure\\n");
    process.exit(3);
  }
  if (input.includes("PARSER_BAD_JSON")) {
    process.stdout.write("{not-json");
    return;
  }
  if (input.includes("PARSER_BAD_RESPONSE")) {
    process.stdout.write(JSON.stringify({ftml_version: ${JSON.stringify(version)}}));
    return;
  }
  if (input.includes("PARSER_BAD_PAGE_REF")) {
    process.stdout.write(JSON.stringify({
      ftml_version: ${JSON.stringify(version)},
      includes: [{"page-ref": {site: "scp-wiki"}}],
    }));
    return;
  }
  let currentVersion = ${JSON.stringify(version)};
  if (input.includes("PARSER_VERSION_CHANGE")) {
    if (fs.existsSync(${JSON.stringify(statePath)})) {
      currentVersion = "9.9.9";
    } else {
      fs.writeFileSync(${JSON.stringify(statePath)}, "seen");
    }
  }
  const includes = [];
  for (const match of input.matchAll(/PARSER_INCLUDE:([^:\\s]+):(\\S+)/gu)) {
    includes.push({"page-ref": {site: match[1], page: match[2]}, variables: {lang: "en"}});
  }
  for (const match of input.matchAll(/PARSER_LOCAL_INCLUDE:(\\S+)/gu)) {
    includes.push({"page-ref": {page: match[1]}});
  }
  process.stdout.write(JSON.stringify({ftml_version: currentVersion, includes}));
});
`;
  fs.writeFileSync(parserPath, source, { mode: 0o755 });
  return parserPath;
}

function writeInventory(filePath, rows) {
  writeFile(filePath, JSON.stringify({ rows }, null, 2));
}

function writeSources(root, entries) {
  const paths = {};
  for (const [name, content] of Object.entries(entries)) {
    const sourcePath = path.join(root, `${name}.wikitext`);
    writeFile(sourcePath, content);
    paths[name] = sourcePath;
  }
  return paths;
}

function replaceOption(args, option, value) {
  const copy = [...args];
  const index = copy.indexOf(option);
  assert.notEqual(index, -1);
  copy[index + 1] = value;
  return copy;
}

test("dependency closure argument parser handles defaults, options and help", () => {
  assert.deepEqual(
    parseArgs(["--inventory", "inventory.json", "--slug-file", "slugs.txt", "--output-dir", "out"]),
    {
      inventory: "inventory.json",
      slugFile: "slugs.txt",
      outputDir: "out",
      family: null,
      maxDepth: 8,
      ftmlParser: null,
    },
  );
  assert.deepEqual(
    parseArgs([
      "--inventory",
      "inventory.json",
      "--slug-file",
      "slugs.txt",
      "--output-dir",
      "out",
      "--family",
      "EN",
      "--max-depth",
      "3",
      "--ftml-parser",
      "/bin/ftml-include-refs",
    ]),
    {
      inventory: "inventory.json",
      slugFile: "slugs.txt",
      outputDir: "out",
      family: "EN",
      maxDepth: 3,
      ftmlParser: "/bin/ftml-include-refs",
    },
  );
  assert.deepEqual(parseArgs(["--help"]), { help: true });
  assert.deepEqual(parseArgs(["-h"]), { help: true });
});

test("dependency closure argument parser rejects unknown and incomplete options", () => {
  assert.throws(() => parseArgs(["--bogus", "value"]), /Unknown argument: --bogus/);
  assert.throws(() => parseArgs([]), /--inventory is required/);
  assert.throws(() => parseArgs(["--inventory", "inventory.json"]), /--slug-file is required/);
  assert.throws(
    () => parseArgs(["--inventory", "inventory.json", "--slug-file", "slugs.txt"]),
    /--output-dir is required/,
  );
});

test("dependency closure usage and help path describe options without reading inputs", () => {
  const usageText = usage();
  assert.match(usageText, /^Usage: dependency-closure-report\.mjs /);
  for (const flag of [
    "--inventory",
    "--slug-file",
    "--output-dir",
    "--family",
    "--max-depth",
    "--ftml-parser",
  ]) {
    assert.ok(usageText.includes(flag));
  }
  const { result, logs } = captureLogs(() => main(["--help"]));
  assert.equal(result, 0);
  assert.deepEqual(logs, [usageText]);
});

test("dependency closure CLI maps argument and inventory errors to exit code 2", (t) => {
  const root = tempDir(t, "dependency-closure-errors-");
  const unknown = runScript(dependencyReportScript, ["--unknown", "value"]);
  assert.equal(unknown.status, 2);
  assert.match(unknown.stderr, /Unknown argument: --unknown/);

  const missingRequired = runScript(dependencyReportScript, []);
  assert.equal(missingRequired.status, 2);
  assert.match(missingRequired.stderr, /--inventory is required/);

  const slugFile = path.join(root, "slugs.txt");
  writeFile(slugFile, "page\n");
  const invalidInventory = path.join(root, "invalid-inventory.json");
  writeFile(invalidInventory, JSON.stringify({ rows: {} }));
  const badShape = runScript(dependencyReportScript, [
    "--inventory",
    invalidInventory,
    "--slug-file",
    slugFile,
    "--output-dir",
    path.join(root, "out"),
  ]);
  assert.equal(badShape.status, 2);
  assert.match(badShape.stderr, /inventory has no rows array/);

  const malformedInventory = path.join(root, "malformed-inventory.json");
  writeFile(malformedInventory, "{");
  const malformed = runScript(dependencyReportScript, [
    "--inventory",
    malformedInventory,
    "--slug-file",
    slugFile,
    "--output-dir",
    path.join(root, "out"),
  ]);
  assert.equal(malformed.status, 2);
  assert.match(malformed.stderr, /JSON/);
});

test("dependency closure report without parser writes page reports, summary and exits 2", (t) => {
  const root = tempDir(t, "dependency-closure-report-");
  const sources = writeSources(root, {
    scp001: [
      "[[include component:box]]",
      "[[module ListPages]]",
      '<img src="/local--files/scp-001/photo.png">',
    ].join("\n"),
    box: "[[include :scp-wiki:theme:plain]]",
    plain: "plain theme",
  });
  const inventoryPath = path.join(root, "inventory.json");
  writeInventory(inventoryPath, [
    {
      local_site: "scp-wiki",
      slug: "scp-001",
      fixture_id: "EN:scp-001",
      family: "EN",
      source_artifact: sources.scp001,
    },
    {
      local_site: "scp-wiki",
      slug: "component:box",
      fixture_id: "EN:component:box",
      family: "EN",
      source_artifact: sources.box,
    },
    {
      local_site: "scp-wiki",
      slug: "theme:plain",
      fixture_id: "EN:theme:plain",
      family: "EN",
      source_artifact: sources.plain,
    },
    {
      local_site: "scp-wiki",
      slug: "missing-source",
      fixture_id: "EN:missing-source",
      family: "EN",
      source_artifact: path.join(root, "does-not-exist.wikitext"),
    },
  ]);
  const slugFile = path.join(root, "slugs.txt");
  writeFile(slugFile, "  scp-001  \n\nEN:component:box\nmissing-source\nabsent\n");
  const outputDir = path.join(root, "out");
  const { result, logs } = captureLogs(() =>
    main([
      "--inventory",
      inventoryPath,
      "--slug-file",
      slugFile,
      "--output-dir",
      outputDir,
    ]),
  );

  assert.equal(result, 2);
  assert.equal(logs.length, 1);
  const summary = JSON.parse(logs[0]);
  assert.deepEqual(readJson(path.join(outputDir, "closure-summary.json")), summary);
  assert.deepEqual(summary, {
    page_count: 3,
    status_counts: { parser_unverified: 2, out_of_bundle: 1 },
    unclassified_out_of_bundle: 0,
    exit_code: 2,
    parser_authoritative: false,
    ftml_version: null,
    slugs_not_in_inventory: ["absent"],
    registry_collisions: 0,
  });
  assert.equal(fs.existsSync(path.join(outputDir, "registry-collisions.json")), false);

  const report = readJson(path.join(outputDir, "pages", "EN_scp-001.json"));
  assert.equal(report.fixture_id, "EN:scp-001");
  assert.equal(report.status, "parser_unverified");
  assert.equal(report.parser_authoritative, false);
  assert.deepEqual(report.dependencies.in_bundle, ["EN:theme:plain", "EN:component:box"]);
  assert.deepEqual(report.import_order, ["EN:theme:plain", "EN:component:box", "EN:scp-001"]);
  assert.deepEqual(report.data_modules, ["listpages"]);
  assert.deepEqual(report.dependencies.missing_files, [
    { page: "scp-001", file: "photo.png", site: "scp-wiki" },
  ]);
  assert.equal(report.dependencies.include_edges.length, 2);

  const componentReport = readJson(path.join(outputDir, "pages", "EN_component_box.json"));
  assert.equal(componentReport.status, "parser_unverified");
  assert.deepEqual(componentReport.dependencies.in_bundle, ["EN:theme:plain"]);

  const unreadableReport = readJson(path.join(outputDir, "pages", "EN_missing-source.json"));
  assert.equal(unreadableReport.status, "out_of_bundle");
  assert.deepEqual(unreadableReport.dependencies.out_of_bundle, [
    { dependency: "EN:missing-source", kind: "source-unreadable" },
  ]);
});

test("dependency closure without parser still exits 2 when all slugs resolve", (t) => {
  const root = tempDir(t, "dependency-closure-no-parser-");
  const source = path.join(root, "page.wikitext");
  writeFile(source, "plain page source");
  const inventoryPath = path.join(root, "inventory.json");
  writeInventory(inventoryPath, [
    {
      local_site: "scp-wiki",
      slug: "plain-page",
      fixture_id: "EN:plain-page",
      source_artifact: source,
    },
  ]);
  const slugFile = path.join(root, "slugs.txt");
  writeFile(slugFile, "plain-page\n");
  const outputDir = path.join(root, "out");
  const { result, logs } = captureLogs(() =>
    main(["--inventory", inventoryPath, "--slug-file", slugFile, "--output-dir", outputDir]),
  );
  assert.equal(result, 2);
  const summary = JSON.parse(logs[0]);
  assert.equal(summary.exit_code, 2);
  assert.equal(summary.parser_authoritative, false);
  assert.equal(summary.ftml_version, null);
  assert.deepEqual(summary.slugs_not_in_inventory, []);
  assert.deepEqual(summary.status_counts, { parser_unverified: 1 });
});

test("dependency closure accepts bare inventories, fullname lookups and source_path fallback", (t) => {
  const root = tempDir(t, "dependency-closure-fallback-");
  const parserPath = writeMockParser(root);
  const source = path.join(root, "jp-page.wikitext");
  writeFile(source, "parser owns this source");
  const inventoryPath = path.join(root, "inventory.json");
  writeFile(
    inventoryPath,
    JSON.stringify([
      {
        source_site: "scp-jp",
        fullname: "jp-page",
        source_path: source,
      },
    ]),
  );
  const slugFile = path.join(root, "slugs.txt");
  writeFile(slugFile, "jp-page\n");
  const outputDir = path.join(root, "out");
  const { result, logs } = captureLogs(() =>
    main([
      "--inventory",
      inventoryPath,
      "--slug-file",
      slugFile,
      "--output-dir",
      outputDir,
      "--ftml-parser",
      parserPath,
    ]),
  );
  assert.equal(result, 0);
  const summary = JSON.parse(logs[0]);
  assert.equal(summary.page_count, 1);
  assert.equal(summary.parser_authoritative, true);
  assert.equal(summary.ftml_version, "1.2.3");
  assert.deepEqual(summary.status_counts, { closure_complete: 1 });
  const report = readJson(path.join(outputDir, "pages", "scp-jp_jp-page.json"));
  assert.equal(report.fixture_id, "scp-jp:jp-page");
  assert.equal(report.status, "closure_complete");
  assert.equal(report.parser_authoritative, true);
});

test("dependency closure filters rows by family and records registry collisions", (t) => {
  const root = tempDir(t, "dependency-closure-family-");
  const parserPath = writeMockParser(root);
  const sources = writeSources(root, {
    entry: "PARSER_INCLUDE:scp-wiki:shared",
    sharedEn: "english shared source",
    sharedJp: "japanese shared source",
  });
  const inventoryPath = path.join(root, "inventory.json");
  writeInventory(inventoryPath, [
    {
      local_site: "scp-wiki",
      slug: "shared",
      fixture_id: "JP:shared",
      family: "JP",
      source_artifact: sources.sharedJp,
    },
    {
      local_site: "scp-wiki",
      slug: "shared",
      fixture_id: "EN:shared",
      family: "EN",
      source_artifact: sources.sharedEn,
    },
    {
      local_site: "scp-wiki",
      slug: "entry",
      fixture_id: "EN:entry",
      family: "EN",
      source_artifact: sources.entry,
    },
  ]);
  const slugFile = path.join(root, "slugs.txt");
  writeFile(slugFile, "entry\n");
  const outputDir = path.join(root, "out");
  const { result, logs } = captureLogs(() =>
    main([
      "--inventory",
      inventoryPath,
      "--slug-file",
      slugFile,
      "--output-dir",
      outputDir,
      "--family",
      "EN",
      "--ftml-parser",
      parserPath,
    ]),
  );
  assert.equal(result, 0);
  const summary = JSON.parse(logs[0]);
  assert.equal(summary.registry_collisions, 1);
  assert.equal(summary.ftml_version, "1.2.3");
  assert.deepEqual(readJson(path.join(outputDir, "registry-collisions.json")), [
    { key: "scp-wiki:shared", kept: "EN:shared", dropped: "JP:shared" },
  ]);
  const report = readJson(path.join(outputDir, "pages", "EN_entry.json"));
  assert.equal(report.status, "closure_complete");
  assert.deepEqual(report.dependencies.in_bundle, ["EN:shared"]);

  const filteredSlugFile = path.join(root, "filtered-slugs.txt");
  writeFile(filteredSlugFile, "JP:shared\n");
  const filteredOutputDir = path.join(root, "out-filtered");
  const { result: filteredResult, logs: filteredLogs } = captureLogs(() =>
    main([
      "--inventory",
      inventoryPath,
      "--slug-file",
      filteredSlugFile,
      "--output-dir",
      filteredOutputDir,
      "--family",
      "EN",
      "--ftml-parser",
      parserPath,
    ]),
  );
  assert.equal(filteredResult, 2);
  const filteredSummary = JSON.parse(filteredLogs[0]);
  assert.deepEqual(filteredSummary.slugs_not_in_inventory, ["JP:shared"]);
  assert.equal(filteredSummary.page_count, 0);
});

test("dependency closure parser-backed reports preserve include edges and variables", (t) => {
  const root = tempDir(t, "dependency-closure-parser-");
  const parserPath = writeMockParser(root);
  const sources = writeSources(root, {
    page: [
      "PARSER_INCLUDE:scp-wiki:component:box",
      "[[module ListPages]]",
      '<img src="/local--files/scp-001/photo.png">',
    ].join("\n"),
    box: "PARSER_LOCAL_INCLUDE:theme:local",
    local: "local theme source",
  });
  const inventoryPath = path.join(root, "inventory.json");
  writeInventory(inventoryPath, [
    {
      local_site: "scp-wiki",
      slug: "scp-001",
      fixture_id: "EN:scp-001",
      source_artifact: sources.page,
    },
    {
      local_site: "scp-wiki",
      slug: "component:box",
      fixture_id: "EN:component:box",
      source_artifact: sources.box,
    },
    {
      local_site: "scp-wiki",
      slug: "theme:local",
      fixture_id: "EN:theme:local",
      source_artifact: sources.local,
    },
  ]);
  const slugFile = path.join(root, "slugs.txt");
  writeFile(slugFile, "scp-001\n");
  const outputDir = path.join(root, "out");
  const { result, logs } = captureLogs(() =>
    main([
      "--inventory",
      inventoryPath,
      "--slug-file",
      slugFile,
      "--output-dir",
      outputDir,
      "--ftml-parser",
      parserPath,
    ]),
  );
  assert.equal(result, 0);
  const summary = JSON.parse(logs[0]);
  assert.deepEqual(summary, {
    page_count: 1,
    status_counts: { closure_complete: 1 },
    unclassified_out_of_bundle: 0,
    exit_code: 0,
    parser_authoritative: true,
    ftml_version: "1.2.3",
    slugs_not_in_inventory: [],
    registry_collisions: 0,
  });
  const report = readJson(path.join(outputDir, "pages", "EN_scp-001.json"));
  assert.equal(report.status, "closure_complete");
  assert.equal(report.parser_authoritative, true);
  assert.deepEqual(report.dependencies.in_bundle, ["EN:theme:local", "EN:component:box"]);
  assert.deepEqual(report.dependencies.include_edges, [
    {
      source: "scp-wiki:scp-001",
      target: "scp-wiki:component:box",
      variables: { lang: "en" },
    },
    {
      source: "scp-wiki:component:box",
      target: "scp-wiki:theme:local",
      variables: {},
    },
  ]);
  assert.deepEqual(report.dependencies.missing_files, [
    { page: "scp-001", file: "photo.png", site: "scp-wiki" },
  ]);
  assert.deepEqual(report.data_modules, ["listpages"]);
  assert.deepEqual(report.import_order, [
    "EN:theme:local",
    "EN:component:box",
    "EN:scp-001",
  ]);
});

test("dependency closure enforces max depth through the parser", (t) => {
  const root = tempDir(t, "dependency-closure-max-depth-");
  const parserPath = writeMockParser(root);
  const sources = writeSources(root, {
    a: "PARSER_INCLUDE:scp-wiki:b",
    b: "PARSER_INCLUDE:scp-wiki:c",
    c: "leaf source",
  });
  const inventoryPath = path.join(root, "inventory.json");
  writeInventory(inventoryPath, [
    { local_site: "scp-wiki", slug: "a", fixture_id: "EN:a", source_artifact: sources.a },
    { local_site: "scp-wiki", slug: "b", fixture_id: "EN:b", source_artifact: sources.b },
    { local_site: "scp-wiki", slug: "c", fixture_id: "EN:c", source_artifact: sources.c },
  ]);
  const slugFile = path.join(root, "slugs.txt");
  writeFile(slugFile, "a\n");
  const outputDir = path.join(root, "out");
  const { result, logs } = captureLogs(() =>
    main([
      "--inventory",
      inventoryPath,
      "--slug-file",
      slugFile,
      "--output-dir",
      outputDir,
      "--max-depth",
      "0",
      "--ftml-parser",
      parserPath,
    ]),
  );
  assert.equal(result, 0);
  const summary = JSON.parse(logs[0]);
  assert.equal(summary.exit_code, 0);
  assert.deepEqual(summary.status_counts, { out_of_bundle: 1 });
  const report = readJson(path.join(outputDir, "pages", "EN_a.json"));
  assert.equal(report.status, "out_of_bundle");
  assert.deepEqual(report.dependencies.out_of_bundle, [
    { dependency: "scp-wiki:b", kind: "max-depth-exceeded" },
  ]);
});

test("dependency closure parser failures surface structural errors without summary", (t) => {
  const root = tempDir(t, "dependency-closure-parser-errors-");
  const parserPath = writeMockParser(root);
  const boxSource = path.join(root, "box.wikitext");
  writeFile(boxSource, "PARSER_VERSION_CHANGE");
  const cases = [
    {
      source: "PARSER_FAIL",
      check: (error) =>
        /FTML include parser failed \(3\): simulated parser failure/.test(error.message),
    },
    {
      source: "PARSER_BAD_JSON",
      check: (error) => error instanceof SyntaxError,
    },
    {
      source: "PARSER_BAD_RESPONSE",
      check: (error) =>
        /FTML include parser returned an invalid response/.test(error.message),
    },
    {
      source: "PARSER_BAD_PAGE_REF",
      check: (error) =>
        /FTML include parser returned an invalid page reference/.test(error.message),
    },
    {
      source: "PARSER_VERSION_CHANGE PARSER_INCLUDE:scp-wiki:component:box",
      check: (error) =>
        /FTML include parser version changed during closure resolution/.test(error.message),
    },
  ];
  for (const [index, item] of cases.entries()) {
    const sourcePath = path.join(root, `root-${index}.wikitext`);
    writeFile(sourcePath, item.source);
    const inventoryPath = path.join(root, `inventory-${index}.json`);
    writeInventory(inventoryPath, [
      {
        local_site: "scp-wiki",
        slug: "root",
        fixture_id: "EN:root",
        source_artifact: sourcePath,
      },
      {
        local_site: "scp-wiki",
        slug: "component:box",
        fixture_id: "EN:component:box",
        source_artifact: boxSource,
      },
    ]);
    const slugFile = path.join(root, `slugs-${index}.txt`);
    writeFile(slugFile, "root\n");
    const outputDir = path.join(root, `out-${index}`);
    assert.throws(
      () =>
        main([
          "--inventory",
          inventoryPath,
          "--slug-file",
          slugFile,
          "--output-dir",
          outputDir,
          "--ftml-parser",
          parserPath,
        ]),
      item.check,
    );
    assert.equal(fs.existsSync(path.join(outputDir, "closure-summary.json")), false);
  }
});

function createDiscussionFixture(root, options = {}) {
  const corpusRoot = path.join(root, "corpus");
  const branch = options.branch ?? "en";
  const slug = options.slug ?? "ordinary-page";
  const entity = options.entity ?? "12345678-1234-4234-8234-123456789abc";
  const runId = options.runId ?? "run-1";
  const sourceSite = "source-site";
  const siteId = 1000000001;
  const pageId = 3000000001;
  const sourceReference = "https://source-site.wikidot.com/forum/t-401/example";
  const prefix = "<script>WIKIREQUEST.info.siteId = 101;</script>";
  const pageDom = Buffer.from(
    `${prefix}<a id="discuss-button" href="/forum/t-401/example">Discuss (2)</a>`,
  );
  const threadDocument = Buffer.from(
    `${prefix}<div class="forum-breadcrumbs"><a href="/forum/c-301/pages">Discussions / Pages</a></div><script>WIKIDOT.forumThreadId = 401;</script>`,
  );
  const forumVisibleDocument = Buffer.from(
    `${prefix}<div class="forum-group"><div class="head"><div class="title">Discussions</div><div class="description"></div></div><table><tr><td><a href="/forum/c-301/pages">Pages</a><div class="description">Public pages</div></td></tr></table></div>`,
  );
  const forumAllDocument = Buffer.from(forumVisibleDocument);

  const pageDir = path.join(corpusRoot, branch, "pages", slug);
  const entityPath = path.join(pageDir, "entity_id.txt");
  const pageMetaPath = path.join(pageDir, "meta.json");
  writeFile(entityPath, `${entity}\n`);
  writeFile(pageMetaPath, JSON.stringify({ fullname: slug, comments: 2 }, null, 2));

  const documentsDir = path.join(root, "documents");
  const docPaths = {
    pageDom: path.join(documentsDir, "page-dom.html"),
    threadDocument: path.join(documentsDir, "thread.html"),
    forumVisible: path.join(documentsDir, "forum-visible.html"),
    forumAll: path.join(documentsDir, "forum-all.html"),
  };
  writeFile(docPaths.pageDom, pageDom);
  writeFile(docPaths.threadDocument, threadDocument);
  writeFile(docPaths.forumVisible, forumVisibleDocument);
  writeFile(docPaths.forumAll, forumAllDocument);

  const user = {
    type: "User",
    id: 201,
    name: "First User",
    slug: "first-user",
  };
  const observation = {
    source_site: sourceSite,
    source_site_id: 101,
    source_document_sha256: discussionSha256(threadDocument),
    observed_at: "2026-10-12T00:00:00Z",
    thread: {
      id: 401,
      title: "Example",
      description: "Page discussion",
      post_count: 2,
      created_at: "2026-01-01T00:00:00Z",
      created_by: { type: "WikidotUser", id: null, name: "Wikidot" },
    },
    posts: [501, 502].map((id, index) => ({
      id,
      parent_id: index ? 501 : null,
      created_at: "2026-01-01T00:00:00Z",
      title: "Example",
      rendered_html: '<div class="content"><p>Body</p></div>',
      created_by: user,
      edited_at: null,
      edited_by: null,
    })),
  };
  const observationPath = path.join(documentsDir, "observation.json");
  writeFile(observationPath, JSON.stringify(observation, null, 2));

  const membership = {
    complete: true,
    post_ids: [501, 502],
    unconfirmed_post_ids: [],
    run_id: runId,
  };
  const membershipPath = path.join(
    corpusRoot,
    branch,
    "posts",
    "pages",
    entity,
    "current.json",
  );
  writeFile(membershipPath, JSON.stringify(membership, null, 2));

  const posts = [501, 502].map((id, index) => {
    const payload = {
      id,
      status: "active",
      fullname: slug,
      reply_to: index ? 501 : null,
      created_at: "2026-01-01T00:00:00Z",
      title: "Example",
      html: "<p>Body</p>",
      content: "Body",
    };
    const hash = discussionSha256(canonicalCorpusPayloadJson(payload));
    const currentPath = path.join(
      corpusRoot,
      branch,
      "posts",
      "by-id",
      String(id),
      "current.json",
    );
    const snapshotPath = path.join(
      corpusRoot,
      branch,
      "posts",
      "by-id",
      String(id),
      "snapshots",
      `${hash}.json`,
    );
    writeFile(
      currentPath,
      JSON.stringify(
        { ...payload, payload_sha256: `sha256:${hash}`, run_id: runId },
        null,
        2,
      ),
    );
    writeFile(snapshotPath, JSON.stringify({ payload }, null, 2));
    return {
      id,
      hash,
      currentPath,
      snapshotPath,
      capture: { post_id: id, payload_sha256: hash, run_id: runId },
    };
  });

  const outputPath = path.join(root, "discussion-manifest.json");
  const args = [
    "--corpus-root",
    corpusRoot,
    "--branch",
    branch,
    "--slug",
    slug,
    "--source-site",
    sourceSite,
    "--page-dom",
    docPaths.pageDom,
    "--thread-document",
    docPaths.threadDocument,
    "--forum-visible-document",
    docPaths.forumVisible,
    "--forum-all-document",
    docPaths.forumAll,
    "--observation",
    observationPath,
    "--source-reference",
    sourceReference,
    "--site-id",
    String(siteId),
    "--page-id",
    String(pageId),
    "--output",
    outputPath,
  ];
  return {
    root,
    corpusRoot,
    branch,
    slug,
    entity,
    sourceSite,
    siteId,
    pageId,
    runId,
    pageDir,
    entityPath,
    pageMetaPath,
    observation,
    observationPath,
    membership,
    membershipPath,
    posts,
    documents: { pageDom, threadDocument, forumVisibleDocument, forumAllDocument },
    sourceReference,
    outputPath,
    args,
  };
}

test("discussion manifest CLI writes a verified manifest with safe permissions", (t) => {
  const root = tempDir(t, "discussion-manifest-");
  const fixture = createDiscussionFixture(root);
  const result = runScript(discussionManifestScript, fixture.args);
  assert.equal(result.status, 0, result.stderr);
  const stdout = JSON.parse(result.stdout.trim());
  const manifestText = fs.readFileSync(fixture.outputPath, "utf8");
  assert.equal(manifestText.endsWith("\n"), true);
  const manifest = JSON.parse(manifestText);

  assert.equal(stdout.output, path.resolve(fixture.outputPath));
  assert.equal(stdout.posts, 2);
  assert.equal(stdout.actors, 1);
  assert.equal(stdout.source_thread_id, 401);
  assert.equal(stdout.evidence_sha256, manifest.params.source.evidence_sha256);
  assert.equal(manifest.schema, "wikijump.corpus_discussion_import_manifest.v1");
  assert.equal(manifest.params.site_id, fixture.siteId);
  assert.equal(manifest.params.page_id, fixture.pageId);
  assert.equal(manifest.params.source.site, fixture.sourceSite);
  assert.equal(manifest.params.source.fullname, fixture.slug);
  assert.equal(manifest.params.source.reference, fixture.sourceReference);
  assert.equal(manifest.params.source.observed_at, "2026-10-12T00:00:00.000Z");
  assert.equal(manifest.params.source.thread.id, 401);
  assert.deepEqual(manifest.params.source.thread.creator, { type: "system" });
  assert.deepEqual(
    manifest.params.source.posts.map((post) => [post.id, post.parent_id]),
    [
      [501, null],
      [502, 501],
    ],
  );
  assert.equal(manifest.params.source.actors.length, 1);
  assert.equal(manifest.evidence.corpus_branch, fixture.branch);
  assert.equal(manifest.evidence.corpus_entity_id, fixture.entity);
  assert.equal(manifest.evidence.membership_run_id, fixture.runId);
  assert.deepEqual(
    manifest.evidence.post_captures,
    fixture.posts.map((post) => post.capture),
  );
  assert.equal(
    manifest.evidence.page_dom_sha256,
    discussionSha256(fixture.documents.pageDom),
  );
  assert.equal(
    manifest.evidence.thread_document_sha256,
    discussionSha256(fixture.documents.threadDocument),
  );
  assert.equal(
    manifest.evidence.forum_visible_document_sha256,
    discussionSha256(fixture.documents.forumVisibleDocument),
  );
  assert.equal(
    manifest.evidence.forum_all_document_sha256,
    discussionSha256(fixture.documents.forumAllDocument),
  );
  assert.equal(
    manifest.evidence.observation_sha256,
    discussionSha256(canonicalDiscussionJson(fixture.observation)),
  );
  assert.equal(fs.statSync(fixture.outputPath).mode & 0o777, 0o600);
});

test("discussion manifest CLI refuses to overwrite an existing output", (t) => {
  const root = tempDir(t, "discussion-manifest-overwrite-");
  const fixture = createDiscussionFixture(root);
  writeFile(fixture.outputPath, "keep\n");
  const result = runScript(discussionManifestScript, fixture.args);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /EEXIST/);
  assert.equal(fs.readFileSync(fixture.outputPath, "utf8"), "keep\n");
});

test("discussion manifest CLI rejects malformed argument lists", (t) => {
  const root = tempDir(t, "discussion-manifest-args-");
  const fixture = createDiscussionFixture(root);

  const odd = runScript(discussionManifestScript, ["--corpus-root"]);
  assert.notEqual(odd.status, 0);
  assert.match(odd.stderr, /Every argument needs an explicit value/);

  const incomplete = runScript(discussionManifestScript, [
    "--corpus-root",
    fixture.corpusRoot,
    "--branch",
    fixture.branch,
  ]);
  assert.notEqual(incomplete.status, 0);
  assert.match(
    incomplete.stderr,
    /Required arguments: --corpus-root --branch --slug --source-site --page-dom --thread-document --forum-visible-document --forum-all-document --observation --source-reference --site-id --page-id --output/,
  );

  const unknown = runScript(discussionManifestScript, [...fixture.args, "--extra", "value"]);
  assert.notEqual(unknown.status, 0);
  assert.match(unknown.stderr, /Required arguments:/);

  const emptyValue = runScript(
    discussionManifestScript,
    replaceOption(fixture.args, "--branch", ""),
  );
  assert.notEqual(emptyValue.status, 0);
  assert.match(emptyValue.stderr, /Required arguments:/);
  assert.equal(fs.existsSync(fixture.outputPath), false);
});

test("discussion manifest CLI rejects unsafe corpus path components", (t) => {
  const root = tempDir(t, "discussion-manifest-paths-");
  const fixture = createDiscussionFixture(root);
  for (const option of ["--slug", "--branch"]) {
    for (const value of [".", "..", "nested/page", "nested\\page"]) {
      const result = runScript(
        discussionManifestScript,
        replaceOption(fixture.args, option, value),
      );
      assert.notEqual(result.status, 0);
      assert.match(result.stderr, /Invalid corpus path component/);
      assert.equal(fs.existsSync(fixture.outputPath), false);
    }
  }
});

test("discussion manifest CLI rejects invalid corpus entity UUIDs", (t) => {
  const root = tempDir(t, "discussion-manifest-entity-");
  const fixture = createDiscussionFixture(root);
  for (const value of [
    "NOT-A-UUID",
    "12345678-1234-4234-8234-123456789ABC",
    "12345678123442348234123456789abc",
  ]) {
    writeFile(fixture.entityPath, `${value}\n`);
    const result = runScript(discussionManifestScript, fixture.args);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Invalid corpus entity UUID/);
    assert.equal(fs.existsSync(fixture.outputPath), false);
  }
});

test("discussion manifest CLI rejects invalid source post IDs", (t) => {
  const root = tempDir(t, "discussion-manifest-post-ids-");
  const fixture = createDiscussionFixture(root);
  for (const value of [0, -1, 1.5, "502", Number.MAX_SAFE_INTEGER + 1]) {
    writeFile(
      fixture.membershipPath,
      JSON.stringify({ ...fixture.membership, post_ids: [501, value] }, null, 2),
    );
    const result = runScript(discussionManifestScript, fixture.args);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Invalid source post ID/);
    assert.equal(fs.existsSync(fixture.outputPath), false);
  }
});

test("discussion manifest CLI requires immutable capture identities", (t) => {
  const root = tempDir(t, "discussion-manifest-identity-");
  const fixture = createDiscussionFixture(root);
  const currentPath = fixture.posts[0].currentPath;
  const original = readJson(currentPath);
  for (const mutate of [
    (current) => {
      delete current.payload_sha256;
    },
    (current) => {
      current.payload_sha256 = "sha256:not-a-hash";
    },
    (current) => {
      current.payload_sha256 = fixture.posts[0].hash.toUpperCase();
    },
  ]) {
    const current = structuredClone(original);
    mutate(current);
    writeFile(currentPath, JSON.stringify(current, null, 2));
    const result = runScript(discussionManifestScript, fixture.args);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Post 501 lacks immutable capture identity/);
    assert.equal(fs.existsSync(fixture.outputPath), false);
  }
});

test("discussion manifest CLI rejects tampered immutable payload captures", (t) => {
  const root = tempDir(t, "discussion-manifest-hash-");
  const fixture = createDiscussionFixture(root);
  const snapshotPath = fixture.posts[0].snapshotPath;
  const snapshot = readJson(snapshotPath);
  snapshot.payload.title = "Tampered";
  writeFile(snapshotPath, JSON.stringify(snapshot, null, 2));
  const result = runScript(discussionManifestScript, fixture.args);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /Post 501 immutable payload hash mismatch/);
  assert.equal(fs.existsSync(fixture.outputPath), false);
});

test("discussion manifest CLI rejects current projections that differ from captures", (t) => {
  const root = tempDir(t, "discussion-manifest-projection-");
  const fixture = createDiscussionFixture(root);
  const currentPath = fixture.posts[0].currentPath;
  const current = readJson(currentPath);
  current.title = "Changed";
  writeFile(currentPath, JSON.stringify(current, null, 2));
  const result = runScript(discussionManifestScript, fixture.args);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /Post 501 current projection differs from its immutable capture/);
  assert.equal(fs.existsSync(fixture.outputPath), false);
});

test("discussion manifest CLI surfaces manifest validation failures without output", (t) => {
  const root = tempDir(t, "discussion-manifest-validation-");
  const fixture = createDiscussionFixture(root);
  writeFile(
    fixture.membershipPath,
    JSON.stringify({ ...fixture.membership, complete: false }, null, 2),
  );
  const result = runScript(discussionManifestScript, fixture.args);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /discussion import: corpus post membership is incomplete/);
  assert.equal(fs.existsSync(fixture.outputPath), false);
});

test("discussion manifest CLI fails closed when a capture file is missing", (t) => {
  const root = tempDir(t, "discussion-manifest-missing-");
  const fixture = createDiscussionFixture(root);
  fs.rmSync(fixture.posts[1].snapshotPath);
  const result = runScript(discussionManifestScript, fixture.args);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /ENOENT/);
  assert.equal(fs.existsSync(fixture.outputPath), false);
});
