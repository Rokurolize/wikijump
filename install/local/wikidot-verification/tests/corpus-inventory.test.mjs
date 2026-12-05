import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  readCorpusInventoryFromPagesDir,
  readCorpusInventoryFromPagesDirs,
} from '../src/corpus-inventory.mjs';
import { main, parseArgs } from '../scripts/export-corpus-inventory.mjs';

function writeJson(filePath, value) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, `${JSON.stringify(value, null, 2)}\n`);
}

function writeText(filePath, value) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, value);
}

function makePagesDir(root) {
  const pagesDir = path.join(root, 'en', 'pages');
  fs.mkdirSync(pagesDir, { recursive: true });
  return pagesDir;
}

test('classifies active, deleted, and missing_current from documented corpus file evidence', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir);
    writeJson(path.join(pagesDir, 'scp-173', 'current.json'), {
      capture_id: 'cap1',
      entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
      fullname: 'scp-173',
      schema_version: 1,
      status: 'active',
    });
    writeJson(path.join(pagesDir, 'deleted-page', 'current.json'), {
      capture_id: 'cap2',
      entity_id: '11111111-1111-4111-8111-111111111111',
      fullname: 'deleted-page',
      schema_version: 1,
      status: 'deleted',
    });
    // missing_current: no current.json, but entity_id.txt exists (documented corpus evidence)
    writeText(path.join(pagesDir, 'anddays', 'entity_id.txt'), 'afb82ffe-c602-45f7-9256-1cb3f7e297de\n');
    writeText(path.join(pagesDir, 'anddays', 'source.wikidot.txt'), 'placeholder\n');

    const rows = readCorpusInventoryFromPagesDir(pagesDir);
    assert.deepEqual(rows, [
      { slug: 'anddays', entity_id: 'afb82ffe-c602-45f7-9256-1cb3f7e297de', status: 'missing_current' },
      { slug: 'deleted-page', entity_id: '11111111-1111-4111-8111-111111111111', status: 'deleted' },
      { slug: 'scp-173', entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286', status: 'active' },
    ]);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('missing_current without entity_id.txt emits null entity_id', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir);
    fs.mkdirSync(path.join(pagesDir, 'orphan-dir'), { recursive: true });
    writeText(path.join(pagesDir, 'orphan-dir', 'source.wikidot.txt'), 'placeholder\n');

    const rows = readCorpusInventoryFromPagesDir(pagesDir);
    assert.deepEqual(rows, [
      { slug: 'orphan-dir', entity_id: null, status: 'missing_current' },
    ]);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('corpus inventory output is deterministic and does not mutate input fixtures', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir);
    const active = {
      capture_id: 'cap1',
      entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
      fullname: 'scp-173',
      schema_version: 1,
      status: 'active',
    };
    writeJson(path.join(pagesDir, 'scp-173', 'current.json'), active);
    writeText(path.join(pagesDir, 'missing-one', 'entity_id.txt'), 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa\n');
    const beforeActive = fs.readFileSync(path.join(pagesDir, 'scp-173', 'current.json'), 'utf8');
    const beforeMissing = fs.readFileSync(path.join(pagesDir, 'missing-one', 'entity_id.txt'), 'utf8');

    const a = readCorpusInventoryFromPagesDir(pagesDir);
    const b = readCorpusInventoryFromPagesDir(pagesDir);
    assert.deepEqual(a, b);
    assert.equal(fs.readFileSync(path.join(pagesDir, 'scp-173', 'current.json'), 'utf8'), beforeActive);
    assert.equal(fs.readFileSync(path.join(pagesDir, 'missing-one', 'entity_id.txt'), 'utf8'), beforeMissing);
    const names = fs.readdirSync(path.join(pagesDir, 'missing-one')).sort();
    assert.deepEqual(names, ['entity_id.txt']);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('fails closed on malformed or unsupported corpus evidence', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir);
    writeText(path.join(pagesDir, 'bad-json', 'current.json'), '{not json\n');
    assert.throws(() => readCorpusInventoryFromPagesDir(pagesDir), /not valid JSON/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  const dir2 = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir2);
    writeJson(path.join(pagesDir, 'forbidden-page', 'current.json'), {
      entity_id: '11111111-1111-4111-8111-111111111111',
      status: 'forbidden',
    });
    assert.throws(() => readCorpusInventoryFromPagesDir(pagesDir), /unsupported status/);
  } finally {
    fs.rmSync(dir2, { recursive: true, force: true });
  }

  const dir3 = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir3);
    writeJson(path.join(pagesDir, 'missing-entity', 'current.json'), {
      status: 'active',
    });
    assert.throws(() => readCorpusInventoryFromPagesDir(pagesDir), /missing entity_id/);
  } finally {
    fs.rmSync(dir3, { recursive: true, force: true });
  }

  const dir4 = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir4);
    writeJson(path.join(pagesDir, 'not-object', 'current.json'), ['nope']);
    assert.throws(() => readCorpusInventoryFromPagesDir(pagesDir), /must be an object/);
  } finally {
    fs.rmSync(dir4, { recursive: true, force: true });
  }
});

test('multiple pages dirs are supported but duplicate slugs fail closed', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const a = path.join(dir, 'a', 'pages');
    const b = path.join(dir, 'b', 'pages');
    fs.mkdirSync(a, { recursive: true });
    fs.mkdirSync(b, { recursive: true });
    writeJson(path.join(a, 'page-a', 'current.json'), { entity_id: '11111111-1111-4111-8111-111111111111', status: 'active' });
    writeJson(path.join(b, 'page-b', 'current.json'), { entity_id: '22222222-2222-4222-8222-222222222222', status: 'deleted' });

    const rows = readCorpusInventoryFromPagesDirs([a, b]);
    assert.deepEqual(rows.map((row) => row.slug), ['page-a', 'page-b']);

    writeJson(path.join(b, 'page-a', 'current.json'), { entity_id: '33333333-3333-4333-8333-333333333333', status: 'active' });
    assert.throws(() => readCorpusInventoryFromPagesDirs([a, b]), /duplicate slug page-a/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('export-corpus-inventory CLI writes deterministic JSON and does not mutate fixtures', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir);
    writeJson(path.join(pagesDir, 'scp-173', 'current.json'), {
      entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286',
      status: 'active',
    });
    writeText(path.join(pagesDir, 'anddays', 'entity_id.txt'), 'afb82ffe-c602-45f7-9256-1cb3f7e297de\n');
    const outputPath = path.join(dir, 'corpus.json');
    const before = fs.readFileSync(path.join(pagesDir, 'scp-173', 'current.json'), 'utf8');

    const chunks = [];
    const originalWrite = process.stdout.write.bind(process.stdout);
    process.stdout.write = (chunk) => {
      chunks.push(String(chunk));
      return true;
    };
    try {
      const code = await main(['--pages-dir', pagesDir, '--output', outputPath]);
      assert.equal(code, 0);
    } finally {
      process.stdout.write = originalWrite;
    }

    const expected = [
      { slug: 'anddays', entity_id: 'afb82ffe-c602-45f7-9256-1cb3f7e297de', status: 'missing_current' },
      { slug: 'scp-173', entity_id: '5f8925ae-0458-4d8e-a03f-6568e69e5286', status: 'active' },
    ];
    assert.deepEqual(JSON.parse(chunks.join('')), expected);
    assert.deepEqual(JSON.parse(fs.readFileSync(outputPath, 'utf8')), expected);
    assert.equal(fs.readFileSync(path.join(pagesDir, 'scp-173', 'current.json'), 'utf8'), before);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('export-corpus-inventory CLI argument validation fails closed', () => {
  assert.throws(() => parseArgs([]), /--pages-dir is required/);
  assert.throws(() => parseArgs(['--pages-dir']), /--pages-dir requires a value/);
  assert.throws(() => parseArgs(['--pages-dir', 'a', '--unknown']), /unknown argument/);
  assert.deepEqual(parseArgs(['--pages-dir', 'a', '--pages-dir', 'b', '--output', 'o.json']), {
    pagesDirs: ['a', 'b'],
    output: 'o.json',
  });
});

test('generated corpus and standing inventories feed the no-mutation planner', async () => {
  const { normalizeStandingInventoryRows } = await import('../src/standing-inventory.mjs');
  const { buildMirrorReconciliationPlan } = await import('../src/mirror-reconciliation-plan.mjs');

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'corpus-inventory-'));
  try {
    const pagesDir = makePagesDir(dir);
    writeJson(path.join(pagesDir, 'kept-live', 'current.json'), {
      entity_id: '11111111-1111-4111-8111-111111111111',
      status: 'active',
    });
    writeJson(path.join(pagesDir, 'deleted-on-corpus', 'current.json'), {
      entity_id: '66666666-6666-4666-8666-666666666666',
      status: 'deleted',
    });
    writeText(path.join(pagesDir, 'missing-current-page', 'entity_id.txt'), '77777777-7777-4777-8777-777777777777\n');

    const corpus = readCorpusInventoryFromPagesDir(pagesDir);
    const standing = normalizeStandingInventoryRows([
      { slug: 'kept-live', from_wikidot: true, source_site: 'scp-wiki', source_entity_id: '11111111-1111-4111-8111-111111111111', source_fullname: 'kept-live' },
      { slug: 'deleted-on-corpus', from_wikidot: true, source_site: 'scp-wiki', source_entity_id: '66666666-6666-4666-8666-666666666666', source_fullname: 'deleted-on-corpus' },
      { slug: 'native-extra', from_wikidot: false, source_site: null, source_entity_id: null, source_fullname: null },
    ]);

    const plan = buildMirrorReconciliationPlan({
      site_id: 99,
      source_site: 'scp-wiki',
      standing_pages: standing,
      corpus_pages: corpus,
      declared_extras: [],
      consumed_slugs: [],
    });

    assert.equal(plan.mutation_performed, false);
    assert.deepEqual(plan.corpus_deleted_rows_still_live_on_standing.map((row) => row.slug), ['deleted-on-corpus']);
    assert.deepEqual(plan.buckets.declared_extra_candidates.map((row) => row.slug), ['native-extra']);
    assert.equal(plan.summary.corpus_missing_current_missing_from_standing_count, 1);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
