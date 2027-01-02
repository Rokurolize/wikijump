import assert from "node:assert/strict";
import {execFileSync, spawnSync} from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {fileURLToPath} from "node:url";

import {parseArgs} from "../scripts/export-corpus-captures.mjs";
import {sha256Hex, stableStringify} from "../src/canonical-json.mjs";
import {
  canonicalCorpusJsonBytes,
  canonicalizeCaptureValue,
  deriveMetaProjection,
  exportCorpusCaptures,
  listStoredCorpusPages,
  observationLineBytes,
  prettyCorpusJsonBytes,
  captureRecordProblem,
  rawCapturePayloadProblem,
  readProjectionRetirements,
  readStoredCorpusCapture,
} from "../src/corpus-capture-export.mjs";

const PACKAGE_ROOT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const STARTED_AT = "2026-11-01T00:00:00.000+00:00";
const RECEIVED_AT = "2026-11-01T01:02:03.000+00:00";

const FALLBACK_PAYLOAD = {
  fullname: "component:login-module",
  title: "Login Module",
  created_at: "2023-04-20T12:12:18+00:00",
  created_by: "darkstuff",
  created_by_id: 4597083,
  created_by_unix: "darkstuff",
  updated_at: "2023-04-20T12:12:18+00:00",
  updated_by: "darkstuff",
  updated_by_id: 4597083,
  updated_by_unix: "darkstuff",
  tags: [],
  rating: 0,
  revisions: 3,
  parent_fullname: null,
  children: 0,
  comments: 0,
  commented_at: null,
  commented_by: null,
  commented_by_id: null,
  commented_by_unix: null,
  content: "[[div]]\nhello\n[[/div]]\n",
  html: "<div>\nhello\n</div>\n",
  html_capture_method: "single-page-get",
};

const XMLRPC_PAYLOAD = {
  fullname: "credit:backmodule",
  title: "クレジットモジュール",
  created_at: "2020-10-25T09:16:43+00:00",
  created_by: "someone",
  updated_at: "2021-01-01T00:00:00+00:00",
  updated_by: "someone",
  tags: ["クレジット"],
  rating: 12,
  revisions: 5,
  parent_fullname: null,
  parent_title: null,
  title_shown: "クレジットモジュール",
  children: 0,
  comments: 2,
  commented_at: null,
  commented_by: null,
  content: "body text\n",
  html: "<p>body text</p>\n",
  html_capture_method: "xmlrpc-zero-extra",
};
const XMLRPC_META = (() => {
  const meta = {...XMLRPC_PAYLOAD};
  delete meta.content;
  delete meta.html;
  delete meta.html_capture_method;
  return meta;
})();

function tempRoot() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "corpus-capture-export-"));
}

function exportOne(root, captures, extra = {}) {
  let runId = extra.runId ?? "test-run-1";
  let suffix = 2;
  while (fs.existsSync(path.join(root, "en", "_runs", runId))) {
    runId = `${extra.runId ?? "test-run-1"}-${suffix}`;
    suffix += 1;
  }
  return exportCorpusCaptures({
    exportRoot: root,
    branch: "en",
    site: "scp-wiki",
    captures,
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
    ...extra,
    runId,
  });
}

test("generated CLI export run IDs include a unique random component", () => {
  const args = ["--export-root", "/tmp/export", "--site", "scp-wiki", "--captures", "/tmp/captures.jsonl"];
  const first = parseArgs(args).runId;
  const second = parseArgs(args).runId;
  assert.match(first, /^wikijump-export-\d{14}-[0-9a-f-]{36}$/);
  assert.notEqual(first, second);
});

test("duplicate run IDs fail without changing the existing run ledger or manifest", () => {
  const root = tempRoot();
  const capture = (title) => ({
    transport: "wikidot.py-fallback",
    received_at: RECEIVED_AT,
    payload: {...FALLBACK_PAYLOAD, title},
  });
  exportOne(root, [capture("original")], {runId: "duplicate-run"});
  const runDir = path.join(root, "en", "_runs", "duplicate-run");
  const ledgerPath = path.join(runDir, "responses.ndjson");
  const manifestPath = path.join(runDir, "manifest.json");
  const beforeLedger = fs.readFileSync(ledgerPath);
  const beforeManifest = fs.readFileSync(manifestPath);
  const capturesPath = path.join(root, "duplicate-captures.jsonl");
  fs.writeFileSync(capturesPath, `${JSON.stringify(capture("changed"))}\n`);
  const duplicate = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", capturesPath,
    "--export-root", root,
    "--site", "scp-wiki",
    "--run-id", "duplicate-run",
  ], {encoding: "utf8"});
  assert.notEqual(duplicate.status, 0);
  assert.match(duplicate.stderr, /export run already exists: duplicate-run/);
  assert.deepEqual(fs.readFileSync(ledgerPath), beforeLedger);
  assert.deepEqual(fs.readFileSync(manifestPath), beforeManifest);
});

test("canonical and pretty byte forms match the corpus store's Python json.dumps output", () => {
  assert.equal(
    canonicalCorpusJsonBytes({b: 1, a: "x"}).toString("utf8"),
    '{"a":"x","b":1}\n',
  );
  assert.equal(
    prettyCorpusJsonBytes({b: 1, a: {d: [1, 2], c: null}}).toString("utf8"),
    '{\n  "a": {\n    "c": null,\n    "d": [\n      1,\n      2\n    ]\n  },\n  "b": 1\n}\n',
  );
  assert.equal(
    observationLineBytes({b: [1, 2], a: "x"}).toString("utf8"),
    '{"a": "x", "b": [1, 2]}\n',
  );
});

test("fallback capture exports a complete corpus page record with identity fields intact", () => {
  const root = tempRoot();
  const summary = exportOne(root, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: FALLBACK_PAYLOAD},
  ]);
  assert.equal(summary.exported.length, 1);
  assert.equal(summary.not_exportable.length, 0);
  assert.equal(summary.response_count, 2);

  const branchRoot = path.join(root, "en");
  const pageDir = path.join(branchRoot, "pages", "component:login-module");
  for (const name of [
    "source.wikidot.txt", "meta.json", "entity_id.txt",
    "api-response.json", "html.xmlrpc.html", "current.json",
  ]) {
    assert.ok(fs.existsSync(path.join(pageDir, name)), `missing ${name}`);
  }
  assert.equal(fs.readFileSync(path.join(pageDir, "source.wikidot.txt"), "utf8"), FALLBACK_PAYLOAD.content);
  assert.equal(fs.readFileSync(path.join(pageDir, "html.xmlrpc.html"), "utf8"), FALLBACK_PAYLOAD.html);

  const apiBytes = fs.readFileSync(path.join(pageDir, "api-response.json"));
  assert.ok(apiBytes.equals(canonicalCorpusJsonBytes(FALLBACK_PAYLOAD)));
  const current = JSON.parse(fs.readFileSync(path.join(pageDir, "current.json"), "utf8"));
  assert.equal(current.payload_sha256, `sha256:${sha256Hex(apiBytes)}`);

  const metaText = fs.readFileSync(path.join(pageDir, "meta.json"), "utf8");
  const meta = JSON.parse(metaText);
  assert.equal(meta.created_by_id, 4597083);
  assert.equal(meta.created_by_unix, "darkstuff");
  assert.equal(meta.parent_title, null);
  assert.equal(meta.title_shown, null);
  assert.ok(!("content" in meta) && !("html" in meta) && !("html_capture_method" in meta));
  const keyOrder = [...metaText.matchAll(/^  "([^"]+)":/gm)].map((match) => match[1]);
  assert.deepEqual(keyOrder, [...keyOrder].sort());
  assert.ok(metaText.endsWith("}\n"));

  const entityId = fs.readFileSync(path.join(pageDir, "entity_id.txt"), "utf8").trim();
  assert.equal(summary.exported[0].entity_id, entityId);
  const snapshotPath = path.join(
    branchRoot, "by-uuid", entityId, "snapshots", `${current.capture_id}.json`,
  );
  const snapshot = JSON.parse(fs.readFileSync(snapshotPath, "utf8"));
  assert.equal(
    current.capture_id,
    sha256Hex(`${snapshot.get_meta_response.payload_sha256}|${snapshot.get_one_response.payload_sha256}`),
  );
  for (const reference of [snapshot.get_meta_response, snapshot.get_one_response]) {
    const objectBytes = fs.readFileSync(path.join(branchRoot, reference.object_path));
    assert.equal(`sha256:${sha256Hex(objectBytes)}`, reference.payload_sha256);
    assert.match(reference.object_path, /^_objects\/sha256\/[0-9a-f]{2}\/[0-9a-f]{64}\.json$/);
  }
  assert.deepEqual(JSON.parse(fs.readFileSync(
    path.join(branchRoot, snapshot.get_one_response.object_path), "utf8",
  )), FALLBACK_PAYLOAD);

  const envelopes = fs.readFileSync(
    path.join(branchRoot, "_runs", "test-run-1", "responses.ndjson"), "utf8",
  ).trim().split("\n").map((line) => JSON.parse(line));
  assert.deepEqual(envelopes.map((envelope) => envelope.method), ["pages.get_meta", "pages.get_one"]);
  assert.ok(envelopes.every((envelope) => envelope.run_id === "test-run-1" && envelope.redactions.length === 0));
  const manifest = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "_runs", "test-run-1", "manifest.json"), "utf8",
  ));
  assert.equal(manifest.status, "targeted");
  assert.equal(manifest.profile, "wikijump-import-capture");
  assert.equal(manifest.response_count, 2);
  assert.equal(manifest.counts.pages_committed, 1);
  assert.equal(manifest.complete_gate.targeted_scope, true);

  const observations = fs.readFileSync(
    path.join(branchRoot, "by-uuid", entityId, "observations.ndjson"), "utf8",
  );
  assert.ok(observations.startsWith('{"change_kinds": ["first_seen"], '));
  const observation = JSON.parse(observations.trim());
  assert.equal(observation.fullname, "component:login-module");
  assert.equal(observation.content_sha256, `sha256:${sha256Hex(FALLBACK_PAYLOAD.content)}`);

  const index = JSON.parse(fs.readFileSync(path.join(branchRoot, "index.json"), "utf8"));
  const entity = index.entities[entityId];
  assert.deepEqual(Object.keys(entity).sort(), [
    "aliases", "created_at", "current_fullname", "current_title", "entity_id",
    "entity_type", "first_seen_at", "flags", "last_checked_run_id",
    "last_observed_at", "last_status_confirmed_at", "latest_content_sha256",
    "latest_page_revision", "latest_tags", "latest_updated_at", "site", "status",
  ]);
  assert.deepEqual(entity.aliases, {
    fullnames: ["component:login-module"],
    titles: ["Login Module"],
    created_by_values: ["darkstuff"],
  });
  assert.deepEqual(
    index.by_site_created_at["scp-wiki|2023-04-20T12:12:18+00:00"], [entityId],
  );
});

test("xmlrpc capture records the transport's own get_meta payload as the meta response", () => {
  const root = tempRoot();
  const summary = exportCorpusCaptures({
    exportRoot: root,
    branch: "jp",
    site: "scp-jp",
    runId: "test-run-jp",
    captures: [{
      transport: "xmlrpc",
      received_at: RECEIVED_AT,
      payload: XMLRPC_PAYLOAD,
      meta_payload: XMLRPC_META,
    }],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  assert.equal(summary.exported.length, 1);
  const branchRoot = path.join(root, "jp");
  const pageDir = path.join(branchRoot, "pages", "credit:backmodule");
  const current = JSON.parse(fs.readFileSync(path.join(pageDir, "current.json"), "utf8"));
  const entityId = summary.exported[0].entity_id;
  const snapshot = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "by-uuid", entityId, "snapshots", `${current.capture_id}.json`), "utf8",
  ));
  const metaObject = JSON.parse(fs.readFileSync(
    path.join(branchRoot, snapshot.get_meta_response.object_path), "utf8",
  ));
  assert.deepEqual(metaObject, XMLRPC_META);
  const meta = JSON.parse(fs.readFileSync(path.join(pageDir, "meta.json"), "utf8"));
  assert.equal(meta.title_shown, "クレジットモジュール");
  assert.deepEqual(meta, XMLRPC_META);
  assert.equal(fs.readFileSync(path.join(pageDir, "html.xmlrpc.html"), "utf8"), XMLRPC_PAYLOAD.html);
});

test("digested projections are listed as not exportable and write nothing", () => {
  const root = tempRoot();
  const digested = {...FALLBACK_PAYLOAD};
  delete digested.content;
  delete digested.html;
  const summary = exportOne(root, [{transport: "stored-capture", payload: digested}]);
  assert.equal(summary.exported.length, 0);
  assert.equal(summary.not_exportable.length, 1);
  assert.match(summary.not_exportable[0].reason, /not a raw capture/);
  assert.ok(!fs.existsSync(path.join(root, "en", "pages")));
});

test("entity identity is reused from the identity source corpus", () => {
  const identityRoot = tempRoot();
  const knownId = "12345678-1234-4234-8234-1234567890ab";
  const pageDir = path.join(identityRoot, "en", "pages", "component:login-module");
  fs.mkdirSync(pageDir, {recursive: true});
  fs.writeFileSync(path.join(pageDir, "entity_id.txt"), `${knownId}\n`);
  const root = tempRoot();
  const summary = exportOne(
    root,
    [{transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: FALLBACK_PAYLOAD}],
    {identityCorpusRoot: identityRoot},
  );
  assert.equal(summary.exported[0].entity_id, knownId);
});

test("a second export of changed content appends a content observation and a new snapshot", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: FALLBACK_PAYLOAD},
  ]);
  const changed = {...FALLBACK_PAYLOAD, content: "changed\n", revisions: 4, updated_at: "2023-05-01T00:00:00+00:00"};
  const summary = exportCorpusCaptures({
    exportRoot: root,
    branch: "en",
    site: "scp-wiki",
    runId: "test-run-2",
    captures: [{transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: changed}],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  const entityId = summary.exported[0].entity_id;
  const observations = fs.readFileSync(
    path.join(root, "en", "by-uuid", entityId, "observations.ndjson"), "utf8",
  ).trim().split("\n").map((line) => JSON.parse(line));
  assert.deepEqual(observations.map((row) => row.change_kinds), [["first_seen"], ["content"]]);
  const snapshots = fs.readdirSync(path.join(root, "en", "by-uuid", entityId, "snapshots"));
  assert.equal(snapshots.length, 2);
  const index = JSON.parse(fs.readFileSync(path.join(root, "en", "index.json"), "utf8"));
  assert.equal(
    index.entities[entityId].latest_content_sha256,
    `sha256:${sha256Hex("changed\n")}`,
  );
  assert.equal(index.entities[entityId].last_checked_run_id, "test-run-2");
});

test("an immutable object path with different bytes fails the export", () => {
  const root = tempRoot();
  const digest = sha256Hex(canonicalCorpusJsonBytes(deriveMetaProjection(FALLBACK_PAYLOAD)));
  const objectPath = path.join(root, "en", "_objects", "sha256", digest.slice(0, 2), `${digest}.json`);
  fs.mkdirSync(path.dirname(objectPath), {recursive: true});
  fs.writeFileSync(objectPath, "{}\n");
  assert.throws(
    () => exportOne(root, [
      {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: FALLBACK_PAYLOAD},
    ]),
    /immutable file exists with different bytes/,
  );
});

test("stored captures round-trip; projection-only pages are not exportable from store", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: FALLBACK_PAYLOAD},
  ]);
  const stored = readStoredCorpusCapture(root, "en", "component:login-module");
  assert.equal(stored.ok, true);
  assert.deepEqual(stored.capture.payload, FALLBACK_PAYLOAD);
  assert.deepEqual(stored.capture.meta_payload, deriveMetaProjection(FALLBACK_PAYLOAD));
  assert.equal(stored.capture.received_at, RECEIVED_AT);
  assert.deepEqual(listStoredCorpusPages(root, "en"), ["component:login-module"]);

  const projectionDir = path.join(root, "en", "pages", "projection-only");
  fs.mkdirSync(projectionDir, {recursive: true});
  fs.writeFileSync(path.join(projectionDir, "source.wikidot.txt"), "x\n");
  fs.writeFileSync(path.join(projectionDir, "meta.json"), "{}\n");
  fs.writeFileSync(path.join(projectionDir, "entity_id.txt"), "00000000-0000-4000-8000-000000000000\n");
  const missing = readStoredCorpusCapture(root, "en", "projection-only");
  assert.equal(missing.ok, false);
  assert.match(missing.reason, /api-response\.json missing/);
  const absent = readStoredCorpusCapture(root, "en", "no-such-page");
  assert.equal(absent.ok, false);
});

test("export command re-emits a stored corpus and lists projection-only pages", () => {
  const corpusRoot = tempRoot();
  exportCorpusCaptures({
    exportRoot: corpusRoot,
    branch: "en",
    site: "scp-wiki",
    runId: "seed-run",
    captures: [{transport: "xmlrpc", received_at: RECEIVED_AT, payload: XMLRPC_PAYLOAD, meta_payload: XMLRPC_META}],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  const projectionDir = path.join(corpusRoot, "en", "pages", "projection-only");
  fs.mkdirSync(projectionDir, {recursive: true});
  fs.writeFileSync(path.join(projectionDir, "meta.json"), "{}\n");

  const exportRoot = tempRoot();
  const stdout = execFileSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--from-corpus", corpusRoot,
    "--branch", "en",
    "--site", "scp-wiki",
    "--export-root", exportRoot,
    "--run-id", "cli-run",
    "--all-pages",
  ], {encoding: "utf8"});
  const summary = JSON.parse(stdout);
  assert.equal(summary.exported.length, 1);
  assert.equal(summary.exported[0].fullname, "credit:backmodule");
  assert.equal(summary.not_exportable.length, 1);
  assert.equal(summary.not_exportable[0].fullname, "projection-only");
  assert.ok(fs.existsSync(path.join(
    exportRoot, "en", "pages", "credit:backmodule", "api-response.json",
  )));
});

test("export command reports an all-projection corpus with exit 3 and no writes", () => {
  const corpusRoot = tempRoot();
  const pageDir = path.join(corpusRoot, "en", "pages", "projection-only");
  fs.mkdirSync(pageDir, {recursive: true});
  fs.writeFileSync(path.join(pageDir, "source.wikidot.txt"), "x\n");
  fs.writeFileSync(path.join(pageDir, "meta.json"), "{}\n");
  fs.writeFileSync(path.join(pageDir, "entity_id.txt"), "00000000-0000-4000-8000-000000000000\n");
  const exportRoot = path.join(tempRoot(), "out");
  const result = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--from-corpus", corpusRoot,
    "--branch", "en",
    "--site", "scp-wiki",
    "--export-root", exportRoot,
    "--run-id", "cli-run-none",
    "--all-pages",
  ], {encoding: "utf8"});
  assert.equal(result.status, 3);
  const summary = JSON.parse(result.stdout);
  assert.deepEqual(summary.exported, []);
  assert.equal(summary.not_exportable.length, 1);
  assert.equal(summary.not_exportable[0].fullname, "projection-only");
  assert.ok(!fs.existsSync(path.join(exportRoot, "en")));
});

test("raw capture payload gate rejects empty html and missing html_capture_method", () => {
  assert.equal(rawCapturePayloadProblem(FALLBACK_PAYLOAD), null);
  assert.match(
    rawCapturePayloadProblem({...FALLBACK_PAYLOAD, html: ""}),
    /html is empty or whitespace-only/,
  );
  assert.match(
    rawCapturePayloadProblem({...FALLBACK_PAYLOAD, html: " \n\t "}),
    /html is empty or whitespace-only/,
  );
  const missingMethod = {...FALLBACK_PAYLOAD};
  delete missingMethod.html_capture_method;
  assert.match(
    rawCapturePayloadProblem(missingMethod),
    /html_capture_method/,
  );
  assert.match(
    rawCapturePayloadProblem({...FALLBACK_PAYLOAD, html_capture_method: "  "}),
    /html_capture_method/,
  );
  assert.equal(
    rawCapturePayloadProblem({...FALLBACK_PAYLOAD, html: "", html_capture_method: undefined}, {allowEmptyHtml: true}),
    null,
  );
});

test("export refuses empty html unless legacy no-html opt-in is explicit", () => {
  const root = tempRoot();
  const emptyPayload = {...FALLBACK_PAYLOAD, html: "   \n"};
  const summary = exportOne(root, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: emptyPayload},
  ]);
  assert.equal(summary.exported.length, 0);
  assert.equal(summary.not_exportable.length, 1);
  assert.match(summary.not_exportable[0].reason, /html is empty or whitespace-only/);
  assert.ok(!fs.existsSync(path.join(root, "en", "pages")));

  const legacyRoot = tempRoot();
  const legacyPayload = {...FALLBACK_PAYLOAD, html: ""};
  delete legacyPayload.html_capture_method;
  const legacySummary = exportOne(
    legacyRoot,
    [{transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: legacyPayload}],
    {allowEmptyHtml: true},
  );
  assert.equal(legacySummary.exported.length, 1);
  assert.equal(legacySummary.not_exportable.length, 0);
  assert.equal(
    fs.readFileSync(path.join(legacyRoot, "en", "pages", "component:login-module", "html.xmlrpc.html"), "utf8"),
    "",
  );
});

test("export rejects a capture that is missing html_capture_method", () => {
  const root = tempRoot();
  const missingMethod = {...FALLBACK_PAYLOAD};
  delete missingMethod.html_capture_method;
  const summary = exportOne(root, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: missingMethod},
  ]);
  assert.equal(summary.exported.length, 0);
  assert.match(summary.not_exportable[0].reason, /html_capture_method/);
});

test("dependency_digest change recaptures HTML and records a dependency observation", () => {
  const root = tempRoot();
  const first = {...FALLBACK_PAYLOAD, dependency_digest: "sha256:aaa"};
  exportOne(root, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: first},
  ]);
  const pageDir = path.join(root, "en", "pages", "component:login-module");
  assert.equal(
    JSON.parse(fs.readFileSync(path.join(pageDir, "meta.json"), "utf8")).dependency_digest,
    "sha256:aaa",
  );
  const second = {
    ...first,
    html: "<div>new include render</div>\n",
    dependency_digest: "sha256:bbb",
  };
  const summary = exportCorpusCaptures({
    exportRoot: root,
    branch: "en",
    site: "scp-wiki",
    runId: "test-run-dep",
    captures: [{transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: second}],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  assert.equal(summary.exported.length, 1);
  const observations = fs.readFileSync(
    path.join(root, "en", "by-uuid", summary.exported[0].entity_id, "observations.ndjson"),
    "utf8",
  ).trim().split("\n").map((line) => JSON.parse(line));
  assert.deepEqual(observations.map((row) => row.change_kinds), [["first_seen"], ["dependency"]]);
  assert.equal(
    fs.readFileSync(path.join(pageDir, "html.xmlrpc.html"), "utf8"),
    second.html,
  );
  const snapshotPath = path.join(
    root,
    "en",
    "by-uuid",
    summary.exported[0].entity_id,
    "snapshots",
    `${summary.exported[0].capture_id}.json`,
  );
  assert.equal(JSON.parse(fs.readFileSync(snapshotPath, "utf8")).dependency_digest, "sha256:bbb");
});

test("dependency_digest change on sha256:<64-hex> values recaptures HTML and records dependency", () => {
  const root = tempRoot();
  const firstDigest = `sha256:${"a".repeat(64)}`;
  const secondDigest = `sha256:${"b".repeat(64)}`;
  const first = {...FALLBACK_PAYLOAD, dependency_digest: firstDigest};
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: first},
  ]);
  const pageDir = path.join(root, "en", "pages", "component:login-module");
  assert.equal(
    JSON.parse(fs.readFileSync(path.join(pageDir, "meta.json"), "utf8")).dependency_digest,
    firstDigest,
  );
  const second = {
    ...first,
    html: "<div>dependency rerender</div>\n",
    dependency_digest: secondDigest,
  };
  const summary = exportCorpusCaptures({
    exportRoot: root,
    branch: "en",
    site: "scp-wiki",
    runId: "test-run-hex-dep",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: second}],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  assert.equal(summary.exported.length, 1);
  const observations = fs.readFileSync(
    path.join(root, "en", "by-uuid", summary.exported[0].entity_id, "observations.ndjson"),
    "utf8",
  ).trim().split("\n").map((line) => JSON.parse(line));
  assert.deepEqual(observations.map((row) => row.change_kinds), [["first_seen"], ["dependency"]]);
  assert.equal(
    JSON.parse(fs.readFileSync(path.join(pageDir, "meta.json"), "utf8")).dependency_digest,
    secondDigest,
  );
  const snapshotPath = path.join(
    root,
    "en",
    "by-uuid",
    summary.exported[0].entity_id,
    "snapshots",
    `${summary.exported[0].capture_id}.json`,
  );
  assert.equal(
    JSON.parse(fs.readFileSync(snapshotPath, "utf8")).dependency_digest,
    secondDigest,
  );
});

test("verified empty html exports only with capture method and the owner-ledger flag", () => {
  const emptyVerified = {...FALLBACK_PAYLOAD, html: ""};
  const whitespaceVerified = {...FALLBACK_PAYLOAD, html: "\n"};
  assert.match(
    rawCapturePayloadProblem(emptyVerified),
    /html is empty or whitespace-only/,
  );
  assert.equal(
    rawCapturePayloadProblem(emptyVerified, {allowVerifiedEmptyHtml: true}),
    null,
  );
  assert.equal(
    rawCapturePayloadProblem(whitespaceVerified, {allowVerifiedEmptyHtml: true}),
    null,
  );
  assert.match(
    rawCapturePayloadProblem(
      {...emptyVerified, html_capture_method: undefined},
      {allowVerifiedEmptyHtml: true},
    ),
    /html is empty or whitespace-only/,
  );
  assert.match(
    rawCapturePayloadProblem(
      {...emptyVerified, html_capture_method: "  "},
      {allowVerifiedEmptyHtml: true},
    ),
    /html is empty or whitespace-only/,
  );
  assert.match(
    rawCapturePayloadProblem(
      {...FALLBACK_PAYLOAD, html: null, html_capture_method: "single-page-get"},
      {allowVerifiedEmptyHtml: true},
    ),
    /no string html field/,
  );

  const defaultRoot = tempRoot();
  const defaultSummary = exportOne(defaultRoot, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: emptyVerified},
  ]);
  assert.equal(defaultSummary.exported.length, 0);
  assert.equal(defaultSummary.not_exportable.length, 1);

  const verifiedRoot = tempRoot();
  const verifiedSummary = exportOne(
    verifiedRoot,
    [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: emptyVerified}],
    {runId: "verified-empty-html", allowVerifiedEmptyHtml: true},
  );
  assert.equal(verifiedSummary.exported.length, 1);
  assert.equal(verifiedSummary.not_exportable.length, 0);
  assert.equal(manifestFor(verifiedRoot, "verified-empty-html").counts.pages_not_exportable, 0);
  assert.equal(
    fs.readFileSync(path.join(verifiedRoot, "en", "pages", "component:login-module", "html.xmlrpc.html"), "utf8"),
    "",
  );

  const mixedRoot = tempRoot();
  const mixedSummary = exportOne(
    mixedRoot,
    [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: emptyVerified},
      {
        transport: "owner-ledger",
        received_at: RECEIVED_AT,
        payload: {
          ...FALLBACK_PAYLOAD,
          fullname: "fragment:uncaptured",
          html: null,
          html_capture_method: null,
        },
      },
    ],
    {runId: "verified-empty-mixed", allowVerifiedEmptyHtml: true},
  );
  assert.equal(mixedSummary.exported.length, 1);
  assert.equal(mixedSummary.not_exportable.length, 1);
  assert.equal(manifestFor(mixedRoot, "verified-empty-mixed").counts.pages_not_exportable, 1);
  assert.ok(!fs.existsSync(path.join(mixedRoot, "en", "pages", "fragment:uncaptured")));
});

test("export CLI accepts verified empty html only when the owner-ledger flag is set", () => {
  const capturesPath = path.join(tempRoot(), "captures.jsonl");
  fs.writeFileSync(
    capturesPath,
    `${JSON.stringify({
      fullname: FALLBACK_PAYLOAD.fullname,
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: {...FALLBACK_PAYLOAD, html: ""},
    })}\n`,
  );
  const rejected = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", capturesPath,
    "--branch", "en",
    "--site", "scp-wiki",
    "--export-root", path.join(tempRoot(), "out"),
    "--run-id", "cli-verified-reject",
  ], {encoding: "utf8"});
  assert.equal(rejected.status, 3);
  assert.match(JSON.parse(rejected.stdout).not_exportable[0].reason, /html is empty or whitespace-only/);

  const exportRoot = path.join(tempRoot(), "out");
  const accepted = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", capturesPath,
    "--branch", "en",
    "--site", "scp-wiki",
    "--export-root", exportRoot,
    "--run-id", "cli-verified-accept",
    "--allow-verified-empty-html",
  ], {encoding: "utf8"});
  assert.equal(accepted.status, 0);
  const acceptedSummary = JSON.parse(accepted.stdout);
  assert.equal(acceptedSummary.exported.length, 1);
  assert.equal(acceptedSummary.not_exportable.length, 0);
  assert.equal(manifestFor(exportRoot, "cli-verified-accept").counts.pages_not_exportable, 0);
});

test("export CLI exposes legacy allow-empty-html only when requested", () => {
  const rawDir = tempRoot();
  const legacyPayload = {...FALLBACK_PAYLOAD, html: ""};
  delete legacyPayload.html_capture_method;
  fs.writeFileSync(path.join(rawDir, "component_login.json"), JSON.stringify(legacyPayload));
  const exportRoot = path.join(tempRoot(), "out");
  const rejected = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--raw-dir", rawDir,
    "--branch", "en",
    "--site", "scp-wiki",
    "--export-root", exportRoot,
    "--run-id", "cli-legacy-reject",
  ], {encoding: "utf8"});
  assert.equal(rejected.status, 3);
  const rejectedSummary = JSON.parse(rejected.stdout);
  assert.deepEqual(rejectedSummary.exported, []);
  assert.match(rejectedSummary.not_exportable?.[0]?.reason ?? rejected.stdout, /html is empty or whitespace-only/);

  const accepted = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--raw-dir", rawDir,
    "--branch", "en",
    "--site", "scp-wiki",
    "--export-root", exportRoot,
    "--run-id", "cli-legacy-accept",
    "--allow-empty-html",
  ], {encoding: "utf8"});
  assert.equal(accepted.status, 0);
  const acceptedSummary = JSON.parse(accepted.stdout);
  assert.equal(acceptedSummary.exported.length, 1);
});

test("canonicalization strips capability parameters from download urls", () => {
  const redactions = [];
  const value = canonicalizeCaptureValue(
    {download_url: "https://example.test/f?ukey=secret&keep=1#frag"},
    "payload",
    redactions,
  );
  assert.equal(
    canonicalCorpusJsonBytes(value).toString("utf8"),
    '{"download_url":"https://example.test/f?keep=1"}\n',
  );
  assert.deepEqual(redactions, [
    {path: "payload.download_url", reason: "capability_token_redacted"},
  ]);
  assert.equal(stableStringify({a: 1}), '{"a":1}');
});

const ENTITY_A = "aaaaaaaa-1111-1111-1111-111111111111";
const ENTITY_B = "bbbbbbbb-2222-2222-2222-222222222222";

function ownerPayload(fullname, ownerEntityId, extra = {}) {
  return {
    ...FALLBACK_PAYLOAD,
    fullname,
    owner_entity_id: ownerEntityId,
    lifecycle_status: "active",
    ...extra,
  };
}

function manifestFor(root, runId, branch = "en") {
  return JSON.parse(fs.readFileSync(
    path.join(root, branch, "_runs", runId, "manifest.json"), "utf8",
  ));
}

test("run manifest propagates the actual input capture transport", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("alpha", ENTITY_A)},
  ]);
  assert.equal(manifestFor(root, "test-run-1").transport, "owner-ledger");

  const fallbackRoot = tempRoot();
  exportOne(fallbackRoot, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: FALLBACK_PAYLOAD},
  ]);
  assert.equal(manifestFor(fallbackRoot, "test-run-1").transport, "wikidot.py-fallback");

  const unspecifiedRoot = tempRoot();
  const unspecifiedPayload = {...FALLBACK_PAYLOAD};
  delete unspecifiedPayload.owner_entity_id;
  exportOne(unspecifiedRoot, [{received_at: RECEIVED_AT, payload: unspecifiedPayload}]);
  assert.equal(manifestFor(unspecifiedRoot, "test-run-1").transport, "xmlrpc");
});

test("validated owner_entity_id is preferred and conflicts fail closed", () => {
  const root = tempRoot();
  const summary = exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("alpha", ENTITY_A)},
  ]);
  assert.equal(summary.exported[0].entity_id, ENTITY_A);

  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root,
      branch: "en",
      site: "scp-wiki",
      runId: "bad-run",
      captures: [{
        transport: "owner-ledger",
        received_at: RECEIVED_AT,
        payload: ownerPayload("alpha", ENTITY_B),
      }],
    }),
    /owner_entity_id conflict for alpha/,
  );
});

test("explicit rename preserves one entity and retires the old projection", () => {
  const root = tempRoot();
  const renameEvent = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "old-name",
    new_slug: "new-name",
    match_method: "site_created_at",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("old-name", ENTITY_A)},
  ]);
  const summary = exportOne(root, [
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("new-name", ENTITY_A),
      lifecycle_events: [renameEvent],
    },
  ]);
  assert.equal(summary.exported[0].entity_id, ENTITY_A);
  const branchRoot = path.join(root, "en");
  const index = JSON.parse(fs.readFileSync(path.join(branchRoot, "index.json"), "utf8"));
  assert.deepEqual(Object.keys(index.entities), [ENTITY_A]);
  assert.equal(index.entities[ENTITY_A].current_fullname, "new-name");
  assert.equal(index.entities[ENTITY_A].status, "active");
  assert.deepEqual(index.entities[ENTITY_A].aliases.fullnames, ["old-name", "new-name"]);

  const oldCurrent = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "pages", "old-name", "current.json"), "utf8",
  ));
  assert.equal(oldCurrent.status, "renamed");
  assert.equal(oldCurrent.renamed_to, "new-name");
  assert.equal(oldCurrent.entity_id, ENTITY_A);
  assert.equal(oldCurrent.observed_at, "2026-06-02T00:00:00+00:00");
  const newCurrent = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "pages", "new-name", "current.json"), "utf8",
  ));
  assert.equal(newCurrent.status, "active");
  assert.equal(newCurrent.entity_id, ENTITY_A);
  assert.equal(manifestFor(root, "test-run-1").transport, "owner-ledger");
});

test("explicit tombstone marks the old projection and index", () => {
  const root = tempRoot();
  const tombstoneEvent = {
    event_type: "tombstone",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "doomed",
    new_slug: null,
    match_method: "owner_tombstone",
    observed_at: "2026-06-03T00:00:00Z",
  };
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("doomed", ENTITY_A)},
  ]);
  exportOne(root, [
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("survivor", ENTITY_B),
      lifecycle_events: [tombstoneEvent],
    },
  ]);
  const branchRoot = path.join(root, "en");
  const doomedCurrent = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "pages", "doomed", "current.json"), "utf8",
  ));
  assert.equal(doomedCurrent.status, "tombstoned");
  assert.equal(doomedCurrent.entity_id, ENTITY_A);
  assert.equal(doomedCurrent.tombstoned_at, "2026-06-03T00:00:00Z");
  assert.equal(doomedCurrent.run_id, "test-run-1-2");
  const index = JSON.parse(fs.readFileSync(path.join(branchRoot, "index.json"), "utf8"));
  assert.equal(index.entities[ENTITY_A].status, "tombstoned");
  assert.equal(index.entities[ENTITY_A].last_checked_run_id, "test-run-1");
  assert.equal("tombstoned_at" in index.entities[ENTITY_A], false);
  assert.equal(index.entities[ENTITY_B].status, "active");
});

const PL_HTML_CAPTURED_AT = "2027-01-02T01:59:08Z";
const PL_SOURCE_OBSERVED_AT = "2027-01-02T02:07:26Z";

test("owner-ledger source observation is distinct from HTML capture time", () => {
  const root = tempRoot();
  const payload = ownerPayload("scp-pl-286", ENTITY_A, {
    updated_at: "2026-12-14T16:10:05Z",
  });
  const summary = exportCorpusCaptures({
    exportRoot: root,
    branch: "pl",
    site: "scp-pl",
    runId: "owner-ledger-pl",
    captures: [{
      transport: "owner-ledger",
      received_at: PL_HTML_CAPTURED_AT,
      html_captured_at: PL_HTML_CAPTURED_AT,
      observed_at: PL_SOURCE_OBSERVED_AT,
      source_observed_at: PL_SOURCE_OBSERVED_AT,
      payload,
    }],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  assert.equal(summary.exported.length, 1);
  const branchRoot = path.join(root, "pl");
  const current = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "pages", "scp-pl-286", "current.json"), "utf8",
  ));
  const snapshot = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "by-uuid", ENTITY_A, "snapshots", `${current.capture_id}.json`),
    "utf8",
  ));
  assert.equal(snapshot.observed_at, PL_SOURCE_OBSERVED_AT);
  assert.equal(snapshot.html_captured_at, PL_HTML_CAPTURED_AT);
  assert.equal(snapshot.html_capture_method, "single-page-get");

  const index = JSON.parse(fs.readFileSync(path.join(branchRoot, "index.json"), "utf8"));
  assert.equal(index.entities[ENTITY_A].last_observed_at, PL_SOURCE_OBSERVED_AT);
  assert.equal(index.entities[ENTITY_A].last_status_confirmed_at, PL_SOURCE_OBSERVED_AT);

  const observations = fs.readFileSync(
    path.join(branchRoot, "by-uuid", ENTITY_A, "observations.ndjson"), "utf8",
  ).trim().split("\n").map((line) => JSON.parse(line));
  assert.equal(observations.length, 1);
  assert.equal(observations[0].observed_at, PL_SOURCE_OBSERVED_AT);

  const responses = fs.readFileSync(
    path.join(branchRoot, "_runs", "owner-ledger-pl", "responses.ndjson"), "utf8",
  ).trim().split("\n").map((line) => JSON.parse(line));
  assert.deepEqual(responses.map((item) => item.method), ["pages.get_meta", "pages.get_one"]);
  assert.deepEqual(
    responses.map((item) => item.received_at),
    [PL_SOURCE_OBSERVED_AT, PL_SOURCE_OBSERVED_AT],
  );

  const storedApi = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "pages", "scp-pl-286", "api-response.json"), "utf8",
  ));
  assert.equal("observed_at" in storedApi, false);
  assert.equal("html_captured_at" in storedApi, false);
});

test("source observation falls back through observed_at then received_at while HTML capture time stays explicit", () => {
  for (const [label, fields, expected] of [
    [
      "source",
      {
        source_observed_at: PL_SOURCE_OBSERVED_AT,
        observed_at: "2027-01-02T01:59:09Z",
        received_at: PL_HTML_CAPTURED_AT,
      },
      PL_SOURCE_OBSERVED_AT,
    ],
    [
      "observed",
      {
        observed_at: PL_SOURCE_OBSERVED_AT,
        received_at: PL_HTML_CAPTURED_AT,
      },
      PL_SOURCE_OBSERVED_AT,
    ],
    [
      "html-receipt",
      {
        received_at: PL_HTML_CAPTURED_AT,
      },
      PL_HTML_CAPTURED_AT,
    ],
  ]) {
    const root = tempRoot();
    const runId = `source-variant-${label}`;
    exportCorpusCaptures({
      exportRoot: root,
      branch: "pl",
      site: "scp-pl",
      runId,
      captures: [{
        transport: "owner-ledger",
        html_captured_at: PL_HTML_CAPTURED_AT,
        ...fields,
        payload: ownerPayload("scp-pl-287", ENTITY_B, {
          updated_at: "2026-12-14T16:10:05Z",
        }),
      }],
      startedAt: STARTED_AT,
      finishedAt: STARTED_AT,
    });
    const branchRoot = path.join(root, "pl");
    const current = JSON.parse(fs.readFileSync(
      path.join(branchRoot, "pages", "scp-pl-287", "current.json"), "utf8",
    ));
    const snapshot = JSON.parse(fs.readFileSync(
      path.join(branchRoot, "by-uuid", ENTITY_B, "snapshots", `${current.capture_id}.json`),
      "utf8",
    ));
    assert.equal(snapshot.observed_at, expected, label);
    assert.equal(snapshot.html_captured_at, PL_HTML_CAPTURED_AT, label);
    const responses = fs.readFileSync(
      path.join(branchRoot, "_runs", runId, "responses.ndjson"), "utf8",
    ).trim().split("\n").map((line) => JSON.parse(line));
    assert.deepEqual(responses.map((item) => item.received_at), [expected, expected], label);
  }
});

test("ordinary transports keep received_at observation and omit HTML capture time", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "wikidot.py-fallback", received_at: RECEIVED_AT, payload: FALLBACK_PAYLOAD},
  ]);
  const branchRoot = path.join(root, "en");
  const current = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "pages", "component:login-module", "current.json"), "utf8",
  ));
  const snapshot = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "by-uuid", current.entity_id, "snapshots", `${current.capture_id}.json`),
    "utf8",
  ));
  assert.equal(snapshot.observed_at, RECEIVED_AT);
  assert.equal("html_captured_at" in snapshot, false);
});

test("html capture provenance never rewrites an existing snapshot without it", () => {
  const root = tempRoot();
  const payload = ownerPayload("alpha", ENTITY_A);
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload},
  ]);
  const branchRoot = path.join(root, "en");
  const snapshotDir = path.join(branchRoot, "by-uuid", ENTITY_A, "snapshots");
  const snapshotFile = path.join(snapshotDir, fs.readdirSync(snapshotDir)[0]);
  const originalBytes = fs.readFileSync(snapshotFile);
  assert.equal(
    "html_captured_at" in JSON.parse(originalBytes.toString("utf8")),
    false,
  );
  exportCorpusCaptures({
    exportRoot: root,
    branch: "en",
    site: "scp-wiki",
    runId: "with-html-time",
    captures: [{
      transport: "owner-ledger",
      received_at: PL_HTML_CAPTURED_AT,
      html_captured_at: PL_HTML_CAPTURED_AT,
      observed_at: PL_SOURCE_OBSERVED_AT,
      source_observed_at: PL_SOURCE_OBSERVED_AT,
      payload,
    }],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  assert.ok(fs.readFileSync(snapshotFile).equals(originalBytes));
});

test("terminal tombstone events carry proven prior binding departure", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const legacyEvent = {
    event_type: "tombstone",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "reused",
    new_slug: null,
    match_method: "owner_tombstone",
    observed_at: "2026-12-14T18:26:46Z",
    run_id: "old-run",
  };
  fs.mkdirSync(path.join(branchRoot, "pages", "reused"), {recursive: true});
  fs.writeFileSync(
    path.join(branchRoot, "pages", "reused", "current.json"),
    canonicalCorpusJsonBytes({
      schema_version: 1,
      run_id: "old-run",
      fullname: "reused",
      entity_id: ENTITY_A,
      status: "tombstoned",
      tombstoned_at: legacyEvent.observed_at,
    }),
  );
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1,
    branch: "en",
    run_id: "old-run",
    events: [legacyEvent],
  }));
  const summary = exportCorpusCaptures({
    exportRoot: root,
    branch: "en",
    site: "scp-wiki",
    runId: "new-run",
    captures: [],
    lifecycleEvents: [{
      ...legacyEvent,
      prior_binding_valid_to: PL_HTML_CAPTURED_AT,
    }],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  assert.equal(summary.lifecycle_event_count, 1);
  const runEvents = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "runs", "new-run", "lifecycle-events.json"), "utf8",
  ));
  assert.equal(runEvents.events[0].prior_binding_valid_to, PL_HTML_CAPTURED_AT);
  assert.equal(runEvents.events[0].run_id, "new-run");
  const merged = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "lifecycle-events.json"), "utf8",
  ));
  assert.equal(merged.events.length, 1);
  assert.equal(merged.events[0].prior_binding_valid_to, PL_HTML_CAPTURED_AT);

  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: tempRoot(),
      branch: "en",
      site: "scp-wiki",
      runId: "rename-prior",
      captures: [],
      lifecycleEvents: [{
        event_type: "rename",
        branch: "en",
        entity_id: ENTITY_A,
        old_slug: "x",
        new_slug: "y",
        match_method: "slug_binding_transition",
        observed_at: "2026-06-02T00:00:00+00:00",
        prior_binding_valid_to: PL_HTML_CAPTURED_AT,
      }],
      startedAt: STARTED_AT,
      finishedAt: STARTED_AT,
    }),
    /prior_binding_valid_to is only valid on terminal lifecycle events/,
  );

  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root,
      branch: "en",
      site: "scp-wiki",
      runId: "conflicting-prior",
      captures: [],
      lifecycleEvents: [{
        ...legacyEvent,
        prior_binding_valid_to: "2027-01-02T01:59:09Z",
      }],
      startedAt: STARTED_AT,
      finishedAt: STARTED_AT,
    }),
    /conflicting prior_binding_valid_to for lifecycle event/,
  );
});

test("targeted exports never infer deletions from omitted slugs", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("alpha", ENTITY_A)},
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("beta", ENTITY_B)},
  ]);
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("alpha", ENTITY_A)},
  ]);
  const branchRoot = path.join(root, "en");
  const betaCurrent = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "pages", "beta", "current.json"), "utf8",
  ));
  assert.equal(betaCurrent.status, "active");
  const index = JSON.parse(fs.readFileSync(path.join(branchRoot, "index.json"), "utf8"));
  assert.equal(index.entities[ENTITY_B].status, "active");
});

test("CLI applies projected v1 lifecycle-events.json with owner entity ids", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("old-name", ENTITY_A)},
  ]);
  const captures = [{
    transport: "owner-ledger",
    received_at: RECEIVED_AT,
    payload: ownerPayload("new-name", ENTITY_A),
  }];
  const capturesFile = path.join(root, "incoming.jsonl");
  fs.writeFileSync(capturesFile, `${JSON.stringify(captures[0])}\n`);
  const eventsFile = path.join(root, "lifecycle-events.json");
  fs.writeFileSync(eventsFile, JSON.stringify({
    schema_version: 1,
    branch: "en",
    events: [{
      event_type: "rename",
      branch: "en",
      entity_id: ENTITY_A,
      old_slug: "old-name",
      new_slug: "new-name",
      match_method: "slug_binding_history",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
  }));
  const result = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", capturesFile,
    "--lifecycle-events", eventsFile,
    "--export-root", root,
    "--branch", "en",
    "--site", "scp-wiki",
    "--run-id", "cli-lifecycle-run",
  ], {encoding: "utf8"});
  assert.equal(result.status, 0, result.stderr);
  const index = JSON.parse(fs.readFileSync(path.join(root, "en", "index.json"), "utf8"));
  assert.deepEqual(Object.keys(index.entities), [ENTITY_A]);
  assert.equal(index.entities[ENTITY_A].current_fullname, "new-name");
  const oldCurrent = JSON.parse(fs.readFileSync(
    path.join(root, "en", "pages", "old-name", "current.json"), "utf8",
  ));
  assert.equal(oldCurrent.status, "renamed");
  assert.equal(manifestFor(root, "cli-lifecycle-run").transport, "owner-ledger");
});

const ENTITY_C = "cccccccc-3333-3333-3333-333333333333";

function readCurrent(root, fullname) {
  return JSON.parse(fs.readFileSync(
    path.join(root, "en", "pages", fullname, "current.json"), "utf8",
  ));
}

function readIndex(root) {
  return JSON.parse(fs.readFileSync(path.join(root, "en", "index.json"), "utf8"));
}

function readEntityIdFile(root, fullname) {
  return fs.readFileSync(path.join(root, "en", "pages", fullname, "entity_id.txt"), "utf8").trim();
}

test("rename does not overwrite a distinct active entity reusing the vacated slug", () => {
  const renameEvent = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "old-name",
    new_slug: "new-name",
    match_method: "site_created_at",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("old-name", ENTITY_A)},
  ]);
  exportOne(root, [
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("old-name", ENTITY_B),
      lifecycle_events: [renameEvent],
    },
  ]);
  assert.equal(readCurrent(root, "old-name").status, "active");
  assert.equal(readEntityIdFile(root, "old-name"), ENTITY_B);

  exportOne(root, [
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("new-name", ENTITY_A),
      lifecycle_events: [renameEvent],
    },
  ]);
  assert.equal(readCurrent(root, "old-name").status, "active");
  assert.equal(readCurrent(root, "old-name").entity_id, ENTITY_B);
  assert.equal(readEntityIdFile(root, "old-name"), ENTITY_B);
  assert.equal(readCurrent(root, "new-name").status, "active");
  assert.equal(readCurrent(root, "new-name").entity_id, ENTITY_A);
  const index = readIndex(root);
  assert.equal(index.entities[ENTITY_A].status, "active");
  assert.equal(index.entities[ENTITY_A].current_fullname, "new-name");
  assert.equal(index.entities[ENTITY_B].status, "active");
  assert.equal(index.entities[ENTITY_B].current_fullname, "old-name");
});

test("rename with both entities in one batch keeps B active at the reused slug", () => {
  const root = tempRoot();
  const renameEvent = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "old-name",
    new_slug: "new-name",
    match_method: "site_created_at",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("old-name", ENTITY_A)},
  ]);
  exportOne(root, [
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("new-name", ENTITY_A),
      lifecycle_events: [renameEvent],
    },
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("old-name", ENTITY_B)},
  ]);
  assert.equal(readCurrent(root, "old-name").status, "active");
  assert.equal(readCurrent(root, "old-name").entity_id, ENTITY_B);
  assert.equal(readEntityIdFile(root, "old-name"), ENTITY_B);
  assert.equal(readCurrent(root, "new-name").status, "active");
  assert.equal(readCurrent(root, "new-name").entity_id, ENTITY_A);
  const index = readIndex(root);
  assert.equal(index.entities[ENTITY_A].current_fullname, "new-name");
  assert.equal(index.entities[ENTITY_B].current_fullname, "old-name");
});

test("tombstone does not overwrite a distinct active entity at the reused slug", () => {
  const root = tempRoot();
  const tombstoneEvent = {
    event_type: "tombstone",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "reused-slug",
    new_slug: null,
    match_method: "owner_tombstone",
    observed_at: "2026-06-03T00:00:00+00:00",
  };
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("reused-slug", ENTITY_A)},
  ]);
  exportOne(root, [
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("reused-slug", ENTITY_B),
      lifecycle_events: [tombstoneEvent],
    },
  ]);
  assert.equal(readCurrent(root, "reused-slug").status, "active");
  assert.equal(readCurrent(root, "reused-slug").entity_id, ENTITY_B);
  assert.equal(readEntityIdFile(root, "reused-slug"), ENTITY_B);
  const index = readIndex(root);
  assert.equal(index.entities[ENTITY_A].status, "tombstoned");
  assert.equal("tombstoned_at" in index.entities[ENTITY_A], false);
  assert.equal(index.entities[ENTITY_B].status, "active");
});

test("chained renames A -> B -> C retire each immediate slug under one entity", () => {
  const root = tempRoot();
  const firstRename = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "A",
    new_slug: "B",
    match_method: "slug_binding_transition",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  const secondRename = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "B",
    new_slug: "C",
    match_method: "slug_binding_transition",
    observed_at: "2026-06-03T00:00:00+00:00",
  };
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("A", ENTITY_A)},
  ]);
  exportOne(root, [
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("C", ENTITY_A),
      lifecycle_events: [secondRename, firstRename],
    },
  ]);
  const index = readIndex(root);
  assert.deepEqual(Object.keys(index.entities), [ENTITY_A]);
  assert.equal(index.entities[ENTITY_A].current_fullname, "C");
  assert.equal(index.entities[ENTITY_A].status, "active");
  assert.deepEqual(index.entities[ENTITY_A].aliases.fullnames, ["A", "B", "C"]);
  assert.equal(readCurrent(root, "A").status, "renamed");
  assert.equal(readCurrent(root, "A").renamed_to, "B");
  assert.equal(readCurrent(root, "B").status, "renamed");
  assert.equal(readCurrent(root, "B").renamed_to, "C");
  assert.equal(readCurrent(root, "C").status, "active");
  assert.equal(readCurrent(root, "C").entity_id, ENTITY_A);
});

test("chained rename fails closed when an intermediate destination is owned by a distinct entity", () => {
  const root = tempRoot();
  const firstRename = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "A",
    new_slug: "B",
    match_method: "slug_binding_transition",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  const secondRename = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "B",
    new_slug: "C",
    match_method: "slug_binding_transition",
    observed_at: "2026-06-03T00:00:00+00:00",
  };
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("A", ENTITY_A)},
  ]);
  const currentBefore = fs.readFileSync(path.join(root, "en", "pages", "A", "current.json"));
  const indexBefore = fs.readFileSync(path.join(root, "en", "index.json"));
  assert.throws(
    () => exportOne(root, [
      {
        transport: "owner-ledger",
        received_at: RECEIVED_AT,
        payload: ownerPayload("C", ENTITY_A),
        lifecycle_events: [firstRename, secondRename],
      },
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("B", ENTITY_C)},
    ]),
    /lifecycle destination ownership conflict for B/,
  );
  assert.ok(fs.readFileSync(path.join(root, "en", "pages", "A", "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBefore));
});

const ENTITY_D = "dddddddd-4444-4444-4444-444444444444";

test("unrelated lifecycle retirement never permits replacing a distinct stored owner", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)},
  ]);
  const xDir = path.join(root, "en", "pages", "x");
  const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
  const entityBefore = fs.readFileSync(path.join(xDir, "entity_id.txt"));
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root,
      branch: "en",
      site: "scp-wiki",
      runId: "unrelated-retirement",
      captures: [{
        transport: "owner-ledger",
        received_at: RECEIVED_AT,
        payload: ownerPayload("x", ENTITY_B),
        lifecycle_events: [{
          event_type: "rename",
          branch: "en",
          entity_id: ENTITY_A,
          old_slug: "x",
          new_slug: "y",
          match_method: "slug_binding_transition",
          observed_at: "2026-06-01T00:00:00+00:00",
        }],
      }],
    }),
    /owner_entity_id conflict for x/,
  );
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(xDir, "entity_id.txt")).equals(entityBefore));
});

test("inconsistent current.json and entity_id.txt fail closed without moving index.json", () => {
  const renameEvent = {
    event_type: "rename",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "x",
    new_slug: "y",
    match_method: "site_created_at",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  const tombstoneEvent = {
    event_type: "tombstone",
    branch: "en",
    entity_id: ENTITY_A,
    old_slug: "x",
    new_slug: null,
    match_method: "owner_tombstone",
    observed_at: "2026-06-03T00:00:00+00:00",
  };
  for (const events of [[renameEvent], [tombstoneEvent], [renameEvent, tombstoneEvent]]) {
    const root = tempRoot();
    exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
    ]);
    const xDir = path.join(root, "en", "pages", "x");
    const entityPath = path.join(xDir, "entity_id.txt");
    fs.writeFileSync(entityPath, `${ENTITY_B}\n`);
    const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
    const indexBefore = fs.readFileSync(path.join(root, "en", "index.json"));
    assert.throws(
      () => exportOne(root, [
        {
          transport: "owner-ledger",
          received_at: RECEIVED_AT,
          payload: ownerPayload("sentinel", ENTITY_C),
          lifecycle_events: events,
        },
      ]),
      /inconsistent current\.json and entity_id\.txt for x/,
    );
    assert.equal(fs.readFileSync(entityPath, "utf8").trim(), ENTITY_B);
    assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
    assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBefore));
  }
});

test("rename-then-tombstone retires every intermediate slug without an intervening export", () => {
  for (const chain of [
    {
      slugs: ["A", "B"],
      events: [
        {
          event_type: "rename", branch: "en", entity_id: ENTITY_A,
          old_slug: "A", new_slug: "B", match_method: "slug_binding_transition",
          observed_at: "2026-06-02T00:00:00+00:00",
        },
        {
          event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
          old_slug: "B", new_slug: null, match_method: "owner_tombstone",
          observed_at: "2026-06-03T00:00:00+00:00",
        },
      ],
    },
    {
      slugs: ["A", "B", "C"],
      events: [
        {
          event_type: "rename", branch: "en", entity_id: ENTITY_A,
          old_slug: "A", new_slug: "B", match_method: "slug_binding_transition",
          observed_at: "2026-06-02T00:00:00+00:00",
        },
        {
          event_type: "rename", branch: "en", entity_id: ENTITY_A,
          old_slug: "B", new_slug: "C", match_method: "slug_binding_transition",
          observed_at: "2026-06-03T00:00:00+00:00",
        },
        {
          event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
          old_slug: "C", new_slug: null, match_method: "owner_tombstone",
          observed_at: "2026-06-04T00:00:00+00:00",
        },
      ],
    },
  ]) {
    const root = tempRoot();
    exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("A", ENTITY_A)},
    ]);
    exportOne(root, [
      {
        transport: "owner-ledger",
        received_at: RECEIVED_AT,
        payload: ownerPayload("sentinel", ENTITY_C),
        lifecycle_events: chain.events,
      },
    ]);
    const index = readIndex(root);
    assert.deepEqual(Object.keys(index.entities).sort(), [ENTITY_A, ENTITY_C].sort());
    assert.equal(index.entities[ENTITY_A].status, "tombstoned");
    assert.deepEqual(
      index.entities[ENTITY_A].aliases.fullnames,
      chain.slugs,
    );
    for (let i = 0; i < chain.slugs.length - 1; i += 1) {
      const retired = readCurrent(root, chain.slugs[i]);
      assert.equal(retired.status, "renamed");
      assert.equal(retired.renamed_to, chain.slugs[i + 1]);
    }
    const final = readCurrent(root, chain.slugs[chain.slugs.length - 1]);
    assert.equal(final.status, "tombstoned");
    assert.equal(final.entity_id, ENTITY_A);
    assert.equal(final.tombstoned_at, chain.events[chain.events.length - 1].observed_at);
  }
});

const ENTITY_FIELDS = new Set([
  "entity_id", "site", "entity_type", "created_at", "first_seen_at",
  "last_observed_at", "last_checked_run_id", "last_status_confirmed_at",
  "current_fullname", "current_title", "status", "aliases",
  "latest_content_sha256", "latest_updated_at", "latest_page_revision",
  "latest_tags", "flags",
]);

function assertStrictEntityRecords(index) {
  for (const [entityId, entity] of Object.entries(index.entities)) {
    assert.equal(entity.entity_id, entityId);
    for (const required of [
      "entity_id", "site", "entity_type", "created_at", "first_seen_at",
      "last_observed_at", "last_checked_run_id", "last_status_confirmed_at",
      "current_fullname", "current_title", "status",
    ]) {
      assert.ok(Object.hasOwn(entity, required), `${entityId} missing ${required}`);
    }
    for (const key of Object.keys(entity)) {
      assert.ok(ENTITY_FIELDS.has(key), `${entityId} has unexpected field ${key}`);
    }
  }
}

test("rename into an occupied slug fails closed without retiredPriorOwner proof", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)},
  ]);
  const xDir = path.join(root, "en", "pages", "x");
  const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
  const entityBefore = fs.readFileSync(path.join(xDir, "entity_id.txt"));
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root,
      branch: "en",
      site: "scp-wiki",
      runId: "rename-into-occupied",
      captures: [{
        transport: "owner-ledger",
        received_at: RECEIVED_AT,
        payload: ownerPayload("x", ENTITY_B),
        lifecycleEvents: [{
          event_type: "rename", branch: "en", entity_id: ENTITY_A,
          old_slug: "y", new_slug: "x", match_method: "site_created_at",
          observed_at: "2026-06-02T00:00:00+00:00",
        }],
      }],
    }),
    /owner_entity_id conflict for x/,
  );
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(xDir, "entity_id.txt")).equals(entityBefore));
});

test("ordered lifecycle events are written per run and merged with the locked schema", () => {
  const root = tempRoot();
  const firstRename = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "A", new_slug: "B", match_method: "slug_binding_transition",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  const secondRename = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "B", new_slug: "C", match_method: "slug_binding_transition",
    observed_at: "2026-06-03T00:00:00+00:00",
  };
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "run-one",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("B", ENTITY_A)}],
    lifecycleEvents: [firstRename], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "run-two",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("C", ENTITY_A)}],
    lifecycleEvents: [secondRename], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const branchRoot = path.join(root, "en");
  for (const [runId, expected] of [["run-one", ["A"]], ["run-two", ["B"]]]) {
    const runEvents = JSON.parse(fs.readFileSync(
      path.join(branchRoot, "runs", runId, "lifecycle-events.json"), "utf8",
    ));
    assert.deepEqual(Object.keys(runEvents).sort(), ["branch", "events", "run_id", "schema_version"]);
    assert.equal(runEvents.schema_version, 1);
    assert.equal(runEvents.branch, "en");
    assert.equal(runEvents.run_id, runId);
    assert.equal(runEvents.events.length, 1);
    assert.deepEqual(Object.keys(runEvents.events[0]).sort(), [
      "branch", "entity_id", "event_type", "match_method", "new_slug",
      "observed_at", "old_slug", "run_id",
    ]);
    assert.equal(runEvents.events[0].run_id, runId);
    assert.deepEqual([runEvents.events[0].old_slug], expected);
  }
  const merged = JSON.parse(fs.readFileSync(path.join(branchRoot, "lifecycle-events.json"), "utf8"));
  assert.deepEqual(Object.keys(merged).sort(), ["branch", "events", "run_id", "schema_version"]);
  assert.equal(merged.run_id, "run-two");
  assert.deepEqual(
    merged.events.map((event) => [event.old_slug, event.new_slug, event.run_id]),
    [["A", "B", "run-one"], ["B", "C", "run-two"]],
  );
  assert.equal(readCurrent(root, "A").run_id, "run-one");
  assert.equal(readCurrent(root, "B").run_id, "run-two");
  assertStrictEntityRecords(readIndex(root));
});

test("reused v1 projection suppresses retired owner/slug pairs before export", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  for (const slug of ["A", "B", "C"]) {
    const pageDir = path.join(branchRoot, "pages", slug);
    fs.mkdirSync(pageDir, {recursive: true});
    fs.writeFileSync(path.join(pageDir, "entity_id.txt"), `${ENTITY_A}\n`);
    fs.writeFileSync(path.join(pageDir, "current.json"), canonicalCorpusJsonBytes({
      schema_version: 1, run_id: "prior-run", fullname: slug, entity_id: ENTITY_A,
      status: slug === "C" ? "active" : "renamed",
      ...(slug === "A" ? {renamed_to: "B"} : slug === "B" ? {renamed_to: "C"} : {}),
    }));
  }
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "A", new_slug: "B", match_method: "slug_binding_transition",
        observed_at: "2026-06-02T00:00:00+00:00", run_id: "prior-run"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "B", new_slug: "C", match_method: "slug_binding_transition",
        observed_at: "2026-06-03T00:00:00+00:00", run_id: "prior-run"},
    ],
  }));
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "reused-v1-run",
    captures: ["A", "B", "C"].map((slug) => ({
      transport: "owner-ledger", received_at: RECEIVED_AT,
      payload: ownerPayload(slug, ENTITY_A),
    })),
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["C"]);
  assert.equal(summary.exported[0].entity_id, ENTITY_A);
  assert.equal(readCurrent(root, "A").status, "renamed");
  assert.equal(readCurrent(root, "B").status, "renamed");
  assert.equal(readCurrent(root, "C").status, "active");
});

test("retired lifecycle for one owner preserves a distinct owner reusing the slug", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const pageDir = path.join(branchRoot, "pages", "reused");
  fs.mkdirSync(pageDir, {recursive: true});
  fs.writeFileSync(path.join(pageDir, "entity_id.txt"), `${ENTITY_D}\n`);
  fs.writeFileSync(path.join(pageDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "prior-run", fullname: "reused", entity_id: ENTITY_D,
    status: "active",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [{
      event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
      old_slug: "reused", new_slug: null, match_method: "owner_tombstone",
      observed_at: "2026-06-04T00:00:00+00:00", run_id: "prior-run",
    }],
  }));
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "distinct-owner-run",
    captures: [{
      transport: "owner-ledger", received_at: RECEIVED_AT,
      payload: ownerPayload("reused", ENTITY_D),
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["reused"]);
  assert.equal(summary.exported[0].entity_id, ENTITY_D);
  assert.equal(readCurrent(root, "reused").entity_id, ENTITY_D);
});

test("lifecycle-only export writes markers and index without any active captures", () => {
  const root = tempRoot();
  const tombstoneEvent = {
    event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
    old_slug: "doomed", new_slug: null, match_method: "owner_tombstone",
    observed_at: "2026-06-04T00:00:00+00:00",
  };
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki",
    runId: "tombstone-only", captures: [], lifecycleEvents: [tombstoneEvent],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported, []);
  assert.equal(summary.lifecycle_event_count, 1);
  const current = readCurrent(root, "doomed");
  assert.equal(current.status, "tombstoned");
  assert.equal(current.entity_id, ENTITY_A);
  assert.equal(current.tombstoned_at, "2026-06-04T00:00:00+00:00");
  assert.equal(current.run_id, "tombstone-only");
  const index = readIndex(root);
  assert.equal(index.entities[ENTITY_A].status, "tombstoned");
  assertStrictEntityRecords(index);
});

test("repeat exports keep identical snapshots and still reject content or identity conflicts", () => {
  const root = tempRoot();
  const payload = ownerPayload("alpha", ENTITY_A);
  exportOne(root, [{transport: "owner-ledger", received_at: RECEIVED_AT, payload}]);
  const branchRoot = path.join(root, "en");
  const snapshotPath = path.join(branchRoot, "by-uuid", ENTITY_A, "snapshots");
  const snapshotFile = path.join(snapshotPath, fs.readdirSync(snapshotPath)[0]);
  const originalBytes = fs.readFileSync(snapshotFile);

  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "repeat-run",
    captures: [{transport: "owner-ledger", received_at: "2027-01-01T12:00:00+00:00", payload}],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.ok(fs.readFileSync(snapshotFile).equals(originalBytes));

  for (const tamperedField of ["content_sha256", "entity_id", "fullname"]) {
    const snapshot = JSON.parse(fs.readFileSync(snapshotFile, "utf8"));
    snapshot[tamperedField] = "tampered";
    fs.writeFileSync(snapshotFile, canonicalCorpusJsonBytes(snapshot));
    assert.throws(
      () => exportCorpusCaptures({
        exportRoot: root, branch: "en", site: "scp-wiki", runId: `conflict-${tamperedField}`,
        captures: [{transport: "owner-ledger", received_at: "2027-01-01T12:00:00+00:00", payload}],
        startedAt: STARTED_AT, finishedAt: STARTED_AT,
      }),
      /page snapshot: immutable file exists with different bytes/,
    );
    fs.writeFileSync(snapshotFile, originalBytes);
  }
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "owner-conflict-run",
      captures: [{transport: "owner-ledger", received_at: "2027-01-01T12:00:00+00:00",
        payload: {...payload, owner_entity_id: ENTITY_B}}],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /owner_entity_id conflict for alpha/,
  );
});

test("duplicate captures resolve the newest observation independent of input order", () => {
  const older = {
    transport: "owner-ledger",
    received_at: "2026-02-01T00:00:01+00:00",
    payload: ownerPayload("alpha", ENTITY_A, {
      content: "older source\n",
      html: "<p>older source</p>\n",
      updated_at: "2026-02-01T00:00:00+00:00",
    }),
  };
  const newer = {
    transport: "owner-ledger",
    received_at: "2026-02-02T00:00:01+00:00",
    payload: ownerPayload("alpha", ENTITY_A, {
      content: "newer source\n",
      html: "<p>newer source</p>\n",
      updated_at: "2026-02-02T00:00:00+00:00",
    }),
  };
  const outputs = [];
  for (const [name, captures] of [["newest-first", [newer, older]], ["oldest-first", [older, newer]]]) {
    const root = tempRoot();
    const summary = exportOne(root, captures, {runId: "ordered-replay"});
    assert.equal(summary.exported.length, 1);
    const branchRoot = path.join(root, "en");
    const source = fs.readFileSync(path.join(branchRoot, "pages", "alpha", "source.wikidot.txt"), "utf8");
    assert.equal(source, "newer source\n");
    const responses = fs.readFileSync(path.join(branchRoot, "_runs", "ordered-replay", "responses.ndjson"), "utf8")
      .trim().split("\n");
    assert.equal(responses.length, 2);
    const snapshotDir = path.join(branchRoot, "by-uuid", ENTITY_A, "snapshots");
    outputs.push({
      source,
      responses: responses.map((line) => JSON.parse(line)),
      snapshots: fs.readdirSync(snapshotDir),
    });
  }
  assert.deepEqual(outputs[0], outputs[1]);
});

test("duplicate resolution treats missing owner provenance as the resolved owner", () => {
  const ownerlessPayload = ownerPayload("alpha", ENTITY_A, {
    content: "older source\n",
    html: "<p>older source</p>\n",
    updated_at: "2026-02-01T00:00:00+00:00",
  });
  delete ownerlessPayload.owner_entity_id;
  const older = {
    transport: "owner-ledger",
    received_at: "2026-02-01T00:00:01+00:00",
    payload: ownerlessPayload,
  };
  const newer = {
    transport: "owner-ledger",
    received_at: "2026-02-02T00:00:01+00:00",
    payload: ownerPayload("alpha", ENTITY_A, {
      content: "newer source\n",
      html: "<p>newer source</p>\n",
      updated_at: "2026-02-02T00:00:00+00:00",
    }),
  };
  for (const [name, captures] of [["newest-first", [newer, older]], ["oldest-first", [older, newer]]]) {
    const root = tempRoot();
    const summary = exportOne(root, captures, {runId: `resolved-${name}`});
    assert.equal(summary.exported.length, 1);
    const branchRoot = path.join(root, "en");
    assert.equal(
      fs.readFileSync(path.join(branchRoot, "pages", "alpha", "source.wikidot.txt"), "utf8"),
      "newer source\n",
    );
    const responses = fs.readFileSync(path.join(branchRoot, "_runs", `resolved-${name}`, "responses.ndjson"), "utf8")
      .trim().split("\n");
    assert.equal(responses.length, 2);
  }
});

test("owner_run_id churn does not alter capture identity or duplicate snapshots", () => {
  const root = tempRoot();
  const basePayload = ownerPayload("alpha", ENTITY_A);
  exportOne(root, [{
    transport: "owner-ledger",
    received_at: RECEIVED_AT,
    payload: {...basePayload, owner_run_id: "owner-run-1"},
  }]);
  const branchRoot = path.join(root, "en");
  const snapshotDir = path.join(branchRoot, "by-uuid", ENTITY_A, "snapshots");
  const initialNames = fs.readdirSync(snapshotDir);
  assert.equal(initialNames.length, 1);
  const snapshotPath = path.join(snapshotDir, initialNames[0]);
  const initialBytes = fs.readFileSync(snapshotPath);

  exportCorpusCaptures({
    exportRoot: root,
    branch: "en",
    site: "scp-wiki",
    runId: "owner-run-2",
    captures: [{
      transport: "owner-ledger",
      received_at: "2027-01-01T12:00:00+00:00",
      payload: {...basePayload, owner_run_id: "owner-run-2"},
    }],
    startedAt: STARTED_AT,
    finishedAt: STARTED_AT,
  });
  assert.deepEqual(fs.readdirSync(snapshotDir), initialNames);
  assert.ok(fs.readFileSync(snapshotPath).equals(initialBytes));
  const apiResponse = JSON.parse(fs.readFileSync(path.join(branchRoot, "pages", "alpha", "api-response.json"), "utf8"));
  assert.equal(Object.hasOwn(apiResponse, "owner_run_id"), false);
});

test("non-active lifecycle statuses are excluded at every capture level", () => {
  for (const location of ["capture", "payload", "meta_payload"]) {
    for (const status of ["tombstoned", "deleted", "renamed", "archived"]) {
      const root = tempRoot();
      const capture = {payload: ownerPayload("alpha", ENTITY_A)};
      if (location === "capture") capture.lifecycle_status = status;
      else if (location === "payload") capture.payload.lifecycle_status = status;
      else capture.meta_payload = {lifecycle_status: status};
      const summary = exportOne(root, [capture], {runId: `non-active-${location}-${status}`});
      assert.deepEqual(summary.exported, []);
      assert.equal(summary.not_exportable.length, 1);
      assert.match(summary.not_exportable[0].reason, new RegExp(`not active: ${status}`));
      assert.equal(fs.existsSync(path.join(root, "en", "pages", "alpha")), false);
    }
  }
});

test("branch and site mismatches in export inputs fail closed", () => {
  const root = tempRoot();
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "bad-branch",
      captures: [{transport: "owner-ledger", received_at: RECEIVED_AT,
        payload: {...ownerPayload("alpha", ENTITY_A), site: "scp-jp"}}],
    }),
    /capture site mismatch/,
  );
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "bad-event-branch",
      captures: [],
      lifecycleEvents: [{
        event_type: "tombstone", branch: "jp", entity_id: ENTITY_A,
        old_slug: "alpha", new_slug: null, match_method: "owner_tombstone",
        observed_at: "2026-06-04T00:00:00+00:00",
      }],
    }),
    /lifecycle event branch mismatch/,
  );
});

test("1000 captures and 100 lifecycle events do not replicate event bytes per page", () => {
  const root = tempRoot();
  const captures = [];
  for (let index = 0; index < 1000; index += 1) {
    captures.push({
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload(`page-${index}`, ENTITY_A),
    });
  }
  const events = [];
  for (let index = 0; index < 100; index += 1) {
    events.push({
      event_type: "rename", branch: "en",
      entity_id: index % 2 === 0 ? ENTITY_A : ENTITY_B,
      old_slug: `old-${index}`, new_slug: `new-${index}`,
      match_method: "slug_binding_transition",
      observed_at: `2026-06-${String(1 + (index % 28)).padStart(2, "0")}T00:00:00+00:00`,
    });
  }
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "scoped-run",
    captures, lifecycleEvents: events, startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const branchRoot = path.join(root, "en");
  const runEvents = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "runs", "scoped-run", "lifecycle-events.json"), "utf8",
  ));
  assert.equal(runEvents.events.length, 100);
  const merged = JSON.parse(fs.readFileSync(
    path.join(branchRoot, "lifecycle-events.json"), "utf8",
  ));
  assert.equal(merged.events.length, 100);
  const lifecycleBytes = fs.statSync(path.join(branchRoot, "lifecycle-events.json")).size
    + fs.statSync(path.join(branchRoot, "runs", "scoped-run", "lifecycle-events.json")).size;
  assert.ok(lifecycleBytes < 200_000, `lifecycle bytes grew to ${lifecycleBytes}`);
  for (let index = 0; index < 1000; index += 1) {
    const current = JSON.parse(fs.readFileSync(
      path.join(branchRoot, "pages", `page-${index}`, "current.json"), "utf8",
    ));
    assert.equal(current.status, "active");
    assert.equal("lifecycle_events" in current, false);
  }
  assertStrictEntityRecords(readIndex(root));
});

test("persisted branch lifecycle history authorizes a later distinct owner at a retired slug", () => {
  const root = tempRoot();
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "owner-a-run",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)}],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "retire-a-run",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("anchor", ENTITY_C)}],
    lifecycleEvents: [{
      event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: null, match_method: "owner_tombstone",
      observed_at: "2026-06-04T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const history = JSON.parse(fs.readFileSync(path.join(root, "en", "lifecycle-events.json"), "utf8"));
  assert.equal(history.events.length, 1);
  assert.equal(history.events[0].run_id, "retire-a-run");

  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "owner-b-run",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_B)}],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(summary.exported.length, 1);
  assert.equal(summary.exported[0].fullname, "x");
  assert.equal(summary.exported[0].entity_id, ENTITY_B);
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_B);
  assert.equal(readEntityIdFile(root, "x"), ENTITY_B);
  assertStrictEntityRecords(readIndex(root));
});

test("rename destination owned by a distinct active entity fails closed", () => {
  const renameEvent = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "y", new_slug: "x", match_method: "site_created_at",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  for (const includeActiveCapture of [true, false]) {
    const root = tempRoot();
    exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "seed-d-run",
      captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)}],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    });
    const xDir = path.join(root, "en", "pages", "x");
    const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
    const entityBefore = fs.readFileSync(path.join(xDir, "entity_id.txt"));
    const indexBefore = fs.readFileSync(path.join(root, "en", "index.json"));
    const incoming = [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)},
    ];
    if (includeActiveCapture) {
      incoming.push({transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)});
    }
    assert.throws(
      () => exportCorpusCaptures({
        exportRoot: root, branch: "en", site: "scp-wiki", runId: "bad-destination-run",
        captures: incoming, lifecycleEvents: [renameEvent],
        startedAt: STARTED_AT, finishedAt: STARTED_AT,
      }),
      /lifecycle destination ownership conflict for x/,
    );
    assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
    assert.ok(fs.readFileSync(path.join(xDir, "entity_id.txt")).equals(entityBefore));
    assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBefore));
  }
});

test("explicit retirement of a destination owner permits a later rename into that slug", () => {
  const root = tempRoot();
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "seed-d-run",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)}],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "orderly-handover-run",
    captures: [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)},
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
    ],
    lifecycleEvents: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "x", new_slug: "z", match_method: "site_created_at",
        observed_at: "2026-06-01T00:00:00+00:00"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "y", new_slug: "x", match_method: "site_created_at",
        observed_at: "2026-06-02T00:00:00+00:00"},
    ],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_A);
  assertStrictEntityRecords(readIndex(root));
});

test("explicit branch/site mismatches fail closed in the JS exporter and CLI", () => {
  const root = tempRoot();
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "jp", site: "scp-wiki", runId: "mismatch-run",
      captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("alpha", ENTITY_A)}],
    }),
    /branch\/site mismatch: branch jp expects site scp-jp or scpaiueouiuiuiui, got scp-wiki/,
  );
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "jp", site: "scp-jp", runId: "payload-mismatch-run",
      captures: [{
        transport: "owner-ledger", received_at: RECEIVED_AT,
        payload: {...ownerPayload("alpha", ENTITY_A), site: "scp-wiki"},
      }],
    }),
    /capture site mismatch/,
  );
  const capturesFile = path.join(root, "captures.jsonl");
  fs.writeFileSync(capturesFile, `${JSON.stringify({
    transport: "owner-ledger", received_at: RECEIVED_AT,
    payload: ownerPayload("alpha", ENTITY_A),
  })}\n`);
  const result = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", capturesFile,
    "--export-root", path.join(root, "export"),
    "--branch", "jp",
    "--site", "scp-wiki",
    "--run-id", "cli-mismatch-run",
  ], {encoding: "utf8"});
  assert.equal(result.status, 2);
  assert.match(result.stderr, /branch\/site mismatch/);
  assert.ok(!fs.existsSync(path.join(root, "export")));

  const dryUnscoped = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", capturesFile,
    "--export-root", path.join(root, "export-dry"),
    "--branch", "en",
    "--site", "scp-jp",
    "--run-id", "cli-dry-mismatch-run",
    "--dry-run",
  ], {encoding: "utf8"});
  assert.equal(dryUnscoped.status, 2);
  assert.match(dryUnscoped.stderr, /branch\/site mismatch/);
  assert.ok(!fs.existsSync(path.join(root, "export-dry")));

  const emptyCaptures = path.join(root, "empty-captures.jsonl");
  fs.writeFileSync(emptyCaptures, "");
  const lifecycleFile = path.join(root, "lifecycle.json");
  fs.writeFileSync(lifecycleFile, JSON.stringify({
    schema_version: 1, branch: "en",
    events: [{
      event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
      slug: "alpha", observed_at: RECEIVED_AT,
    }],
  }));
  const dryLifecycleOnly = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", emptyCaptures,
    "--lifecycle-events", lifecycleFile,
    "--export-root", path.join(root, "export-dry-lifecycle"),
    "--branch", "en",
    "--site", "scp-jp",
    "--run-id", "cli-dry-lifecycle-mismatch",
    "--dry-run",
  ], {encoding: "utf8"});
  assert.equal(dryLifecycleOnly.status, 2);
  assert.match(dryLifecycleOnly.stderr, /branch\/site mismatch/);
  assert.ok(!fs.existsSync(path.join(root, "export-dry-lifecycle")));
});

test("dry-run validates lifecycle events before reporting success", () => {
  const root = tempRoot();
  const capturesFile = path.join(root, "captures.jsonl");
  fs.writeFileSync(capturesFile, "");
  const eventsFile = path.join(root, "events.json");
  fs.writeFileSync(eventsFile, JSON.stringify({
    schema_version: 1, branch: "en",
    events: [{event_type: "unsupported", branch: "en", entity_id: ENTITY_A}],
  }));
  const result = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--captures", capturesFile,
    "--lifecycle-events", eventsFile,
    "--export-root", path.join(root, "export"),
    "--branch", "en",
    "--site", "scp-wiki",
    "--run-id", "dry-run-bad-events",
    "--dry-run",
  ], {encoding: "utf8"});
  assert.equal(result.status, 2);
  assert.match(result.stderr, /invalid lifecycle event_type/);
  assert.ok(!fs.existsSync(path.join(root, "export")));
});

test("active projection conflicting with persisted lifecycle tombstone fails closed", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
  ]);
  const branchRoot = path.join(root, "en");
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "history-run",
    events: [{
      event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: null, match_method: "owner_tombstone",
      observed_at: "2026-06-04T00:00:00+00:00", run_id: "history-run",
    }],
  }));
  const currentBefore = fs.readFileSync(path.join(branchRoot, "pages", "x", "current.json"));
  assert.throws(
    () => exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
    ]),
    /active projection conflicts with retired lifecycle for .* at x/,
  );
  assert.ok(fs.readFileSync(path.join(branchRoot, "pages", "x", "current.json")).equals(currentBefore));
});

test("foreign branch lifecycle history cannot authorize an ownership replacement", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)},
  ]);
  const branchRoot = path.join(root, "en");
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "jp", run_id: "foreign-run",
    events: [{
      event_type: "tombstone", branch: "jp", entity_id: ENTITY_A,
      old_slug: "x", new_slug: null, match_method: "owner_tombstone",
      observed_at: "2026-06-04T00:00:00+00:00", run_id: "foreign-run",
    }],
  }));
  const currentBefore = fs.readFileSync(path.join(branchRoot, "pages", "x", "current.json"));
  const indexBefore = fs.readFileSync(path.join(branchRoot, "index.json"));
  assert.throws(
    () => exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_B)},
    ]),
    /branch mismatch/,
  );
  assert.ok(fs.readFileSync(path.join(branchRoot, "pages", "x", "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(branchRoot, "index.json")).equals(indexBefore));
});

test("replayed historical renames never block a distinct owner reusing a retired slug", () => {
  const root = tempRoot();
  const first = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
    observed_at: "2026-06-01T00:00:00+00:00",
  };
  const second = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "y", new_slug: "z", match_method: "slug_binding_transition",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "replay-one",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [first], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "replay-two",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("z", ENTITY_A)}],
    lifecycleEvents: [second], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const history = JSON.parse(fs.readFileSync(path.join(root, "en", "lifecycle-events.json"), "utf8"));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "replay-three",
    captures: [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("z", ENTITY_A)},
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_B)},
    ],
    lifecycleEvents: history.events, startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "y").status, "active");
  assert.equal(readCurrent(root, "y").entity_id, ENTITY_B);
  assert.equal(readCurrent(root, "z").status, "active");
  assert.equal(readCurrent(root, "z").entity_id, ENTITY_A);
  assertStrictEntityRecords(readIndex(root));
});

test("a later rename back to a previous slug restores an active capture", () => {
  const root = tempRoot();
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "depart-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const editedPayload = {...ownerPayload("x", ENTITY_A), content: "returned source\n"};
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "return-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: editedPayload}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["x"]);
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_A);
  assert.equal(readEntityIdFile(root, "x"), ENTITY_A);
  assert.equal(readIndex(root).entities[ENTITY_A].current_fullname, "x");
  assertStrictEntityRecords(readIndex(root));
});

test("top-level capture.owner_entity_id drives resolution against persisted branch history", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
  ]);
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "tombstone-a",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("anchor", ENTITY_C)}],
    lifecycleEvents: [{
      event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: null, match_method: "owner_tombstone",
      observed_at: "2026-06-04T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const payloadWithoutOwner = ownerPayload("x", ENTITY_B);
  delete payloadWithoutOwner.owner_entity_id;
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "top-level-owner-b",
    captures: [{
      transport: "stored-capture",
      received_at: RECEIVED_AT,
      owner_entity_id: ENTITY_B,
      payload: payloadWithoutOwner,
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(summary.exported[0].entity_id, ENTITY_B);
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_B);
  assert.equal(readEntityIdFile(root, "x"), ENTITY_B);

  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "conflicting-owner-fields",
      captures: [{
        transport: "stored-capture",
        received_at: RECEIVED_AT,
        owner_entity_id: ENTITY_B,
        payload: ownerPayload("x", ENTITY_D),
      }],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /conflicting capture\.owner_entity_id and payload\.owner_entity_id/,
  );
});

test("destination handover requires the retiring event to precede the incoming rename", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)},
  ]);
  const xDir = path.join(root, "en", "pages", "x");
  const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
  const entityBefore = fs.readFileSync(path.join(xDir, "entity_id.txt"));
  const indexBefore = fs.readFileSync(path.join(root, "en", "index.json"));
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "reverse-order-handover",
      captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
      lifecycleEvents: [
        {event_type: "rename", branch: "en", entity_id: ENTITY_A,
          old_slug: "y", new_slug: "x", match_method: "site_created_at",
          observed_at: "2026-06-01T00:00:00+00:00"},
        {event_type: "rename", branch: "en", entity_id: ENTITY_D,
          old_slug: "x", new_slug: "z", match_method: "site_created_at",
          observed_at: "2026-06-02T00:00:00+00:00"},
      ],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /lifecycle destination ownership conflict for x/,
  );
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(xDir, "entity_id.txt")).equals(entityBefore));
  assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBefore));
});

test("stale renamed marker after rename-back heals on a later active capture", () => {
  const root = tempRoot();
  const depart = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
    observed_at: "2026-06-01T00:00:00+00:00",
  };
  const returnHome = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "depart-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [depart], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "return-x-lifecycle-only",
    captures: [], lifecycleEvents: [returnHome],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").status, "renamed");
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "heal-x",
    captures: [{
      transport: "owner-ledger", received_at: RECEIVED_AT,
      payload: {...ownerPayload("x", ENTITY_A), content: "healed source\n"},
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["x"]);
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_A);
  assert.equal(readEntityIdFile(root, "x"), ENTITY_A);
  assertStrictEntityRecords(readIndex(root));
});

test("terminal active rename-back rejects a distinct incoming owner", () => {
  const root = tempRoot();
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "active-a-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)}],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "a-x-to-y",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "a-y-back-to-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const currentBefore = fs.readFileSync(path.join(root, "en", "pages", "x", "current.json"));
  const entityBefore = fs.readFileSync(path.join(root, "en", "pages", "x", "entity_id.txt"));
  const indexBefore = fs.readFileSync(path.join(root, "en", "index.json"));
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "distinct-b-rejected",
      captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_B)}],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /owner_entity_id conflict for x/,
  );
  assert.ok(fs.readFileSync(path.join(root, "en", "pages", "x", "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(root, "en", "pages", "x", "entity_id.txt")).equals(entityBefore));
  assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBefore));
});

test("backfilled rename cannot claim a destination retired only later in global order", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)},
  ]);
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "d-x-to-z",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("z", ENTITY_D)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_D,
      old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const currentBefore = fs.readFileSync(path.join(root, "en", "pages", "x", "current.json"));
  const indexBefore = fs.readFileSync(path.join(root, "en", "index.json"));
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "backfill-a-y-to-x",
      captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
      lifecycleEvents: [{
        event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-01T00:00:00+00:00",
      }],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /lifecycle destination ownership conflict for x/,
  );
  assert.ok(fs.readFileSync(path.join(root, "en", "pages", "x", "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBefore));
});

test("from-corpus rejects foreign branch lifecycle history", () => {
  const corpusRoot = tempRoot();
  const branchRoot = path.join(corpusRoot, "en");
  const pageDir = path.join(branchRoot, "pages", "alpha");
  fs.mkdirSync(pageDir, {recursive: true});
  fs.writeFileSync(path.join(pageDir, "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(pageDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "seed", fullname: "alpha", entity_id: ENTITY_A,
    status: "active",
  }));
  fs.writeFileSync(path.join(pageDir, "api-response.json"), canonicalCorpusJsonBytes({
    fullname: "alpha", title: "Alpha", created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-02-01T00:00:00Z", content: "alpha", html: "<p>alpha</p>",
    html_capture_method: "single-page-get",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "jp", run_id: "foreign-run",
    events: [{
      event_type: "tombstone", branch: "jp", entity_id: ENTITY_A,
      old_slug: "alpha", new_slug: null, match_method: "owner_tombstone",
      observed_at: "2026-06-04T00:00:00+00:00", run_id: "foreign-run",
    }],
  }));
  const exportRoot = tempRoot();
  const result = spawnSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--from-corpus", corpusRoot,
    "--branch", "en",
    "--site", "scp-wiki",
    "--export-root", exportRoot,
    "--run-id", "foreign-history-cli",
    "--all-pages",
  ], {encoding: "utf8"});
  assert.equal(result.status, 2);
  assert.match(result.stderr, /lifecycle events branch mismatch: jp != en/);
  assert.ok(!fs.existsSync(path.join(exportRoot, "en")));
});

test("disk renamed/tombstoned marker newer than arrival keeps the slug retired", () => {
  for (const status of ["renamed", "tombstoned", "missing-timestamp"]) {
    const root = tempRoot();
    const branchRoot = path.join(root, "en");
    const xDir = path.join(branchRoot, "pages", "x");
    fs.mkdirSync(xDir, {recursive: true});
    fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_A}\n`);
    const marker = {
      schema_version: 1, run_id: "marker-run", fullname: "x",
      entity_id: ENTITY_A, status: status === "renamed" ? "renamed" : "tombstoned",
    };
    if (status === "renamed") marker.renamed_to = "y";
    if (status !== "missing-timestamp") {
      marker[status === "renamed" ? "renamed_at" : "tombstoned_at"] = "2026-06-02T00:00:00+00:00";
      marker.observed_at = "2026-06-02T00:00:00+00:00";
    }
    fs.writeFileSync(path.join(xDir, "current.json"), canonicalCorpusJsonBytes(marker));
    fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
      schema_version: 1, branch: "en", run_id: "arrival-run",
      events: [{
        event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-01T00:00:00+00:00", run_id: "arrival-run",
      }],
    }));
    const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
    const summary = exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT,
        payload: {...ownerPayload("x", ENTITY_A), content: "resurrected\n"}},
    ]);
    assert.deepEqual(summary.exported, []);
    assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
  }
});

test("strictly later arrival heals a stale disk marker", () => {
  const root = tempRoot();
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "stale-marker-run",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const staleMarker = JSON.parse(fs.readFileSync(path.join(root, "en", "pages", "x", "current.json"), "utf8"));
  staleMarker.renamed_at = "2026-06-01T00:00:00+00:00";
  staleMarker.observed_at = "2026-06-01T00:00:00+00:00";
  fs.writeFileSync(path.join(root, "en", "pages", "x", "current.json"), canonicalCorpusJsonBytes(staleMarker));
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "heal-via-later-arrival",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["x"]);
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_A);
});

test("occupancy timeline rejects rename into a slug reoccupied by a distinct owner", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)},
  ]);
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "d-leaves-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("z", ENTITY_D)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_D,
      old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "d-returns-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_D)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_D,
      old_slug: "z", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const currentBefore = fs.readFileSync(path.join(root, "en", "pages", "x", "current.json"));
  const indexBefore = fs.readFileSync(path.join(root, "en", "index.json"));
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "a-claims-occupied-x",
      captures: [],
      lifecycleEvents: [{
        event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-03T00:00:00+00:00",
      }],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /lifecycle destination ownership conflict for x/,
  );
  assert.ok(fs.readFileSync(path.join(root, "en", "pages", "x", "current.json")).equals(currentBefore));
  assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBefore));
});

test("valid gap backfill passes the global occupancy timeline", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const persistedEvents = [
    {event_type: "rename", branch: "en", entity_id: ENTITY_D,
      old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00", run_id: "prior-1"},
    {event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00", run_id: "prior-2"},
    {event_type: "rename", branch: "en", entity_id: ENTITY_D,
      old_slug: "z", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-04T00:00:00+00:00", run_id: "prior-3"},
  ];
  fs.mkdirSync(path.join(branchRoot, "pages", "x"), {recursive: true});
  fs.writeFileSync(path.join(branchRoot, "pages", "x", "entity_id.txt"), `${ENTITY_D}\n`);
  fs.writeFileSync(path.join(branchRoot, "pages", "x", "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "prior-3", fullname: "x", entity_id: ENTITY_D, status: "active",
  }));
  fs.mkdirSync(path.join(branchRoot, "pages", "w"), {recursive: true});
  fs.writeFileSync(path.join(branchRoot, "pages", "w", "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(branchRoot, "pages", "w", "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "prior-2", fullname: "w", entity_id: ENTITY_A, status: "active",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-3", events: persistedEvents,
  }));
  fs.writeFileSync(path.join(branchRoot, "index.json"), prettyCorpusJsonBytes({
    schema_version: 1,
    entities: {
      [ENTITY_A]: {
        entity_id: ENTITY_A, site: "scp-wiki", entity_type: "page",
        created_at: "2026-01-01T00:00:00Z", first_seen_at: "2026-01-01T00:00:00Z",
        last_observed_at: "2026-06-03T00:00:00+00:00",
        last_checked_run_id: "prior-2",
        last_status_confirmed_at: "2026-06-03T00:00:00+00:00",
        current_fullname: "w", current_title: "W", status: "active",
        aliases: {fullnames: ["x", "w"], titles: [], created_by_values: []}, flags: [],
      },
      [ENTITY_D]: {
        entity_id: ENTITY_D, site: "scp-wiki", entity_type: "page",
        created_at: "2026-01-01T00:00:00Z", first_seen_at: "2026-01-01T00:00:00Z",
        last_observed_at: "2026-06-04T00:00:00+00:00",
        last_checked_run_id: "prior-3",
        last_status_confirmed_at: "2026-06-04T00:00:00+00:00",
        current_fullname: "x", current_title: "X", status: "active",
        aliases: {fullnames: ["x", "z"], titles: [], created_by_values: []}, flags: [],
      },
    },
    by_site_created_at: {"scp-wiki|2026-01-01T00:00:00Z": [ENTITY_A, ENTITY_D]},
    pending_ambiguities: [],
  }));
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "gap-backfill",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(summary.lifecycle_event_count, 1);
  const merged = JSON.parse(fs.readFileSync(path.join(branchRoot, "lifecycle-events.json"), "utf8"));
  assert.deepEqual(
    merged.events.map((event) => [event.entity_id, event.old_slug, event.new_slug, event.run_id]),
    [
      [ENTITY_D, "x", "z", "prior-1"],
      [ENTITY_A, "y", "x", "gap-backfill"],
      [ENTITY_A, "x", "w", "prior-2"],
      [ENTITY_D, "z", "x", "prior-3"],
    ],
  );
  const index = readIndex(root);
  assertStrictEntityRecords(index);
  assert.equal(index.entities[ENTITY_A].current_fullname, "w");
  assert.equal(index.entities[ENTITY_A].last_checked_run_id, "prior-2");
  assert.equal(index.entities[ENTITY_A].last_status_confirmed_at, "2026-06-03T00:00:00+00:00");
  assert.equal(index.entities[ENTITY_D].current_fullname, "x");
  assert.equal(index.entities[ENTITY_D].last_checked_run_id, "prior-3");
  assert.equal(index.entities[ENTITY_D].last_status_confirmed_at, "2026-06-04T00:00:00+00:00");
});

test("recarrying an already-merged rename never regresses an active rename-back", () => {
  const root = tempRoot();
  const depart = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
    observed_at: "2026-06-01T00:00:00+00:00",
  };
  const returnHome = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
    observed_at: "2026-06-02T00:00:00+00:00",
  };
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "merged-depart",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [depart], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "merged-return",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)}],
    lifecycleEvents: [returnHome], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const currentBefore = fs.readFileSync(path.join(root, "en", "pages", "x", "current.json"));
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "recarry-depart",
    captures: [{
      transport: "owner-ledger", received_at: RECEIVED_AT,
      payload: {...ownerPayload("x", ENTITY_A), content: "fresh source\n"},
    }],
    lifecycleEvents: [depart], startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["x"]);
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_A);
  assert.equal(readCurrent(root, "x").run_id, "recarry-depart");
  assert.notDeepEqual(fs.readFileSync(path.join(root, "en", "pages", "x", "current.json")), currentBefore);
  const index = readIndex(root);
  assert.equal(index.entities[ENTITY_A].current_fullname, "x");
  assert.equal(index.entities[ENTITY_A].status, "active");
  assert.equal(index.entities[ENTITY_A].last_checked_run_id, "recarry-depart");
  assertStrictEntityRecords(index);
});

test("order-sensitive pre-history inference rejects backfill before a later departure-return pair", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  fs.mkdirSync(path.join(branchRoot, "pages", "x"), {recursive: true});
  fs.writeFileSync(path.join(branchRoot, "pages", "x", "entity_id.txt"), `${ENTITY_B}\n`);
  fs.writeFileSync(path.join(branchRoot, "pages", "x", "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "prior-6", fullname: "x", entity_id: ENTITY_B, status: "active",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-6",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
        observed_at: "2026-06-03T00:00:00+00:00", run_id: "prior-4"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_B,
        old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "prior-5"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_B,
        old_slug: "z", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-06T00:00:00+00:00", run_id: "prior-6"},
    ],
  }));
  const currentBefore = fs.readFileSync(path.join(branchRoot, "pages", "x", "current.json"));
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "bad-order-backfill",
      captures: [],
      lifecycleEvents: [{
        event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-02T00:00:00+00:00",
      }],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /lifecycle destination ownership conflict for x/,
  );
  assert.ok(fs.readFileSync(path.join(branchRoot, "pages", "x", "current.json")).equals(currentBefore));
});

test("legacy statusless active projection participates in contradictory live ownership check", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
  ]);
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.writeFileSync(path.join(xDir, "current.json"), canonicalCorpusJsonBytes({
    fullname: "x", entity_id: ENTITY_B,
  }));
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_B}\n`);
  const indexBefore = fs.readFileSync(path.join(branchRoot, "index.json"));
  const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
  assert.throws(
    () => exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("anchor", ENTITY_C)},
    ]),
    /contradictory live ownership for x/,
  );
  assert.ok(fs.readFileSync(path.join(branchRoot, "index.json")).equals(indexBefore));
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
});

test("contradictory live index and projection ownership fails closed", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
  ]);
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.writeFileSync(path.join(xDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "other-run", fullname: "x", entity_id: ENTITY_B, status: "active",
  }));
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_B}\n`);
  const indexBefore = fs.readFileSync(path.join(branchRoot, "index.json"));
  const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
  assert.throws(
    () => exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("anchor", ENTITY_C)},
    ]),
    /contradictory live ownership for x/,
  );
  assert.ok(fs.readFileSync(path.join(branchRoot, "index.json")).equals(indexBefore));
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
});

test("conflicting pre-history departures from the same slug fail closed", () => {
  const root = tempRoot();
  assert.throws(
    () => exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId: "conflicting-prehistory",
      captures: [],
      lifecycleEvents: [
        {event_type: "rename", branch: "en", entity_id: ENTITY_A,
          old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
          observed_at: "2026-06-01T00:00:00+00:00"},
        {event_type: "rename", branch: "en", entity_id: ENTITY_D,
          old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
          observed_at: "2026-06-02T00:00:00+00:00"},
      ],
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    }),
    /lifecycle timeline pre-history occupancy conflict for x/,
  );
});

test("from-corpus includes pending return events before filtering stored captures", () => {
  const corpusRoot = tempRoot();
  const branchRoot = path.join(corpusRoot, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(xDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "prior-run", fullname: "x", entity_id: ENTITY_A,
    status: "renamed", renamed_to: "y", observed_at: "2026-06-01T00:00:00+00:00",
  }));
  fs.writeFileSync(path.join(xDir, "api-response.json"), canonicalCorpusJsonBytes({
    fullname: "x", title: "X", created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-06-02T00:00:00Z", content: "returned source", html: "<p>returned</p>",
    html_capture_method: "single-page-get",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00", run_id: "prior-run",
    }],
  }));
  const eventsFile = path.join(corpusRoot, "pending-events.json");
  fs.writeFileSync(eventsFile, JSON.stringify({
    schema_version: 1, branch: "en",
    events: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
  }));
  const exportRoot = tempRoot();
  const stdout = execFileSync(process.execPath, [
    path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs"),
    "--from-corpus", corpusRoot, "--branch", "en", "--site", "scp-wiki",
    "--lifecycle-events", eventsFile,
    "--export-root", exportRoot, "--run-id", "pending-return", "--all-pages",
  ], {encoding: "utf8"});
  const summary = JSON.parse(stdout);
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["x"]);
  assert.equal(readCurrent(exportRoot, "x").status, "active");
});

test("capture-backed later owner departure is not misclassified as pre-history", () => {
  const root = tempRoot();
  exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)},
  ]);
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "a-leaves-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "b-created-at-x",
    captures: [{
      transport: "owner-ledger", received_at: "2026-06-02T00:00:00Z",
      payload: ownerPayload("x", ENTITY_B),
    }],
    startedAt: "2026-06-02T00:00:00Z", finishedAt: "2026-06-02T00:00:00Z",
  });
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "b-leaves-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("z", ENTITY_B)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_B,
      old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["z"]);
  assertStrictEntityRecords(readIndex(root));
});

test("four-step rename cycle stays chronological and retains active x", () => {
  const root = tempRoot();
  const events = [
    {event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00"},
    {event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00"},
    {event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00"},
    {event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "z", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-04T00:00:00+00:00"},
  ];
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "four-step",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("x", ENTITY_A)}],
    lifecycleEvents: [...events].reverse(),
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["x"]);
  const merged = JSON.parse(fs.readFileSync(path.join(root, "en", "lifecycle-events.json"), "utf8"));
  assert.deepEqual(
    merged.events.map((event) => [event.old_slug, event.new_slug]),
    [["x", "y"], ["y", "x"], ["x", "z"], ["z", "x"]],
  );
  assert.equal(readCurrent(root, "x").status, "active");
});

test("backfilled historical rename never overrides a later terminal tombstone", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const wDir = path.join(branchRoot, "pages", "w");
  fs.mkdirSync(wDir, {recursive: true});
  fs.writeFileSync(path.join(wDir, "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(wDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "tombstone-run", fullname: "w", entity_id: ENTITY_A,
    status: "tombstoned", tombstoned_at: "2026-06-04T00:00:00+00:00",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "tombstone-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
        observed_at: "2026-06-03T00:00:00+00:00", run_id: "rename-run"},
      {event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
        old_slug: "w", new_slug: null, match_method: "owner_tombstone",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "tombstone-run"},
    ],
  }));
  fs.writeFileSync(path.join(branchRoot, "index.json"), prettyCorpusJsonBytes({
    schema_version: 1,
    entities: {
      [ENTITY_A]: {
        entity_id: ENTITY_A, site: "scp-wiki", entity_type: "page",
        created_at: "2026-01-01T00:00:00Z", first_seen_at: "2026-01-01T00:00:00Z",
        last_observed_at: "2026-06-04T00:00:00+00:00",
        last_checked_run_id: "tombstone-run",
        last_status_confirmed_at: "2026-06-04T00:00:00+00:00",
        current_fullname: "w", current_title: "W", status: "tombstoned",
        aliases: {fullnames: ["x", "w"], titles: [], created_by_values: []}, flags: [],
      },
    },
    by_site_created_at: {}, pending_ambiguities: [],
  }));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "historical-backfill",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
      observed_at: "2026-06-02T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const entity = readIndex(root).entities[ENTITY_A];
  assert.equal(entity.status, "tombstoned");
  assert.equal(entity.current_fullname, "w");
  assert.equal(entity.last_checked_run_id, "tombstone-run");
  assert.equal(entity.last_status_confirmed_at, "2026-06-04T00:00:00+00:00");
  assert.equal(readCurrent(root, "w").status, "tombstoned");
});

test("replaying persisted history does not duplicate merged lifecycle events", () => {
  const root = tempRoot();
  const event = {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
    observed_at: "2026-06-01T00:00:00+00:00",
  };
  for (const runId of ["run-1", "run-2", "run-3", "run-4"]) {
    const historyPath = path.join(root, "en", "lifecycle-events.json");
    const replayed = fs.existsSync(historyPath)
      ? JSON.parse(fs.readFileSync(historyPath, "utf8")).events
      : [event];
    exportCorpusCaptures({
      exportRoot: root, branch: "en", site: "scp-wiki", runId,
      captures: [], lifecycleEvents: replayed,
      startedAt: STARTED_AT, finishedAt: STARTED_AT,
    });
    const merged = JSON.parse(fs.readFileSync(historyPath, "utf8"));
    assert.equal(merged.events.length, 1, `run ${runId} duplicated merged history`);
  }
});

test("backfilled historical rename never resurrects a terminally tombstoned entity", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const yDir = path.join(branchRoot, "pages", "y");
  fs.mkdirSync(yDir, {recursive: true});
  fs.writeFileSync(path.join(yDir, "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(yDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "tombstone-run", fullname: "y", entity_id: ENTITY_A,
    status: "tombstoned", tombstoned_at: "2026-06-03T00:00:00+00:00",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "tombstone-run",
    events: [{
      event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
      old_slug: "y", new_slug: null, match_method: "owner_tombstone",
      observed_at: "2026-06-03T00:00:00+00:00", run_id: "tombstone-run",
    }],
  }));
  fs.writeFileSync(path.join(branchRoot, "index.json"), prettyCorpusJsonBytes({
    schema_version: 1,
    entities: {
      [ENTITY_A]: {
        entity_id: ENTITY_A, site: "scp-wiki", entity_type: "page",
        created_at: "2026-01-01T00:00:00Z", first_seen_at: "2026-01-01T00:00:00Z",
        last_observed_at: "2026-06-03T00:00:00+00:00",
        last_checked_run_id: "tombstone-run",
        last_status_confirmed_at: "2026-06-03T00:00:00+00:00",
        current_fullname: "y", current_title: "Y", status: "tombstoned",
        aliases: {fullnames: ["x", "y"], titles: [], created_by_values: []}, flags: [],
      },
    },
    by_site_created_at: {}, pending_ambiguities: [],
  }));
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "historical-rename-backfill",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(summary.lifecycle_event_count, 1);
  const entity = readIndex(root).entities[ENTITY_A];
  assert.equal(entity.status, "tombstoned");
  assert.equal(entity.current_fullname, "y");
  assert.equal(entity.last_checked_run_id, "tombstone-run");
  assert.equal(entity.last_status_confirmed_at, "2026-06-03T00:00:00+00:00");
  assert.equal(readCurrent(root, "y").status, "tombstoned");
  assertStrictEntityRecords(readIndex(root));
});

test("earlier backfilled departure never overwrites the latest departure marker", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(xDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "final-run", fullname: "x", entity_id: ENTITY_A,
    status: "renamed", renamed_to: "v", observed_at: "2026-06-05T00:00:00+00:00",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "final-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-02T00:00:00+00:00", run_id: "run-1"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "w", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "run-2"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "x", new_slug: "v", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "final-run"},
    ],
  }));
  const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
  const summary = exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "backfill-x-to-w",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(summary.lifecycle_event_count, 1);
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
  assert.equal(readCurrent(root, "x").renamed_to, "v");
});

test("per-slug capture evidence survives later retirement across unrelated exports", () => {
  const root = tempRoot();
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "a-leaves-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("y", ENTITY_A)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
      observed_at: "2026-06-01T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "b-captured-at-x",
    captures: [{
      transport: "owner-ledger", received_at: "2026-06-02T00:00:00Z",
      payload: ownerPayload("x", ENTITY_B),
    }],
    startedAt: "2026-06-02T00:00:00Z", finishedAt: "2026-06-02T00:00:00Z",
  });
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "b-leaves-x",
    captures: [{transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("z", ENTITY_B)}],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_B,
      old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const currentBefore = fs.readFileSync(path.join(root, "en", "pages", "x", "current.json"));
  const summary = exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("u", ENTITY_C)},
  ]);
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["u"]);
  assert.ok(fs.readFileSync(path.join(root, "en", "pages", "x", "current.json")).equals(currentBefore));
});

test("global first_seen_at from another slug cannot excuse pre-history occupancy", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_B}\n`);
  fs.writeFileSync(path.join(xDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "prior-run", fullname: "x", entity_id: ENTITY_B,
    status: "renamed", renamed_to: "z", observed_at: "2026-06-03T00:00:00+00:00",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "x", new_slug: "y", match_method: "slug_binding_transition",
        observed_at: "2026-06-01T00:00:00+00:00", run_id: "run-1"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_B,
        old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
        observed_at: "2026-06-03T00:00:00+00:00", run_id: "prior-run"},
    ],
  }));
  fs.writeFileSync(path.join(branchRoot, "index.json"), prettyCorpusJsonBytes({
    schema_version: 1,
    entities: {
      [ENTITY_B]: {
        entity_id: ENTITY_B, site: "scp-wiki", entity_type: "page",
        created_at: "2026-06-02T00:00:00+00:00", first_seen_at: "2026-06-02T00:00:00+00:00",
        last_observed_at: "2026-06-03T00:00:00+00:00", last_checked_run_id: "prior-run",
        last_status_confirmed_at: "2026-06-03T00:00:00+00:00",
        current_fullname: "z", current_title: "Z", status: "active",
        aliases: {fullnames: ["w", "x", "z"], titles: [], created_by_values: []}, flags: [],
      },
    },
    by_site_created_at: {}, pending_ambiguities: [],
  }));
  assert.throws(
    () => exportOne(root, [
      {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("u", ENTITY_C)},
    ]),
    /lifecycle timeline pre-history occupancy conflict for x/,
  );
});

test("missing current.json still defers to the globally latest departure", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "final-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "y", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-02T00:00:00+00:00", run_id: "run-1"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "w", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "run-2"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_A,
        old_slug: "x", new_slug: "v", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "final-run"},
    ],
  }));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "backfill-x-to-w",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").status, "renamed");
  assert.equal(readCurrent(root, "x").renamed_to, "v");
  assert.equal(readCurrent(root, "x").observed_at, "2026-06-05T00:00:00+00:00");
});

test("cross-owner backfill with missing projection defers to slug terminal departure without stealing index", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  const zDir = path.join(branchRoot, "pages", "z");
  fs.mkdirSync(zDir, {recursive: true});
  fs.writeFileSync(path.join(zDir, "entity_id.txt"), `${ENTITY_D}\n`);
  fs.writeFileSync(path.join(zDir, "current.json"), canonicalCorpusJsonBytes({
    schema_version: 1, run_id: "prior-run", fullname: "z", entity_id: ENTITY_D, status: "active",
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "q", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "prior-run"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "prior-run"},
    ],
  }));
  fs.writeFileSync(path.join(branchRoot, "index.json"), prettyCorpusJsonBytes({
    schema_version: 1,
    entities: {
      [ENTITY_D]: {
        entity_id: ENTITY_D, site: "scp-wiki", entity_type: "page",
        created_at: "2026-01-01T00:00:00Z", first_seen_at: "2026-01-01T00:00:00Z",
        last_observed_at: "2026-06-05T00:00:00+00:00", last_checked_run_id: "prior-run",
        last_status_confirmed_at: "2026-06-05T00:00:00+00:00",
        current_fullname: "z", current_title: "Z", status: "active",
        aliases: {fullnames: ["q", "x", "z"], titles: [], created_by_values: []}, flags: [],
      },
    },
    by_site_created_at: {}, pending_ambiguities: [],
  }));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "cross-owner-backfill",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").status, "renamed");
  assert.equal(readCurrent(root, "x").renamed_to, "z");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_D);
  assert.equal(readCurrent(root, "x").observed_at, "2026-06-05T00:00:00+00:00");
  const index = readIndex(root);
  assertStrictEntityRecords(index);
  assert.equal(index.entities[ENTITY_D].current_fullname, "z");
  assert.equal(index.entities[ENTITY_D].status, "active");
  assert.equal(index.entities[ENTITY_D].last_checked_run_id, "prior-run");
  assert.deepEqual(index.entities[ENTITY_D].aliases.fullnames, ["q", "x", "z"]);
  assert.ok(index.entities[ENTITY_A] && typeof index.entities[ENTITY_A] === "object");
  assert.notEqual(index.entities[ENTITY_A].entity_id, ENTITY_D);
});

test("legacy timestampless marker is never overwritten by a cross-owner backfill", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "current.json"), canonicalCorpusJsonBytes({
    status: "renamed", renamed_to: "z", entity_id: ENTITY_D,
  }));
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "q", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "prior-run"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "prior-run"},
    ],
  }));
  const currentBefore = fs.readFileSync(path.join(xDir, "current.json"));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "timestampless-backfill",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBefore));
  assert.equal(readCurrent(root, "x").renamed_to, "z");
});

test("reconstructed marker and stale owner file stay consistent for later exports", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_A}\n`);
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "q", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "prior-run"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "prior-run"},
    ],
  }));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "backfill-x-to-w",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_D);
  assert.equal(readCurrent(root, "x").renamed_to, "z");
  assert.equal(readEntityIdFile(root, "x"), ENTITY_D);
  const summary = exportOne(root, [
    {transport: "owner-ledger", received_at: RECEIVED_AT, payload: ownerPayload("u", ENTITY_C)},
  ]);
  assert.deepEqual(summary.exported.map((item) => item.fullname), ["u"]);
});

test("correct terminal owner file permits reconstruction of missing departure marker", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_D}\n`);
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "q", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "prior-run"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "prior-run"},
    ],
  }));
  fs.writeFileSync(path.join(branchRoot, "index.json"), prettyCorpusJsonBytes({
    schema_version: 1,
    entities: {
      [ENTITY_D]: {
        entity_id: ENTITY_D, site: "scp-wiki", entity_type: "page",
        created_at: "2026-01-01T00:00:00Z", first_seen_at: "2026-01-01T00:00:00Z",
        last_observed_at: "2026-06-05T00:00:00+00:00", last_checked_run_id: "prior-run",
        last_status_confirmed_at: "2026-06-05T00:00:00+00:00",
        current_fullname: "z", current_title: "Z", status: "active",
        aliases: {fullnames: ["q", "x", "z"], titles: [], created_by_values: []}, flags: [],
      },
    },
    by_site_created_at: {}, pending_ambiguities: [],
  }));
  const backfill = [{
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
    observed_at: "2026-06-03T00:00:00+00:00",
  }];
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "terminal-owner-backfill",
    captures: [], lifecycleEvents: backfill,
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").status, "renamed");
  assert.equal(readCurrent(root, "x").renamed_to, "z");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_D);
  assert.equal(readEntityIdFile(root, "x"), ENTITY_D);
  assert.equal(readIndex(root).entities[ENTITY_D].current_fullname, "z");
  assert.equal(readIndex(root).entities[ENTITY_D].last_checked_run_id, "prior-run");
  const currentAfterFirst = fs.readFileSync(path.join(xDir, "current.json"));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "terminal-owner-replay",
    captures: [], lifecycleEvents: backfill,
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentAfterFirst));
  assert.equal(readEntityIdFile(root, "x"), ENTITY_D);
  assertStrictEntityRecords(readIndex(root));
});

test("unrelated unretired owner file is never clobbered by terminal reconstruction", () => {
  const root = tempRoot();
  const branchRoot = path.join(root, "en");
  const xDir = path.join(branchRoot, "pages", "x");
  fs.mkdirSync(xDir, {recursive: true});
  fs.writeFileSync(path.join(xDir, "entity_id.txt"), `${ENTITY_C}\n`);
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", run_id: "prior-run",
    events: [
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "q", new_slug: "x", match_method: "slug_binding_transition",
        observed_at: "2026-06-04T00:00:00+00:00", run_id: "prior-run"},
      {event_type: "rename", branch: "en", entity_id: ENTITY_D,
        old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
        observed_at: "2026-06-05T00:00:00+00:00", run_id: "prior-run"},
    ],
  }));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "unrelated-owner-backfill",
    captures: [],
    lifecycleEvents: [{
      event_type: "rename", branch: "en", entity_id: ENTITY_A,
      old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
      observed_at: "2026-06-03T00:00:00+00:00",
    }],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readEntityIdFile(root, "x"), ENTITY_C);
  assert.equal(fs.existsSync(path.join(xDir, "current.json")), false);
});

const CROSS_OWNER_MOVES = [
  {
    event_type: "rename", branch: "en", entity_id: ENTITY_A,
    old_slug: "x", new_slug: "w", match_method: "slug_binding_transition",
    observed_at: "2026-06-03T00:00:00+00:00",
  },
  {
    event_type: "rename", branch: "en", entity_id: ENTITY_D,
    old_slug: "q", new_slug: "x", match_method: "slug_binding_transition",
    observed_at: "2026-06-04T00:00:00+00:00",
  },
  {
    event_type: "rename", branch: "en", entity_id: ENTITY_D,
    old_slug: "x", new_slug: "z", match_method: "slug_binding_transition",
    observed_at: "2026-06-05T00:00:00+00:00",
  },
];

function seedCrossOwnerHandover(root) {
  return exportOne(root, [{
    received_at: "2026-06-02T00:00:00+00:00",
    payload: ownerPayload("x", ENTITY_A),
  }], {runId: "seed-cross-owner"});
}

test("separate cross-owner moves retire the old projection without reusing its capture", () => {
  const root = tempRoot();
  const xDir = path.join(root, "en", "pages", "x");
  const [eventA, eventDQToX, eventDXToZ] = CROSS_OWNER_MOVES;
  const [seed] = seedCrossOwnerHandover(root).exported;
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "forward-cross-owner-01",
    captures: [], lifecycleEvents: [eventA],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").status, "renamed");
  assert.equal(readCurrent(root, "x").renamed_to, "w");
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_A);
  assert.equal(readEntityIdFile(root, "x"), ENTITY_A);

  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "forward-cross-owner-02",
    captures: [], lifecycleEvents: [eventDQToX],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.equal(readCurrent(root, "x").renamed_to, "w");
  assert.equal(readEntityIdFile(root, "x"), ENTITY_A);

  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "forward-cross-owner-03",
    captures: [], lifecycleEvents: [eventDXToZ],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  const currentX = readCurrent(root, "x");
  assert.equal(currentX.status, "renamed");
  assert.equal(currentX.renamed_to, "z");
  assert.equal(currentX.entity_id, ENTITY_D);
  assert.equal(currentX.observed_at, eventDXToZ.observed_at);
  assert.equal(currentX.run_id, "forward-cross-owner-03");
  assert.equal("capture_id" in currentX, false);
  assert.equal("payload_sha256" in currentX, false);
  for (const file of ["api-response.json", "source.wikidot.txt", "meta.json", "html.xmlrpc.html"]) {
    assert.equal(fs.existsSync(path.join(xDir, file)), false);
  }
  assert.ok(fs.existsSync(path.join(root, "en", "by-uuid", ENTITY_A, "snapshots", `${seed.capture_id}.json`)));
  assert.equal(readEntityIdFile(root, "x"), ENTITY_D);
  const index = readIndex(root);
  assertStrictEntityRecords(index);
  assert.equal(index.entities[ENTITY_D].current_fullname, "z");
  assert.equal(index.entities[ENTITY_D].status, "active");
  assert.deepEqual(index.entities[ENTITY_D].aliases.fullnames, ["q", "x", "z"]);
  assert.equal(index.entities[ENTITY_A].current_fullname, "w");
  assert.ok(!Object.values(index.entities).some(
    (entity) => entity.status === "active" && entity.current_fullname === "x",
  ));

  const currentBytes = fs.readFileSync(path.join(xDir, "current.json"));
  const entityBytes = fs.readFileSync(path.join(xDir, "entity_id.txt"));
  const indexBytes = fs.readFileSync(path.join(root, "en", "index.json"));
  exportCorpusCaptures({
    exportRoot: root, branch: "en", site: "scp-wiki", runId: "forward-cross-owner-replay",
    captures: [], lifecycleEvents: [eventA, eventDQToX, eventDXToZ],
    startedAt: STARTED_AT, finishedAt: STARTED_AT,
  });
  assert.ok(fs.readFileSync(path.join(xDir, "current.json")).equals(currentBytes));
  assert.ok(fs.readFileSync(path.join(xDir, "entity_id.txt")).equals(entityBytes));
  assert.ok(fs.readFileSync(path.join(root, "en", "index.json")).equals(indexBytes));
});

test("batched cross-owner moves retire the original projection and allow replay", () => {
  for (const split of [2, 3]) {
    const root = tempRoot();
    seedCrossOwnerHandover(root);
    exportOne(root, [], {runId: "handover-batch", lifecycleEvents: CROSS_OWNER_MOVES.slice(0, split)});
    assert.equal(readCurrent(root, "x").status, "renamed");
    assert.equal(readCurrent(root, "x").entity_id, split === 2 ? ENTITY_A : ENTITY_D);
    if (split === 2) {
      exportOne(root, [], {runId: "handover-departure", lifecycleEvents: CROSS_OWNER_MOVES.slice(2)});
    }
    assert.equal(readCurrent(root, "x").entity_id, ENTITY_D);
    assert.equal(readCurrent(root, "x").renamed_to, "z");
    assert.equal("capture_id" in readCurrent(root, "x"), false);
    assert.equal(readIndex(root).entities[ENTITY_A].current_fullname, "w");
    assert.equal(readIndex(root).entities[ENTITY_D].current_fullname, "z");
    const projectionBefore = readCurrent(root, "x");
    const indexBefore = readIndex(root);
    exportOne(root, [], {runId: "handover-replay", lifecycleEvents: CROSS_OWNER_MOVES});
    assert.deepEqual(readCurrent(root, "x"), projectionBefore);
    assert.deepEqual(readIndex(root), indexBefore);
  }
});

test("capture-only exports honor the incoming live owner over a retired projection", () => {
  const root = tempRoot();
  seedCrossOwnerHandover(root);
  for (const [i, event] of CROSS_OWNER_MOVES.slice(0, 2).entries()) {
    exportOne(root, [], {runId: `handover-${i}`, lifecycleEvents: [event]});
  }
  const markerBefore = readCurrent(root, "x");
  const indexBefore = readIndex(root);
  assert.equal(markerBefore.entity_id, ENTITY_A);
  assert.equal(indexBefore.entities[ENTITY_D].current_fullname, "x");
  assert.throws(() => exportOne(root, [{
    received_at: "2026-06-05T00:00:00+00:00", payload: ownerPayload("x", ENTITY_C),
  }], {runId: "conflicting-capture"}), /owner_entity_id conflict for x/);
  assert.deepEqual(readCurrent(root, "x"), markerBefore);
  assert.deepEqual(readIndex(root), indexBefore);
  assert.equal(fs.existsSync(path.join(root, "en", "_runs", "conflicting-capture")), false);
  const [{entity_id: owner}] = exportOne(root, [{
    received_at: "2026-06-05T00:00:00+00:00", payload: {...FALLBACK_PAYLOAD, fullname: "x"},
  }], {runId: "ownerless-capture"}).exported;
  assert.equal(owner, ENTITY_D);
  assert.equal(readCurrent(root, "x").entity_id, ENTITY_D);
  assert.equal(readCurrent(root, "x").status, "active");
  assert.equal(readIndex(root).entities[ENTITY_A].current_fullname, "w");
  exportOne(root, [], {runId: "ownerless-replay", lifecycleEvents: CROSS_OWNER_MOVES.slice(0, 2)});
});

test("CLI rejects a foreign lifecycle envelope containing a local event", () => {
  const root = tempRoot();
  const capturesFile = path.join(root, "captures.jsonl");
  const eventsFile = path.join(root, "lifecycle-events.json");
  const exportRoot = path.join(root, "export");
  fs.writeFileSync(capturesFile, "");
  fs.writeFileSync(eventsFile, JSON.stringify({
    schema_version: 1, branch: "jp", events: [CROSS_OWNER_MOVES[0]],
  }));
  const cli = path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs");
  for (const extraArgs of [[], ["--dry-run"]]) {
    const result = spawnSync(process.execPath, [
      cli, "--captures", capturesFile, "--lifecycle-events", eventsFile,
      "--export-root", exportRoot, "--branch", "en", "--site", "scp-wiki",
      ...extraArgs,
    ], {encoding: "utf8"});
    assert.equal(result.status, 2, result.stdout);
    assert.match(result.stderr, /lifecycle events branch mismatch: jp != en/);
    assert.equal(fs.existsSync(exportRoot), false);
  }
});

test("CLI rejects a foreign lifecycle site containing a local event", () => {
  const root = tempRoot();
  const capturesFile = path.join(root, "captures.jsonl");
  const eventsFile = path.join(root, "lifecycle-events.json");
  const exportRoot = path.join(root, "export");
  fs.writeFileSync(capturesFile, "");
  fs.writeFileSync(eventsFile, JSON.stringify({
    schema_version: 1, branch: "en", site: "scp-jp", events: [CROSS_OWNER_MOVES[0]],
  }));
  const cli = path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs");
  for (const extraArgs of [[], ["--dry-run"]]) {
    const result = spawnSync(process.execPath, [
      cli, "--captures", capturesFile, "--lifecycle-events", eventsFile,
      "--export-root", exportRoot, "--branch", "en", "--site", "scp-wiki",
      ...extraArgs,
    ], {encoding: "utf8"});
    assert.equal(result.status, 2, result.stdout);
    assert.match(result.stderr, /lifecycle events site mismatch/);
    assert.equal(fs.existsSync(exportRoot), false);
  }
});

test("from-corpus rejects foreign-site history before filtering legacy projections", () => {
  const corpusRoot = tempRoot();
  const exportRoot = tempRoot();
  const branchRoot = path.join(corpusRoot, "en");
  for (const [fullname, owner] of [["x", ENTITY_A], ["y", ENTITY_B]]) {
    const pageDir = path.join(branchRoot, "pages", fullname);
    fs.mkdirSync(pageDir, {recursive: true});
    fs.writeFileSync(path.join(pageDir, "api-response.json"), canonicalCorpusJsonBytes({
      ...FALLBACK_PAYLOAD, fullname,
    }));
    fs.writeFileSync(path.join(pageDir, "entity_id.txt"), `${owner}\n`);
  }
  fs.writeFileSync(path.join(branchRoot, "lifecycle-events.json"), canonicalCorpusJsonBytes({
    schema_version: 1, branch: "en", site: "scp-jp", events: [CROSS_OWNER_MOVES[0]],
  }));
  const cli = path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs");
  for (const extraArgs of [["--dry-run"], []]) {
    const result = spawnSync(process.execPath, [
      cli, "--from-corpus", corpusRoot, "--all-pages", "--export-root", exportRoot,
      "--branch", "en", "--site", "scp-wiki", ...extraArgs,
    ], {encoding: "utf8"});
    assert.equal(result.status, 2, result.stdout);
    assert.match(result.stderr, /lifecycle events site mismatch/);
    assert.equal(fs.existsSync(path.join(exportRoot, "en")), false);
  }
});

test("from-corpus suppresses captures behind legacy retirement markers without snapshot references", () => {
  const corpusRoot = tempRoot();
  const exportRoot = tempRoot();
  exportOne(corpusRoot, [
    {payload: ownerPayload("x", ENTITY_A)},
    {payload: ownerPayload("y", ENTITY_B)},
  ]);
  exportOne(corpusRoot, [], {runId: "rename", lifecycleEvents: CROSS_OWNER_MOVES.slice(0, 1)});
  const pageDir = path.join(corpusRoot, "en", "pages", "x");
  const marker = readCurrent(corpusRoot, "x");
  assert.equal(marker.status, "renamed");
  delete marker.capture_id;
  delete marker.payload_sha256;
  fs.writeFileSync(path.join(pageDir, "current.json"), canonicalCorpusJsonBytes(marker));
  fs.unlinkSync(path.join(pageDir, "entity_id.txt"));
  const cli = path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs");
  const args = [
    cli, "--from-corpus", corpusRoot, "--all-pages", "--export-root", exportRoot,
    "--branch", "en", "--site", "scp-wiki",
  ];
  const dryRun = spawnSync(process.execPath, [...args, "--dry-run"], {encoding: "utf8"});
  assert.equal(dryRun.status, 0, dryRun.stderr);
  assert.deepEqual(JSON.parse(dryRun.stdout).exportable, ["y"]);
  const reexport = spawnSync(process.execPath, args, {encoding: "utf8"});
  assert.equal(reexport.status, 0, reexport.stderr);
  assert.deepEqual(JSON.parse(reexport.stdout).exported.map(({fullname}) => fullname), ["y"]);
  assert.equal(readCurrent(exportRoot, "y").entity_id, ENTITY_B);
  assert.equal(fs.existsSync(path.join(exportRoot, "en", "pages", "x")), false);
});

test("CLI rejects foreign outer capture scope with an unscoped raw payload", () => {
  const root = tempRoot();
  const capturesFile = path.join(root, "captures.jsonl");
  const exportRoot = path.join(root, "export");
  const cli = path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs");
  for (const [scope, field] of [
    [{branch: "jp", site: "scp-jp"}, "branch"],
    [{branch: "en", site: "scp-jp"}, "site"],
    [{method: "pages.get_one", request: {site: "scp-jp", page: "x"}}, "site"],
  ]) {
    fs.writeFileSync(capturesFile, JSON.stringify({
      ...scope, payload: {...FALLBACK_PAYLOAD, fullname: "x"},
    }) + "\n");
    for (const extraArgs of [[], ["--dry-run"]]) {
      const result = spawnSync(process.execPath, [
        cli, "--captures", capturesFile, "--export-root", exportRoot,
        "--branch", "en", "--site", "scp-wiki", ...extraArgs,
      ], {encoding: "utf8"});
      assert.equal(result.status, 2, result.stdout);
      assert.match(result.stderr, new RegExp(`capture ${field} mismatch`));
      assert.equal(fs.existsSync(exportRoot), false);
    }
  }
});

test("a tombstoned payload and its matching event write only a retired projection", () => {
  const root = tempRoot();
  const lifecycleEvents = [{
    event_type: "tombstone", branch: "en", entity_id: ENTITY_A,
    old_slug: "x", new_slug: null, match_method: "owner_tombstone",
    observed_at: "2026-06-03T00:00:00+00:00",
  }];
  const summary = exportOne(root, [{
    payload: {...ownerPayload("x", ENTITY_A), lifecycle_status: "tombstoned"},
  }], {lifecycleEvents});
  assert.deepEqual(summary.exported, []);
  assert.equal(summary.response_count, 0);
  assert.equal(summary.lifecycle_event_count, 1);
  assert.equal(readCurrent(root, "x").status, "tombstoned");
  assert.equal(fs.existsSync(path.join(root, "en", "pages", "x", "api-response.json")), false);
  assert.ok(readProjectionRetirements(path.join(root, "en"), "en").has(`${ENTITY_A}\0x`));
  exportOne(root, [], {runId: "replay-tombstone", lifecycleEvents});
  assert.equal(readIndex(root).entities[ENTITY_A].status, "tombstoned");
});

test("wrapper-level tombstoned capture is rejected in dry-run, CLI, and exportCorpusCaptures", () => {
  const root = tempRoot();
  const capturesFile = path.join(root, "captures.jsonl");
  const exportRoot = path.join(root, "export");
  const cli = path.join(PACKAGE_ROOT, "scripts", "export-corpus-captures.mjs");
  const record = {
    lifecycle_status: "tombstoned",
    payload: ownerPayload("x", ENTITY_A),
  };
  fs.writeFileSync(capturesFile, `${JSON.stringify(record)}\n`);
  const dryRun = spawnSync(process.execPath, [
    cli, "--captures", capturesFile, "--export-root", exportRoot,
    "--branch", "en", "--site", "scp-wiki", "--dry-run",
  ], {encoding: "utf8"});
  assert.equal(dryRun.status, 3, dryRun.stderr);
  const drySummary = JSON.parse(dryRun.stdout);
  assert.deepEqual(drySummary.exportable, []);
  assert.match(drySummary.not_exportable[0].reason, /tombstoned/);
  const real = spawnSync(process.execPath, [
    cli, "--captures", capturesFile, "--export-root", exportRoot,
    "--branch", "en", "--site", "scp-wiki",
  ], {encoding: "utf8"});
  assert.equal(real.status, 3, real.stderr);
  assert.deepEqual(JSON.parse(real.stdout).exported, []);
  assert.equal(fs.existsSync(path.join(exportRoot, "en", "pages", "x")), false);
  const direct = exportCorpusCaptures({
    exportRoot, branch: "en", site: "scp-wiki", runId: "wrapper-tombstone",
    captures: [record],
  });
  assert.deepEqual(direct.exported, []);
  assert.match(direct.not_exportable[0].reason, /tombstoned/);
  assert.equal(fs.existsSync(path.join(exportRoot, "en", "pages", "x")), false);
});

test("malformed lifecycle_status values stay not_exportable without aborting the batch", () => {
  const malformed = {
    transport: "owner-ledger",
    received_at: RECEIVED_AT,
    payload: ownerPayload("alpha", ENTITY_A),
    lifecycle_status: {toString: null},
  };
  assert.equal(typeof captureRecordProblem(malformed), "string");
  assert.match(captureRecordProblem(malformed), /lifecycle_status is not active/);
  const root = tempRoot();
  const summary = exportOne(root, [
    malformed,
    {
      transport: "owner-ledger",
      received_at: RECEIVED_AT,
      payload: ownerPayload("beta", ENTITY_B),
    },
  ]);
  assert.equal(summary.exported.length, 1);
  assert.equal(summary.exported[0].fullname, "beta");
  assert.equal(summary.not_exportable.length, 1);
  assert.equal(summary.not_exportable[0].fullname, "alpha");
  assert.match(summary.not_exportable[0].reason, /lifecycle_status is not active/);
  assert.equal(fs.existsSync(path.join(root, "en", "pages", "beta")), true);
  assert.equal(fs.existsSync(path.join(root, "en", "pages", "alpha")), false);
});

test("duplicate capture ranking preserves sub-millisecond timestamps", () => {
  const older = {
    transport: "owner-ledger",
    received_at: "2026-02-01T00:00:00.000001Z",
    payload: ownerPayload("alpha", ENTITY_A, {
      content: "zzz older\n",
      html: "<p>zzz older</p>\n",
      updated_at: "2026-02-01T00:00:00+00:00",
    }),
  };
  const newer = {
    transport: "owner-ledger",
    received_at: "2026-02-01T00:00:00.000002Z",
    payload: ownerPayload("alpha", ENTITY_A, {
      content: "aaa newer\n",
      html: "<p>aaa newer</p>\n",
      updated_at: "2026-02-01T00:00:00+00:00",
    }),
  };
  for (const captures of [[older, newer], [newer, older]]) {
    const root = tempRoot();
    const summary = exportOne(root, captures, {runId: "sub-ms-rank"});
    assert.equal(summary.exported.length, 1);
    assert.equal(
      fs.readFileSync(path.join(root, "en", "pages", "alpha", "source.wikidot.txt"), "utf8"),
      "aaa newer\n",
    );
  }
});

test("inferred transport uses the final resolved exported captures", () => {
  const ownerlessPayload = ownerPayload("alpha", ENTITY_A, {
    content: "older ownerless\n",
    html: "<p>older ownerless</p>\n",
    updated_at: "2026-02-01T00:00:00+00:00",
  });
  delete ownerlessPayload.owner_entity_id;
  const older = {
    transport: "wikidot.py-fallback",
    received_at: "2026-02-01T00:00:01+00:00",
    payload: ownerlessPayload,
  };
  const newer = {
    transport: "owner-ledger",
    received_at: "2026-02-02T00:00:01+00:00",
    payload: ownerPayload("alpha", ENTITY_A, {
      content: "newer owned\n",
      html: "<p>newer owned</p>\n",
      updated_at: "2026-02-02T00:00:00+00:00",
    }),
  };
  for (const [name, captures] of [["oldest-first", [older, newer]], ["newest-first", [newer, older]]]) {
    const root = tempRoot();
    const summary = exportOne(root, captures, {runId: `resolved-transport-${name}`});
    assert.equal(summary.exported.length, 1);
    assert.equal(summary.transport, "owner-ledger");
    assert.equal(manifestFor(root, `resolved-transport-${name}`).transport, "owner-ledger");
    assert.equal(
      fs.readFileSync(path.join(root, "en", "pages", "alpha", "source.wikidot.txt"), "utf8"),
      "newer owned\n",
    );
  }
  const overrideRoot = tempRoot();
  const overridden = exportOne(overrideRoot, [older, newer], {
    runId: "resolved-transport-override",
    transport: "xmlrpc",
  });
  assert.equal(overridden.transport, "xmlrpc");
  assert.equal(manifestFor(overrideRoot, "resolved-transport-override").transport, "xmlrpc");
});
