#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { runCliIfMain } from '../src/cli-entry.mjs';
import {
  NO_MUTATION_LABEL,
  buildMirrorReconciliationPlan,
  buildMirrorScopeSetDraft,
  readJsonFile,
} from '../src/mirror-reconciliation-plan.mjs';

function parseInteger(value, name) {
  if (!/^-?\d+$/u.test(value)) throw new Error(`${name} must be an integer`);
  return Number.parseInt(value, 10);
}

export function parseArgs(argv) {
  const args = {
    standing: null,
    corpus: null,
    siteId: null,
    sourceSite: null,
    scope: null,
    sourcePin: null,
    inventoriedSourceCount: null,
    declaredExtras: [],
    declaredExtrasFile: null,
    consumedSlugs: [],
    consumedSlugsFile: null,
    output: null,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const next = () => {
      index += 1;
      if (index >= argv.length) throw new Error(`${arg} requires a value`);
      return argv[index];
    };
    if (arg === '--standing') args.standing = next();
    else if (arg === '--corpus') args.corpus = next();
    else if (arg === '--site-id') args.siteId = parseInteger(next(), '--site-id');
    else if (arg === '--source-site') args.sourceSite = next();
    else if (arg === '--scope') args.scope = next();
    else if (arg === '--source-pin') args.sourcePin = next();
    else if (arg === '--inventoried-source-count') args.inventoriedSourceCount = parseInteger(next(), '--inventoried-source-count');
    else if (arg === '--declared-extra') args.declaredExtras.push(next());
    else if (arg === '--declared-extras-file') args.declaredExtrasFile = next();
    else if (arg === '--consumed-slug') args.consumedSlugs.push(next());
    else if (arg === '--consumed-slugs-file') args.consumedSlugsFile = next();
    else if (arg === '--output') args.output = next();
    else if (arg === '--help' || arg === '-h') return { help: true };
    else throw new Error(`unknown argument: ${arg}`);
  }

  if (!args.standing) throw new Error('--standing is required');
  if (!args.corpus) throw new Error('--corpus is required');
  if (args.siteId === null) throw new Error('--site-id is required');
  if (!args.sourceSite) throw new Error('--source-site is required');
  if (args.scope === null) throw new Error('--scope is required');
  if (args.inventoriedSourceCount === null) throw new Error('--inventoried-source-count is required');
  return args;
}

export function usage() {
  return [
    'Usage: plan-mirror-reconciliation.mjs --standing <standing.json> --corpus <corpus.json> --site-id <id> --source-site <site> --scope <full|partial> --inventoried-source-count <n> [--source-pin <pin>] [--declared-extra <slug> ... | --declared-extras-file <json>] [--consumed-slug <slug> ... | --consumed-slugs-file <json>] [--output <plan.json>]',
    '',
    'Reads explicit local JSON exports and emits a deterministic no-mutation reconciliation plan/report.',
    'It never connects to or mutates Standing, mirrors, corpus, Deepwell, Wikidot, or any external service.',
  ].join('\n');
}

function readSlugListFile(filePath, name) {
  const value = readJsonFile(filePath, name);
  if (!Array.isArray(value)) throw new Error(`${name} must be a JSON array`);
  return value;
}

export async function main(argv) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }

  const standing = readJsonFile(args.standing, 'standing export');
  const corpus = readJsonFile(args.corpus, 'corpus inventory');
  const declaredExtras = [...args.declaredExtras];
  if (args.declaredExtrasFile) declaredExtras.push(...readSlugListFile(args.declaredExtrasFile, 'declared extras file'));
  const consumedSlugs = [...args.consumedSlugs];
  if (args.consumedSlugsFile) consumedSlugs.push(...readSlugListFile(args.consumedSlugsFile, 'consumed slugs file'));

  const plan = buildMirrorReconciliationPlan({
    site_id: args.siteId,
    source_site: args.sourceSite,
    standing_pages: standing,
    corpus_pages: corpus,
    declared_extras: declaredExtras,
    consumed_slugs: consumedSlugs,
  });

  const draft = buildMirrorScopeSetDraft(plan, {
    scope: args.scope,
    source_pin: args.sourcePin,
    inventoried_source_count: args.inventoriedSourceCount,
    declared_extras: declaredExtras.length > 0 || args.declaredExtrasFile ? declaredExtras : undefined,
    consumed_slugs: consumedSlugs.length > 0 || args.consumedSlugsFile ? consumedSlugs : undefined,
  });

  const output = {
    ...plan,
    proposed_mirror_scope_set: draft,
  };

  const text = `${JSON.stringify(output, null, 2)}\n`;
  if (args.output) {
    fs.mkdirSync(path.dirname(args.output), { recursive: true });
    fs.writeFileSync(args.output, text);
  }
  process.stdout.write(text);
  return 0;
}

await runCliIfMain(import.meta.url, main);
