#!/usr/bin/env node

import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

import {runCliIfMain} from "../src/cli-entry.mjs";
import {
  captureRecordProblem,
  collectLifecycleEvents,
  exportCorpusCaptures,
  listStoredCorpusPages,
  rawCapturePayloadProblem,
  readLifecycleEnvelope,
  readProjectionRetirements,
  readStoredCorpusCapture,
  validateBranchSite,
  validateCaptureScope,
} from "../src/corpus-capture-export.mjs";

export function usage() {
  return "Usage: export-corpus-captures.mjs --export-root <dir> --site <site> [--branch en] [--run-id <id>] " +
    "[--identity-corpus-root <dir>] (--captures <file> | --from-corpus <root> | --raw-dir <dir>) " +
    "[--fullname <page>...] [--slug-file <file>] [--all-pages] [--dry-run] [--allow-empty-html] " +
    "[--allow-verified-empty-html] " +
    "[--lifecycle-events <file>] [--transport <value>]";
}

export function parseArgs(argv) {
  const args = {
    exportRoot: null,
    branch: "en",
    site: null,
    runId: null,
    identityCorpusRoot: null,
    lifecycleEventsPath: null,
    transport: null,
    capturesPath: null,
    fromCorpus: null,
    rawDir: null,
    fullnames: [],
    slugFile: null,
    allPages: false,
    dryRun: false,
    allowEmptyHtml: false,
    allowVerifiedEmptyHtml: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const next = () => {
      i += 1;
      if (i >= argv.length) throw new Error(`${arg} requires a value`);
      return argv[i];
    };
    if (arg === "--export-root") args.exportRoot = next();
    else if (arg === "--branch") args.branch = next();
    else if (arg === "--site") args.site = next();
    else if (arg === "--run-id") args.runId = next();
    else if (arg === "--identity-corpus-root") args.identityCorpusRoot = next();
    else if (arg === "--lifecycle-events") args.lifecycleEventsPath = next();
    else if (arg === "--transport") args.transport = next();
    else if (arg === "--captures") args.capturesPath = next();
    else if (arg === "--from-corpus") args.fromCorpus = next();
    else if (arg === "--raw-dir") args.rawDir = next();
    else if (arg === "--fullname") args.fullnames.push(next());
    else if (arg === "--slug-file") args.slugFile = next();
    else if (arg === "--all-pages") args.allPages = true;
    else if (arg === "--dry-run") args.dryRun = true;
    else if (arg === "--allow-empty-html") args.allowEmptyHtml = true;
    else if (arg === "--allow-verified-empty-html") args.allowVerifiedEmptyHtml = true;
    else if (arg === "--help" || arg === "-h") return {help: true};
    else throw new Error(`Unknown argument: ${arg}`);
  }
  if (!args.exportRoot) throw new Error("--export-root is required");
  if (!args.site) throw new Error("--site is required");
  const modes = [args.capturesPath, args.fromCorpus, args.rawDir].filter((v) => v !== null);
  if (modes.length !== 1) {
    throw new Error("exactly one of --captures, --from-corpus, --raw-dir is required");
  }
  validateBranchSite(args.branch, args.site);
  if (args.slugFile !== null) {
    const listed = fs.readFileSync(args.slugFile, "utf8").split("\n").map((line) => line.trim()).filter(Boolean);
    args.fullnames.push(...listed);
  }
  if (args.fromCorpus !== null && !args.allPages && args.fullnames.length === 0) {
    throw new Error("--from-corpus requires --fullname, --slug-file, or --all-pages");
  }
  const generatedAt = new Date().toISOString().replace(/[^0-9]/g, "").slice(0, 14);
  args.runId ??= `wikijump-export-${generatedAt}-${crypto.randomUUID()}`;
  return args;
}

function readCapturesFile(filePath) {
  const text = fs.readFileSync(filePath, "utf8").trim();
  if (text.startsWith("[")) {
    const parsed = JSON.parse(text);
    if (!Array.isArray(parsed)) throw new Error(`${filePath}: captures JSON is not an array`);
    return parsed;
  }
  return text
    .split("\n")
    .filter((line) => line.trim().length > 0)
    .map((line, index) => {
      try {
        return JSON.parse(line);
      } catch (error) {
        throw new Error(`${filePath}: capture line ${index + 1} is invalid JSON: ${error.message}`);
      }
    });
}

function readRawDirectory(rawDir, {allowEmptyHtml = false, allowVerifiedEmptyHtml = false} = {}) {
  const captures = [];
  const problems = [];
  const visit = (dir) => {
    for (const entry of fs.readdirSync(dir, {withFileTypes: true})) {
      const entryPath = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        visit(entryPath);
      } else if (entry.isFile() && entry.name.endsWith(".json")) {
        let payload;
        try {
          payload = JSON.parse(fs.readFileSync(entryPath, "utf8"));
        } catch (error) {
          problems.push({fullname: null, reason: `${entryPath}: invalid JSON: ${error.message}`});
          continue;
        }
        const problem = rawCapturePayloadProblem(payload, {allowEmptyHtml, allowVerifiedEmptyHtml});
        if (problem !== null) {
          problems.push({
            fullname: typeof payload?.fullname === "string" ? payload.fullname : null,
            reason: `${entryPath}: ${problem}`,
          });
          continue;
        }
        captures.push({
          fullname: payload.fullname,
          transport: "wikidot.py-fallback",
          received_at: fs.statSync(entryPath).mtime.toISOString(),
          payload,
          meta_payload: null,
          source_file: entryPath,
        });
      }
    }
  };
  visit(rawDir);
  return {captures, problems};
}

export async function main(argv = process.argv.slice(2)) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }
  validateBranchSite(args.branch, args.site);

  let captures = [];
  const preProblems = [];
  const lifecycleEvents = args.lifecycleEventsPath === null
    ? null
    : readLifecycleEnvelope(args.lifecycleEventsPath, args.branch, args.site).events;
  if (args.capturesPath !== null) {
    captures = readCapturesFile(args.capturesPath);
  } else if (args.rawDir !== null) {
    const raw = readRawDirectory(args.rawDir, {
      allowEmptyHtml: args.allowEmptyHtml,
      allowVerifiedEmptyHtml: args.allowVerifiedEmptyHtml,
    });
    captures = raw.captures;
    preProblems.push(...raw.problems);
  } else {
    const fullnames = args.allPages
      ? listStoredCorpusPages(args.fromCorpus, args.branch)
      : [...new Set(args.fullnames)];
    const pendingEvents = collectLifecycleEvents(captures, lifecycleEvents);
    const retirements = readProjectionRetirements(
      path.join(args.fromCorpus, args.branch), args.branch, pendingEvents, args.site,
    );
    for (const fullname of fullnames) {
      const stored = readStoredCorpusCapture(
        args.fromCorpus,
        args.branch,
        fullname,
        {
          allowEmptyHtml: args.allowEmptyHtml,
          allowVerifiedEmptyHtml: args.allowVerifiedEmptyHtml,
        },
      );
      if (stored.ok) {
        const owner = stored.capture.owner_entity_id;
        if (owner !== null && retirements.has(`${owner}\0${fullname}`)) continue;
        captures.push(stored.capture);
      } else preProblems.push({fullname: stored.fullname, reason: stored.reason});
    }
  }

  const validatedEvents = collectLifecycleEvents(captures, lifecycleEvents);
  for (const event of validatedEvents) {
    if (event.branch !== args.branch) {
      throw new Error(`lifecycle event branch mismatch: ${event.branch} != ${args.branch}`);
    }
  }
  const hasLifecycleEvents = validatedEvents.length > 0;
  if (args.dryRun) {
    const exportable = [];
    for (const capture of captures) {
      validateCaptureScope(capture, args.branch, args.site);
      const problem = captureRecordProblem(capture, {
        allowEmptyHtml: args.allowEmptyHtml,
        allowVerifiedEmptyHtml: args.allowVerifiedEmptyHtml,
      });
      if (problem === null) exportable.push(capture.payload.fullname);
      else preProblems.push({fullname: capture?.payload?.fullname ?? null, reason: problem});
    }
    console.log(JSON.stringify({
      dry_run: true,
      run_id: args.runId,
      branch_root: path.join(args.exportRoot, args.branch),
      exportable,
      not_exportable: preProblems,
      lifecycle_event_count: validatedEvents.length,
    }, null, 2));
    return exportable.length > 0 || hasLifecycleEvents ? 0 : 3;
  }

  if (captures.length === 0 && !hasLifecycleEvents) {
    console.log(JSON.stringify({
      run_id: args.runId,
      branch_root: path.join(args.exportRoot, args.branch),
      exported: [],
      not_exportable: preProblems,
      response_count: 0,
      lifecycle_event_count: 0,
    }, null, 2));
    return preProblems.length > 0 ? 3 : 2;
  }

  const summary = exportCorpusCaptures({
    exportRoot: args.exportRoot,
    branch: args.branch,
    site: args.site,
    runId: args.runId,
    captures,
    identityCorpusRoot: args.identityCorpusRoot,
    allowEmptyHtml: args.allowEmptyHtml,
    allowVerifiedEmptyHtml: args.allowVerifiedEmptyHtml,
    transport: args.transport,
    lifecycleEvents,
  });
  summary.not_exportable = [...preProblems, ...summary.not_exportable];
  console.log(JSON.stringify(summary, null, 2));
  return summary.exported.length > 0 || summary.lifecycle_event_count > 0 ? 0 : 3;
}

await runCliIfMain(import.meta.url, main, {
  onError: (error) => {
    console.error(error?.stack ?? error?.message ?? String(error));
    return 2;
  },
});
