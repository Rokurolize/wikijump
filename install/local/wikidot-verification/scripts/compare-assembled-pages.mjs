#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";

import { runCliIfMain } from "../src/cli-entry.mjs";
import { compareAssembledSet } from "../src/assembled-page-compare.mjs";

export function usage() {
  return "Usage: compare-assembled-pages.mjs --page-set <page-set.json> --observations <batch.json> --output-dir <dir> [--run-id id]";
}

export function parseArgs(argv) {
  const args = {
    pageSet: null,
    observations: null,
    outputDir: null,
    runId: `assembled-${new Date().toISOString().replace(/[:.]/gu, "-")}`,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const next = () => argv[++index];
    if (arg === "--page-set") args.pageSet = next();
    else if (arg === "--observations") args.observations = next();
    else if (arg === "--output-dir") args.outputDir = next();
    else if (arg === "--run-id") args.runId = next();
    else if (arg === "--help" || arg === "-h") return { help: true };
    else throw new Error(`Unknown argument: ${arg}`);
  }
  if (!args.pageSet) throw new Error("--page-set is required");
  if (!args.observations) throw new Error("--observations is required");
  if (!args.outputDir) throw new Error("--output-dir is required");
  return args;
}

export function main(argv) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }
  const pageSet = JSON.parse(fs.readFileSync(args.pageSet, "utf8"));
  const batch = JSON.parse(fs.readFileSync(args.observations, "utf8"));
  const result = compareAssembledSet({ pageSet, batch, runId: args.runId });
  fs.mkdirSync(args.outputDir, { recursive: true });
  fs.writeFileSync(path.join(args.outputDir, "verdict.json"), `${JSON.stringify(result, null, 2)}\n`);
  console.log(JSON.stringify({
    run_id: result.run_id,
    verdict: result.verdict,
    page_set_id: result.page_set_id,
    noise_classes: result.noise_classes,
    aggregate: result.aggregate,
  }, null, 2));
  if (result.verdict === "invalid") return 2;
  if (result.verdict === "regression") return 1;
  return 0;
}

await runCliIfMain(import.meta.url, main, {
  onError: (error) => {
    console.error(error?.message ?? error);
    return 2;
  },
});
