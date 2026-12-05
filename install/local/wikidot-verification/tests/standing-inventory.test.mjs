import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  STANDING_INVENTORY_COLUMNS,
  buildStandingInventoryQuery,
  normalizeStandingInventoryRow,
  normalizeStandingInventoryRows,
  parseStandingInventoryTsv,
} from '../src/standing-inventory.mjs';
import { main, parseArgs } from '../scripts/export-standing-inventory.mjs';

test('buildStandingInventoryQuery is SELECT-only and scoped to the requested site', () => {
  const query = buildStandingInventoryQuery(6000006);
  assert.match(query, /^\s*SELECT\b/u);
  assert.doesNotMatch(query, /\b(INSERT|UPDATE|DELETE|DROP|ALTER|CREATE|TRUNCATE|GRANT|REVOKE)\b/u);
  assert.match(query, /WHERE p\.site_id = 6000006/u);
  assert.match(query, /AND p\.deleted_at IS NULL/u);
  assert.match(query, /LEFT JOIN wikidot_page_snapshot/u);
  assert.match(query, /ORDER BY p\.slug/u);
});

test('buildStandingInventoryQuery rejects non-integer site ids', () => {
  assert.throws(() => buildStandingInventoryQuery('6000006; DROP TABLE page'), /site_id must be an integer/);
  assert.throws(() => buildStandingInventoryQuery('1.2'), /site_id must be an integer/);
  assert.throws(() => buildStandingInventoryQuery(''), /site_id must be an integer/);
});

test('normalizeStandingInventoryRow emits exactly the planner-required fields', () => {
  const row = normalizeStandingInventoryRow({
    slug: 'scp-173',
    from_wikidot: true,
    source_site: 'scp-wiki',
    source_entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
    source_fullname: 'scp-173',
  }, 0);
  assert.deepEqual(Object.keys(row), [...STANDING_INVENTORY_COLUMNS]);
  assert.deepEqual(row, {
    slug: 'scp-173',
    from_wikidot: true,
    source_site: 'scp-wiki',
    source_entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
    source_fullname: 'scp-173',
  });
  assert.equal('deleted' in row, false);
});

test('normalizeStandingInventoryRow normalizes nulls and psql booleans without mutating input', () => {
  const input = {
    slug: 'native-page',
    from_wikidot: 'f',
    source_site: '',
    source_entity_id: null,
    source_fullname: '',
  };
  const before = structuredClone(input);
  const row = normalizeStandingInventoryRow(input, 0);
  assert.deepEqual(row, {
    slug: 'native-page',
    from_wikidot: false,
    source_site: null,
    source_entity_id: null,
    source_fullname: null,
  });
  assert.deepEqual(input, before);
});

test('parseStandingInventoryTsv parses psql -At -F tab dumps', () => {
  const tsv = [
    'scp-173\tt\tscp-wiki\t5f8925ae-0458-4d8e-a03f-6568e69e5286\tscp-173',
    'native-page\tf\t\t\t',
  ].join('\n');
  assert.deepEqual(parseStandingInventoryTsv(tsv), [
    {
      slug: 'scp-173',
      from_wikidot: true,
      source_site: 'scp-wiki',
      source_entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
      source_fullname: 'scp-173',
    },
    {
      slug: 'native-page',
      from_wikidot: false,
      source_site: null,
      source_entity_id: null,
      source_fullname: null,
    },
  ]);
});

test('normalizeStandingInventoryRows fails closed on malformed rows', () => {
  assert.throws(() => normalizeStandingInventoryRows({}), /standing inventory rows must be an array/);
  assert.throws(() => normalizeStandingInventoryRows([null]), /standing inventory row 0 must be an object/);
  assert.throws(() => normalizeStandingInventoryRows([{ slug: 'x' }]), /missing 'from_wikidot'/);
  assert.throws(() => normalizeStandingInventoryRows([{
    slug: 'x',
    from_wikidot: true,
    source_site: null,
    source_entity_id: null,
    source_fullname: null,
    extra: 'nope',
  }]), /unknown field 'extra'/);
  assert.throws(() => normalizeStandingInventoryRows([{
    slug: '',
    from_wikidot: true,
    source_site: null,
    source_entity_id: null,
    source_fullname: null,
  }]), /slug must be a non-empty string/);
  assert.throws(() => normalizeStandingInventoryRows([{
    slug: 'x',
    from_wikidot: 'maybe',
    source_site: null,
    source_entity_id: null,
    source_fullname: null,
  }]), /from_wikidot must be a boolean/);
  assert.throws(() => parseStandingInventoryTsv('too\tfew\n'), /expected 5 tab columns/);
});

test('export-standing-inventory CLI prints query and normalizes rows without mutation', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'standing-inventory-'));
  try {
    const rowsPath = path.join(dir, 'rows.json');
    const outputPath = path.join(dir, 'standing.json');
    const originalRows = [
      {
        slug: 'scp-173',
        from_wikidot: true,
        source_site: 'scp-wiki',
        source_entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
        source_fullname: 'scp-173',
      },
      {
        slug: 'native-page',
        from_wikidot: false,
        source_site: null,
        source_entity_id: null,
        source_fullname: null,
      },
    ];
    fs.writeFileSync(rowsPath, `${JSON.stringify(originalRows, null, 2)}\n`);

    const chunks = [];
    const originalWrite = process.stdout.write.bind(process.stdout);
    process.stdout.write = (chunk) => {
      chunks.push(String(chunk));
      return true;
    };
    try {
      const code = await main(['--rows-json', rowsPath, '--output', outputPath]);
      assert.equal(code, 0);
    } finally {
      process.stdout.write = originalWrite;
    }

    const emitted = JSON.parse(chunks.join(''));
    const written = JSON.parse(fs.readFileSync(outputPath, 'utf8'));
    assert.deepEqual(emitted, originalRows);
    assert.deepEqual(written, originalRows);
    assert.deepEqual(JSON.parse(fs.readFileSync(rowsPath, 'utf8')), originalRows);

    const queryChunks = [];
    process.stdout.write = (chunk) => {
      queryChunks.push(String(chunk));
      return true;
    };
    try {
      const code = await main(['--print-query', '--site-id', '6000006']);
      assert.equal(code, 0);
    } finally {
      process.stdout.write = originalWrite;
    }
    const query = queryChunks.join('');
    assert.match(query, /SELECT/);
    assert.match(query, /site_id = 6000006/);
    assert.doesNotMatch(query, /\bINSERT\b/u);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('export-standing-inventory CLI argument validation fails closed', () => {
  assert.throws(() => parseArgs([]), /provide exactly one of --rows or --rows-json/);
  assert.throws(() => parseArgs(['--print-query']), /--site-id is required/);
  assert.throws(() => parseArgs(['--print-query', '--site-id', '1', '--rows', 'x.tsv']), /cannot be combined/);
  assert.throws(() => parseArgs(['--rows', 'a.tsv', '--rows-json', 'b.json']), /provide exactly one/);
  assert.throws(() => parseArgs(['--rows', 'a.tsv', '--site-id', 'nope']), /--site-id must be an integer/);
});

test('normalizeStandingInventoryRow accepts deleted:false input but strips it from output', () => {
  const row = normalizeStandingInventoryRow({
    slug: 'scp-173',
    from_wikidot: true,
    source_site: 'scp-wiki',
    source_entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
    source_fullname: 'scp-173',
    deleted: false,
  }, 0);
  assert.deepEqual(Object.keys(row), [...STANDING_INVENTORY_COLUMNS]);
  assert.equal('deleted' in row, false);
  assert.throws(() => normalizeStandingInventoryRow({
    slug: 'gone',
    from_wikidot: true,
    source_site: 'scp-wiki',
    source_entity_id: null,
    source_fullname: 'gone',
    deleted: true,
  }, 0), /deleted; provide only live standing rows/);
});
