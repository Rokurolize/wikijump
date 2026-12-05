#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';

import { runCliIfMain } from '../src/cli-entry.mjs';
import {
  formatCorpusInventory,
  readCorpusInventoryFromPagesDirs,
} from '../src/corpus-inventory.mjs';

function fail(message) {
  throw new Error(message);
}

export function usage() {
  return [
    'Usage: export-corpus-inventory.mjs --pages-dir <dir> [--pages-dir <dir> ...] [--output <file.json>]',
    '',
    'Reads explicit local corpus page directories and emits planner-ready corpus inventory JSON rows (slug, entity_id, status).',
    'Status is derived from documented local corpus file evidence only: current.json status active|deleted, or missing_current when current.json is absent.',
    'This script never mutates the corpus and never fetches live data.',
  ].join('\n');
}

export function parseArgs(argv) {
  const args = {
    pagesDirs: [],
    output: null,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const next = () => {
      index += 1;
      if (index >= argv.length) fail(`${arg} requires a value`);
      return argv[index];
    };
    if (arg === '--pages-dir') args.pagesDirs.push(next());
    else if (arg === '--output') args.output = next();
    else if (arg === '--help' || arg === '-h') return { help: true };
    else fail(`unknown argument: ${arg}`);
  }
  if (args.pagesDirs.length === 0) fail('--pages-dir is required');
  return args;
}

export async function main(argv) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }

  const rows = readCorpusInventoryFromPagesDirs(args.pagesDirs)
    .sort((a, b) => a.slug.localeCompare(b.slug));
  const output = formatCorpusInventory(rows);
  if (args.output) {
    fs.mkdirSync(path.dirname(args.output), { recursive: true });
    fs.writeFileSync(args.output, output);
  }
  process.stdout.write(output);
  return 0;
}

await runCliIfMain(import.meta.url, main);
