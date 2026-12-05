import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  ASSEMBLED_PAGE_BATCH_SCHEMA,
  ASSEMBLED_PAGE_OBSERVATION_SCHEMA,
  compareAssembledPage,
  compareAssembledSet,
  DEFAULT_VISUAL_WIDTHS,
  NOISE_CLASSES,
  projectAssembledPage,
  representativeCoverageErrors,
} from "../src/assembled-page-compare.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const pageSetPath = path.join(here, "..", "fixtures", "assembled-pages", "scp-wiki-representative.json");
const sourcePath = path.join(here, "..", "src", "assembled-page-compare.mjs");
const cliPath = path.join(here, "..", "scripts", "compare-assembled-pages.mjs");

const front = {
  id: "front",
  role: "front",
  slug: "main",
  paths: ["/", "/main"],
  volatile_regions: [
    { kind: "heading_text", value: "Newest Pages" },
    { kind: "heading_text", value: "Hot Pages" },
  ],
};

function reference(html, overrides = {}) {
  return {
    schema: ASSEMBLED_PAGE_OBSERVATION_SCHEMA,
    provenance: "frozen_capture",
    evidence_id: "frozen-front",
    page_id: "front",
    slug: "main",
    url: "https://scp-wiki.wikidot.com/main",
    html,
    ...overrides,
  };
}

function subject(html, overrides = {}) {
  return {
    schema: ASSEMBLED_PAGE_OBSERVATION_SCHEMA,
    provenance: "local",
    origin: "https://scp-wiki.wikijump.localhost",
    page_id: "front",
    slug: "main",
    url: "https://scp-wiki.wikijump.localhost/main",
    html,
    ...overrides,
  };
}

function compared(referenceHtml, subjectHtml, page = front, extra = {}) {
  return compareAssembledPage({
    page,
    reference: reference(referenceHtml),
    subject: subject(subjectHtml),
    ...extra,
  });
}

function categories(result, check = "structural") {
  return result.checks[check].findings.filter((item) => !item.informational).map((item) => item.category);
}

const rect = (overrides = {}) => ({ x: 0, y: 0, width: 800, height: 600, ...overrides });

function layoutTrace(width) {
  return {
    root_selector: "#page-content",
    element_count: 1,
    captured_count: 1,
    truncated: false,
    incomplete_image_count: 0,
    elements: [
      {
        path: "div[1]",
        tag: "div",
        id: "page-content",
        classes: [],
        direct_text_sha256: "same",
        child_element_count: 0,
        rect: rect({ width }),
        style: { display: "block", "font-size": "16px" },
      },
    ],
  };
}

test("representative page set covers the four assembled-page roles", () => {
  const pageSet = JSON.parse(fs.readFileSync(pageSetPath, "utf8"));
  assert.deepEqual(representativeCoverageErrors(pageSet), []);
  assert.deepEqual(pageSet.visual_widths, [...DEFAULT_VISUAL_WIDTHS]);
  assert.deepEqual(
    pageSet.pages.map((page) => [page.role, page.slug]),
    [
      ["front", "main"],
      ["article", "scp-173"],
      ["hub", "scp-series"],
      ["component", "component:image-block"],
    ],
  );
  assert.deepEqual(pageSet.pages[0].paths, ["/", "/main"]);
  assert.deepEqual(
    pageSet.pages[0].volatile_regions.map((region) => region.value),
    ["Newest Pages", "Hot Pages"],
  );
  assert.ok(NOISE_CLASSES.includes("csp_nonce"));
  assert.ok(NOISE_CLASSES.includes("sync_lag_rows"));
});

test("a page set without a required role is rejected", () => {
  const pageSet = JSON.parse(fs.readFileSync(pageSetPath, "utf8"));
  pageSet.pages = pageSet.pages.filter((page) => page.role !== "hub");
  assert.ok(representativeCoverageErrors(pageSet).some((error) => error.includes("hub")));
});

test("local output cannot be the reference and live reads must be read-only", () => {
  const localReference = compared("<p>Alpha</p>", "<p>Alpha</p>");
  const swapped = compareAssembledPage({
    page: front,
    reference: subject("<p>Alpha</p>"),
    subject: reference("<p>Alpha</p>"),
  });
  assert.equal(swapped.verdict, "invalid");
  assert.match(swapped.checks.structural.findings[0].detail, /reference provenance/);

  const live = compareAssembledPage({
    page: front,
    reference: reference("<p>Alpha</p>", {
      provenance: "live_readonly",
      evidence_id: undefined,
      read_only: true,
    }),
    subject: subject("<p>Alpha</p>", { provenance: "standing", origin: "https://standing.example" }),
  });
  assert.equal(live.verdict, "match");
  assert.equal(live.provenance.reference, "live_readonly");
  assert.equal(live.provenance.subject, "standing");

  const mutated = compareAssembledPage({
    page: front,
    reference: reference("<p>Alpha</p>", {
      provenance: "live_readonly",
      evidence_id: undefined,
      read_only: true,
      mutated: true,
    }),
    subject: subject("<p>Alpha</p>"),
  });
  assert.equal(mutated.verdict, "invalid");
  assert.equal(localReference.checks.visual.verdict, "not_captured");
  assert.notEqual(localReference.checks.visual.kind, localReference.checks.structural.kind);
});

test("a full document compares the body and normalizes a head nonce", () => {
  const html = (nonce) => `<!doctype html><html><head><title>Front</title><script nonce="${nonce}"></script></head><body><div id="page-title">Front</div><p>Alpha</p></body></html>`;
  const result = compared(html("aaa"), html("bbb"));
  assert.equal(result.checks.structural.verdict, "match", JSON.stringify(result.checks.structural.findings));
  assert.ok(result.noise_classes.includes("csp_nonce"));
});

test("csp nonces, csrf fields, and session tokens normalize", () => {
  const html = (nonce, token, session) => `<script nonce="${nonce}"></script>
<meta http-equiv="Content-Security-Policy" content="script-src 'nonce-${nonce}'">
<input type="hidden" name="csrf_token" value="${token}">
<input type="hidden" name="session_id" value="${session}">
<p>Alpha</p>`;
  const result = compared(html("aaa", "token-1", "session-1"), html("bbb", "token-2", "session-2"));
  assert.equal(result.checks.structural.verdict, "match");
  assert.ok(result.noise_classes.includes("csp_nonce"));
  assert.ok(result.noise_classes.includes("csrf_session"));
});

test("timestamps normalize and revision numbers stay compared", () => {
  const result = compared(
    "<p>edited 2 Jul 2026, 04:58 (156 days ago)</p>",
    "<p>edited 2 Dec 2026, 03:26 (4 days ago)</p>",
  );
  assert.equal(result.checks.structural.verdict, "match");
  assert.ok(result.noise_classes.includes("timestamp"));

  const revision = compared(
    "<p>page revision: 536, last edited: 2 Jul 2026, 04:58 (156 days ago)</p>",
    "<p>page revision: 605, last edited: 2 Dec 2026, 03:26 (4 days ago)</p>",
  );
  assert.ok(categories(revision).includes("key_text"));
  assert.match(revision.checks.structural.findings.find((item) => item.category === "key_text").reference, /536/);
  assert.match(revision.checks.structural.findings.find((item) => item.category === "key_text").subject, /605/);
});

test("declared sync-lag rows ignore membership and keep surrounding text", () => {
  const html = (newest, hot, calendar) => `<h2>Newest Pages</h2>
<div class="list-pages-box"><div class="list-pages-item">${newest}</div></div>
<p>${calendar}</p>
<h2>Hot Pages</h2>
<ul><li>${hot}</li><li>extra</li></ul>`;
  const result = compared(
    html("SCP-1 by Alice 3 hours ago", "SCP-9", "See Event Calendar"),
    html("SCP-2 by Bob 1 minute ago", "SCP-8", "See Event Calendar"),
  );
  assert.equal(result.checks.structural.verdict, "match", JSON.stringify(result.checks.structural.findings));
  assert.ok(result.noise_classes.includes("sync_lag_rows"));
  assert.equal(projectAssembledPage(html("SCP-1", "SCP-9", "See Event Calendar"), {
    regions: front.volatile_regions,
  }).key_text.includes("SCP-1"), false);

  const surrounding = compared(
    html("SCP-1", "SCP-9", "See Event Calendar"),
    html("SCP-2", "SCP-8", "See the calendar"),
  );
  assert.ok(categories(surrounding).includes("key_text"));
});

test("a list that is not the heading's next sibling stays in the comparison", () => {
  const html = (row) => `<h2>Newest Pages</h2><p>Intro</p><div class="list-pages-box">${row}</div>`;
  const result = compared(html("Row one"), html("Row two"));
  assert.ok(categories(result).includes("key_text"));
});

test("element id and class token regions drop their interior", () => {
  const page = {
    ...front,
    volatile_regions: [
      { kind: "element_id", value: "newest" },
      { kind: "class_token", value: "hot-list" },
    ],
  };
  const html = (newest, hot) => `<div id="newest"><p>${newest}</p></div><div class="hot-list"><p>${hot}</p></div><p>Kept</p>`;
  const result = compared(html("one", "two"), html("three", "four"), page);
  assert.equal(result.checks.structural.verdict, "match", JSON.stringify(result.checks.structural.findings));
  assert.ok(result.noise_classes.includes("sync_lag_rows"));
});

test("file host names normalize and a different file path does not", () => {
  const referenceHtml = '<img alt="seal" src="http://scp-wiki.wdfiles.com/local--files/main/seal.png?v=1">';
  const subjectHtml = '<img alt="seal" src="https://scp-wiki.wjfiles.localhost/local--files/main/seal.png?v=2">';
  const result = compared(referenceHtml, subjectHtml);
  assert.equal(result.checks.structural.verdict, "match", JSON.stringify(result.checks.structural.findings));
  assert.ok(result.noise_classes.includes("hostname_map"));
  assert.ok(result.noise_classes.includes("cache_buster"));

  const missing = compared(
    referenceHtml,
    '<img alt="seal" src="https://scp-wiki.wjfiles.localhost/local--files/main/other.png">',
  );
  assert.ok(categories(missing).includes("resource_url"));
});

test("titles, page titles, chrome actions, and module output are structural", () => {
  const html = (title, action, tab) => `<title>${title}</title>
<div id="page-title">${title}</div>
<div class="yui-navset"><ul><li>${tab}</li></ul></div>
<div id="page-options-bottom"><a href="/edit/main">Edit</a><a href="/rate/main">${action}</a></div>`;
  const match = compared(html("Front", "Rate (+10)", "Tab A"), html("Front", "Rate (+10)", "Tab A"));
  assert.equal(match.checks.structural.verdict, "match", JSON.stringify(match.checks.structural.findings));

  const rate = compared(html("Front", "Rate (+615)", "Tab A"), html("Front", "Rate (+676)", "Tab A"));
  assert.ok(categories(rate).includes("chrome_actions"));

  const title = compared(html("Front", "Rate (+10)", "Tab A"), html("Other", "Rate (+10)", "Tab A"));
  assert.ok(categories(title).includes("title"));
  assert.ok(categories(title).includes("page_title"));

  const module = compared(html("Front", "Rate (+10)", "Tab A"), html("Front", "Rate (+10)", "Tab B"));
  assert.ok(categories(module).includes("module_output"));
});

test("front-page calibration separates sync lag from broken images and license text", () => {
  const html = ({ row, license, rate, src }) => `<div id="page-title">Front</div>
<script nonce="nonce-${row.length}"></script>
<input type="hidden" name="wikidot_token" value="token-${row}">
<h2>Newest Pages</h2>
<div class="list-pages-box"><div class="list-pages-item">${row}</div></div>
<p>See Event Calendar</p>
<h2>Hot Pages</h2>
<ul><li>${row} hot</li></ul>
<img alt="seal" src="${src}">
<p>${license}</p>
<p>page revision: 10, last edited: 2 Jul 2026, 04:58 (1 day ago)</p>
<div id="page-options-bottom"><a href="/edit/main">Edit</a><a href="/rate/main">${rate}</a></div>`;
  const result = compared(
    html({
      row: "SCP-1 by Alice",
      license: "License alpha",
      rate: "Rate (+615)",
      src: "http://scp-wiki.wdfiles.com/local--files/main/seal.png",
    }),
    html({
      row: "SCP-2 by Bob",
      license: "License beta",
      rate: "Rate (+676)",
      src: "",
    }),
  );
  assert.equal(result.checks.structural.verdict, "regression");
  for (const noiseClass of ["csp_nonce", "csrf_session", "sync_lag_rows", "timestamp"]) {
    assert.ok(result.noise_classes.includes(noiseClass), noiseClass);
  }
  const blocking = categories(result);
  assert.ok(blocking.includes("resource_url"));
  assert.ok(blocking.includes("key_text"));
  assert.ok(blocking.includes("chrome_actions"));
  const text = result.checks.structural.findings.find((item) => item.category === "key_text");
  assert.match(text.reference, /License alpha/);
  assert.match(text.subject, /License beta/);
  assert.equal(text.reference.includes("SCP-1"), false);
});

test("an extra wrapper is a DOM structure difference", () => {
  const result = compared('<div id="page-content"><p>Alpha</p></div>', '<div id="page-content"><div><p>Alpha</p></div></div>');
  assert.ok(categories(result).includes("dom_structure"));
});

test("identical urls are rejected as a self comparison", () => {
  const result = compareAssembledPage({
    page: front,
    reference: reference("<p>Alpha</p>"),
    subject: subject("<p>Alpha</p>", { url: "https://scp-wiki.wikidot.com/main" }),
  });
  assert.ok(categories(result).includes("self_comparison"));
});

test("visual hashes and layout traces are separate from structural match", () => {
  const html = "<p>Alpha</p>";
  const withVisual = (hash, width) => ({
    widths: [{ width: 1280, screenshot_sha256: hash, layout_trace: layoutTrace(width) }],
  });
  const matched = compareAssembledPage({
    page: front,
    reference: reference(html, { visual: withVisual("abc", 800) }),
    subject: subject(html, { visual: withVisual("abc", 800) }),
    visualWidths: [1280],
  });
  assert.equal(matched.checks.structural.verdict, "match");
  assert.equal(matched.checks.visual.verdict, "match");

  const screenshot = compareAssembledPage({
    page: front,
    reference: reference(html, { visual: withVisual("abc", 800) }),
    subject: subject(html, { visual: withVisual("def", 800) }),
    visualWidths: [1280],
  });
  assert.equal(screenshot.checks.structural.verdict, "match");
  assert.equal(screenshot.checks.visual.verdict, "regression");
  assert.ok(categories(screenshot, "visual").includes("screenshot_difference"));
  assert.equal(screenshot.verdict, "regression");

  const layout = compareAssembledPage({
    page: front,
    reference: reference(html, { visual: withVisual("abc", 800) }),
    subject: subject(html, { visual: withVisual("abc", 860) }),
    visualWidths: [1280],
  });
  assert.ok(categories(layout, "visual").includes("layout_difference"));

  const partial = compareAssembledPage({
    page: front,
    reference: reference(html, { visual: withVisual("abc", 800) }),
    subject: subject(html, { visual: withVisual("abc", 800) }),
  });
  assert.equal(partial.checks.visual.verdict, "incomplete");
  assert.equal(partial.verdict, "match");
});

test("a batch reports a missing page and rejects an unknown page", () => {
  const pageSet = JSON.parse(fs.readFileSync(pageSetPath, "utf8"));
  const observationFor = (page, html = "<p>Alpha</p>") => ({
    page_id: page.id,
    reference: reference(html, {
      page_id: page.id,
      slug: page.slug,
      url: `https://scp-wiki.wikidot.com/${page.slug}`,
    }),
    subject: subject(html, {
      page_id: page.id,
      slug: page.slug,
      url: `https://scp-wiki.wikijump.localhost/${page.slug}`,
    }),
  });
  const pages = pageSet.pages.map((page) => observationFor(page));
  const match = compareAssembledSet({
    pageSet,
    batch: { schema: ASSEMBLED_PAGE_BATCH_SCHEMA, pages },
    runId: "batch-match",
  });
  assert.equal(match.verdict, "match");
  assert.equal(match.pages.length, 4);
  assert.equal(match.aggregate.visual.not_captured, 4);

  const missing = compareAssembledSet({
    pageSet,
    batch: { schema: ASSEMBLED_PAGE_BATCH_SCHEMA, pages: pages.filter((page) => page.page_id !== "component") },
    runId: "batch-missing",
  });
  assert.equal(missing.verdict, "regression");
  assert.deepEqual(missing.aggregate.regressions, ["component"]);

  const unknown = compareAssembledSet({
    pageSet,
    batch: {
      schema: ASSEMBLED_PAGE_BATCH_SCHEMA,
      pages: [...pages, { page_id: "other", reference: {}, subject: {} }],
    },
    runId: "batch-unknown",
  });
  assert.equal(unknown.verdict, "invalid");
});

test("the comparer and its command read files instead of fetching pages", () => {
  const source = `${fs.readFileSync(sourcePath, "utf8")}\n${fs.readFileSync(cliPath, "utf8")}`;
  assert.doesNotMatch(source, /\bfrom\s+["']node:(?:http|https)["']/u);
  assert.doesNotMatch(source, /\bfetch\s*\(/u);
  assert.doesNotMatch(source, /playwright/u);
});
