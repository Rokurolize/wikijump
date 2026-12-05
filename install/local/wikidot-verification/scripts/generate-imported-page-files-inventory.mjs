#!/usr/bin/env node

import fs from 'node:fs';
import path from 'node:path';

import { runCliIfMain } from '../src/cli-entry.mjs';
import {
  generateImportedPageFilesInventory,
  readJsonFile,
  readManifestRows,
  readPageMap,
} from '../src/corpus-import-page-files-inventory.mjs';

function fail(message) {
  throw new Error(message);
}

function parseInteger(value, name) {
  if (!/^-?\d+$/u.test(value)) fail(`${name} must be an integer`);
  const parsed = Number.parseInt(value, 10);
  if (!Number.isSafeInteger(parsed)) fail(`${name} must be a safe integer`);
  return parsed;
}

export function parseArgs(argv) {
  const args = {
    manifest: null,
    row: null,
    siteId: null,
    pageId: null,
    slug: null,
    pageMap: null,
    output: null,
  };

  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const next = () => {
      index += 1;
      if (index >= argv.length) fail(`${arg} requires a value`);
      return argv[index];
    };
    if (arg === '--manifest') args.manifest = next();
    else if (arg === '--row') args.row = next();
    else if (arg === '--site-id') args.siteId = parseInteger(next(), '--site-id');
    else if (arg === '--page-id') args.pageId = parseInteger(next(), '--page-id');
    else if (arg === '--slug') args.slug = next();
    else if (arg === '--page-map') args.pageMap = next();
    else if (arg === '--output') args.output = next();
    else if (arg === '--help' || arg === '-h') return { help: true };
    else fail(`unknown argument: ${arg}`);
  }

  const sources = [args.manifest, args.row].filter((value) => value !== null);
  if (sources.length !== 1) fail('exactly one of --manifest or --row is required');
  if (args.siteId === null) fail('--site-id is required');

  const hasSingle = args.pageId !== null || args.slug !== null;
  const hasBatch = args.pageMap !== null;
  if (hasSingle && hasBatch) fail('--page-map cannot be combined with --page-id/--slug');
  if (hasBatch) {
    return args;
  }
  if (args.pageId === null) {
    fail('single-page mode requires --page-id (or use --page-map for batch mode)');
  }
  if (args.slug === null && args.row === null) {
    fail('single-page mode requires --slug unless --row is provided');
  }
  return args;
}

export function usage() {
  return [
    'Usage:',
    '  generate-imported-page-files-inventory.mjs --manifest <manifest.jsonl|.json> --site-id <id> --slug <fullname> --page-id <id> [--output <file.json>]',
    '  generate-imported-page-files-inventory.mjs --manifest <manifest.jsonl|.json> --site-id <id> --page-map <page-map.json> [--output <file.json>]',
    '  generate-imported-page-files-inventory.mjs --row <row.json> --site-id <id> --page-id <id> [--slug <fullname>] [--output <file.json>]',
    '',
    'Reads explicit local corpus manifest/page-row metadata and emits deterministic JSON accepted by verify-imported-page-files.mjs.',
    'Single-page mode emits one RPC-shaped object: {site_id,page_id,expected:[{name,size,s3_hash},...]}',
    'Batch mode (--page-map) emits {pages:[...]} with one object per mapped page.',
    'The tool reads attachment bytes from the manifest row file_path values to verify sha256/size and compute the Deepwell s3_hash (sha512).',
    'No network access, no Standing/DB/mirror/corpus mutation. Missing metadata, hash/size mismatch, unknown identity, or ambiguous duplicate filenames fail closed.',
  ].join('\n');
}

export function loadManifestRows(args) {
  if (args.row !== null) {
    const row = readJsonFile(args.row, 'manifest row');
    if (row === null || typeof row !== 'object' || Array.isArray(row)) {
      fail('manifest row must be a JSON object');
    }
    return [row];
  }
  return readManifestRows(args.manifest);
}

export async function main(argv) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(usage());
    return 0;
  }

  const manifestRows = loadManifestRows(args);
  const pageMap = args.pageMap ? readPageMap(args.pageMap) : null;
  const result = generateImportedPageFilesInventory({
    siteId: args.siteId,
    manifestRows,
    pageMap,
    slug: args.slug,
    pageId: args.pageId,
  });

  const text = `${JSON.stringify(result, null, 2)}\n`;
  if (args.output) {
    fs.mkdirSync(path.dirname(args.output), { recursive: true });
    fs.writeFileSync(args.output, text);
  }
  process.stdout.write(text);
  return 0;
}

await runCliIfMain(import.meta.url, main);
