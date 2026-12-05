#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';

import { runCliIfMain } from '../src/cli-entry.mjs';
import {
  buildStandingInventoryQuery,
  formatStandingInventory,
  normalizeStandingInventoryRows,
  parseStandingInventoryTsv,
  parseSiteId,
} from '../src/standing-inventory.mjs';

function fail(message) {
  throw new Error(message);
}

export function usage() {
  return [
    'Usage:',
    '  export-standing-inventory.mjs --print-query --site-id <id>',
    '  export-standing-inventory.mjs --rows <dump.tsv> [--output <file.json>]',
    '  export-standing-inventory.mjs --rows-json <rows.json> [--output <file.json>]',
    '',
    'Emits planner-ready Standing inventory JSON (slug, from_wikidot, source_site, source_entity_id, source_fullname) for live non-deleted pages.',
    'The printed query is SELECT-only. This script never connects to or mutates Standing, mirrors, corpus, Deepwell, Wikidot, or any external service.',
    '',
    'Operator path (SELECT-only, no mutation):',
    '  node .../export-standing-inventory.mjs --print-query --site-id <id>  # emits SELECT-only SQL',
    '  psql -At -F $\'\\t\' -c "<query>" > /tmp/standing.tsv                # operator runs SELECT only',
    '  node .../export-standing-inventory.mjs --rows /tmp/standing.tsv --output standing.json',
  ].join('\n');
}

export function parseArgs(argv) {
  const args = {
    printQuery: false,
    siteId: null,
    rows: null,
    rowsJson: null,
    output: null,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const next = () => {
      index += 1;
      if (index >= argv.length) fail(`${arg} requires a value`);
      return argv[index];
    };
    if (arg === '--print-query') args.printQuery = true;
    else if (arg === '--site-id') args.siteId = parseSiteId(next(), '--site-id');
    else if (arg === '--rows') args.rows = next();
    else if (arg === '--rows-json') args.rowsJson = next();
    else if (arg === '--output') args.output = next();
    else if (arg === '--help' || arg === '-h') return { help: true };
    else fail(`unknown argument: ${arg}`);
  }

  const inputCount = [args.rows, args.rowsJson].filter((value) => value !== null).length;
  if (args.printQuery) {
    if (args.siteId === null) fail('--site-id is required with --print-query');
    if (inputCount > 0) fail('--print-query cannot be combined with --rows or --rows-json');
    if (args.output !== null) fail('--print-query cannot be combined with --output');
    return args;
  }

  if (inputCount !== 1) {
    fail('provide exactly one of --rows or --rows-json (or use --print-query --site-id <id>)');
  }
  if (args.siteId !== null && !Number.isSafeInteger(args.siteId)) {
    fail('--site-id must be a safe integer');
  }
  return args;
}

function readJsonFile(filePath, name) {
  let text;
  try {
    text = fs.readFileSync(filePath, 'utf8');
  } catch (error) {
    fail(`cannot read ${name} ${filePath}: ${error.message}`);
  }
  try {
    return JSON.parse(text);
  } catch (error) {
    fail(`${name} ${filePath} is not valid JSON: ${error.message}`);
  }
}

export async function main(argv) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }

  if (args.printQuery) {
    process.stdout.write(`${buildStandingInventoryQuery(args.siteId)}\n`);
    return 0;
  }

  let rows;
  if (args.rowsJson !== null) {
    rows = normalizeStandingInventoryRows(readJsonFile(args.rowsJson, 'standing rows JSON'));
  } else {
    let text;
    try {
      text = fs.readFileSync(args.rows, 'utf8');
    } catch (error) {
      fail(`cannot read rows ${args.rows}: ${error.message}`);
    }
    rows = parseStandingInventoryTsv(text);
  }

  const output = formatStandingInventory(rows);
  if (args.output) {
    fs.mkdirSync(path.dirname(args.output), { recursive: true });
    fs.writeFileSync(args.output, output);
  }
  process.stdout.write(output);
  return 0;
}

await runCliIfMain(import.meta.url, main);
