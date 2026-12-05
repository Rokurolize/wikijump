import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { ASSEMBLED_PAGE_BATCH_SCHEMA, ASSEMBLED_PAGE_OBSERVATION_SCHEMA } from "../src/assembled-page-compare.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const cli = path.join(here, "..", "scripts", "compare-assembled-pages.mjs");
const pageSetPath = path.join(here, "..", "fixtures", "assembled-pages", "scp-wiki-representative.json");

function batch(htmlFor) {
  const pageSet = JSON.parse(fs.readFileSync(pageSetPath, "utf8"));
  return {
    schema: ASSEMBLED_PAGE_BATCH_SCHEMA,
    pages: pageSet.pages.map((page) => ({
      page_id: page.id,
      reference: {
        schema: ASSEMBLED_PAGE_OBSERVATION_SCHEMA,
        provenance: "frozen_capture",
        evidence_id: `frozen-${page.id}`,
        page_id: page.id,
        slug: page.slug,
        url: `https://scp-wiki.wikidot.com/${page.slug}`,
        html: htmlFor(page, "reference"),
      },
      subject: {
        schema: ASSEMBLED_PAGE_OBSERVATION_SCHEMA,
        provenance: "local",
        origin: "https://scp-wiki.wikijump.localhost",
        page_id: page.id,
        slug: page.slug,
        url: `https://scp-wiki.wikijump.localhost/${page.slug}`,
        html: htmlFor(page, "subject"),
      },
    })),
  };
}

function run(args) {
  return spawnSync(process.execPath, [cli, ...args], { encoding: "utf8" });
}

test("the assembled-page command writes a matching verdict", () => {
  const outputDir = fs.mkdtempSync(path.join(os.tmpdir(), "assembled-pages-"));
  const observations = path.join(outputDir, "observations.json");
  fs.writeFileSync(observations, JSON.stringify(batch(() => "<p>Alpha</p>")));
  const result = run(["--page-set", pageSetPath, "--observations", observations, "--output-dir", outputDir, "--run-id", "cli-match"]);
  assert.equal(result.status, 0, result.stderr);
  const verdict = JSON.parse(fs.readFileSync(path.join(outputDir, "verdict.json"), "utf8"));
  assert.equal(verdict.verdict, "match");
  assert.equal(verdict.run_id, "cli-match");
  assert.equal(verdict.pages.length, 4);
  assert.equal(verdict.pages.every((page) => page.checks.structural.kind === "structural"), true);
  assert.equal(verdict.pages.every((page) => page.checks.visual.kind === "visual"), true);
  fs.rmSync(outputDir, { recursive: true, force: true });
});

test("the assembled-page command fails a structural regression", () => {
  const outputDir = fs.mkdtempSync(path.join(os.tmpdir(), "assembled-pages-"));
  const observations = path.join(outputDir, "observations.json");
  fs.writeFileSync(observations, JSON.stringify(batch((page, side) => (
    page.id === "article" && side === "subject" ? "<p>Changed</p>" : "<p>Alpha</p>"
  ))));
  const result = run(["--page-set", pageSetPath, "--observations", observations, "--output-dir", outputDir, "--run-id", "cli-regression"]);
  assert.equal(result.status, 1, result.stderr);
  const verdict = JSON.parse(fs.readFileSync(path.join(outputDir, "verdict.json"), "utf8"));
  assert.deepEqual(verdict.aggregate.regressions, ["article"]);
  fs.rmSync(outputDir, { recursive: true, force: true });
});

test("the assembled-page command rejects a missing batch", () => {
  const result = run(["--page-set", pageSetPath]);
  assert.equal(result.status, 2);
  assert.match(result.stderr, /--observations is required/);
});
