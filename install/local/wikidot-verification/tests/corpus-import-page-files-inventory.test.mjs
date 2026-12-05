import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  buildExpectedFilesForRow,
  buildPageInventory,
  generateImportedPageFilesInventory,
  indexManifestRows,
  readManifestRows,
  readPageMap,
} from '../src/corpus-import-page-files-inventory.mjs';
import {
  loadManifestRows,
  main,
  parseArgs,
} from '../scripts/generate-imported-page-files-inventory.mjs';
import { normalizeInventory } from '../scripts/verify-imported-page-files.mjs';

function sha256(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

function sha512(bytes) {
  return crypto.createHash('sha512').update(bytes).digest('hex');
}

function makeTempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'wj2095-inventory-'));
}

function writeAttachment(dir, filename, bytes) {
  const filePath = path.join(dir, filename);
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, bytes);
  return {
    filename,
    file_path: filePath,
    sha256: sha256(bytes),
    size: bytes.length,
    mime: 'application/octet-stream',
    content_type_description: 'data',
    original_url: `https://example.test/local--files/page/${filename}`,
    wikidot_path: `/local--files/page/${filename}`,
    corpus_path: `en/pages/page/files/${filename}`,
    metadata_path: path.join(dir, 'files.json'),
  };
}

function makeRow(dir, fullname, attachments) {
  return {
    fullname,
    source_site: 'scp-wiki',
    source_branch: 'en',
    source_entity_id: '11111111-1111-4111-8111-111111111111',
    attachments,
  };
}

function captureStdout() {
  const chunks = [];
  const original = process.stdout.write.bind(process.stdout);
  process.stdout.write = (chunk) => {
    chunks.push(String(chunk));
    return true;
  };
  return {
    text() {
      return chunks.join('');
    },
    restore() {
      process.stdout.write = original;
    },
  };
}

test('buildExpectedFilesForRow computes s3_hash from verified bytes and sorts by name', () => {
  const dir = makeTempDir();
  const b = Buffer.from('bbb');
  const a = Buffer.from('aaa');
  const row = makeRow(dir, 'scp-173', [
    writeAttachment(dir, 'z-last.png', b),
    writeAttachment(dir, 'a-first.png', a),
  ]);

  const expected = buildExpectedFilesForRow(row, 'row');
  assert.deepEqual(expected, [
    { name: 'a-first.png', size: 3, s3_hash: sha512(a) },
    { name: 'z-last.png', size: 3, s3_hash: sha512(b) },
  ]);
});

test('buildExpectedFilesForRow accepts empty attachments', () => {
  const row = { fullname: 'no-files', attachments: [] };
  assert.deepEqual(buildExpectedFilesForRow(row), []);
});

test('buildExpectedFilesForRow fails closed on missing attachments field', () => {
  assert.throws(
    () => buildExpectedFilesForRow({ fullname: 'scp-173' }),
    /missing attachments/u,
  );
});

test('buildExpectedFilesForRow fails closed on duplicate filenames', () => {
  const dir = makeTempDir();
  const first = writeAttachment(dir, 'a/dup.png', Buffer.from('same-name'));
  const second = writeAttachment(dir, 'b/dup.png', Buffer.from('other'));
  // same filename, different file paths/bytes - ambiguous for import verification
  second.filename = 'dup.png';
  first.filename = 'dup.png';
  const row = makeRow(dir, 'scp-173', [first, second]);
  assert.throws(() => buildExpectedFilesForRow(row), /ambiguous duplicate attachment filename dup\.png/u);
});

test('buildExpectedFilesForRow fails closed on malformed hash metadata', () => {
  const dir = makeTempDir();
  const attachment = writeAttachment(dir, 'a.bin', Buffer.from('abc'));
  attachment.sha256 = 'NOT-A-HASH';
  const row = makeRow(dir, 'scp-173', [attachment]);
  assert.throws(() => buildExpectedFilesForRow(row), /invalid attachment sha256 for a\.bin/u);
});

test('buildExpectedFilesForRow fails closed on malformed size metadata', () => {
  const dir = makeTempDir();
  const attachment = writeAttachment(dir, 'a.bin', Buffer.from('abc'));
  attachment.size = -1;
  const row = makeRow(dir, 'scp-173', [attachment]);
  assert.throws(() => buildExpectedFilesForRow(row), /attachment size must be a non-negative safe integer/u);
});

test('buildExpectedFilesForRow fails closed on missing file path metadata', () => {
  const dir = makeTempDir();
  const attachment = writeAttachment(dir, 'a.bin', Buffer.from('abc'));
  delete attachment.file_path;
  const row = makeRow(dir, 'scp-173', [attachment]);
  assert.throws(() => buildExpectedFilesForRow(row), /attachment file_path must be a non-empty string/u);
});

test('buildExpectedFilesForRow fails closed when bytes do not match recorded sha256', () => {
  const dir = makeTempDir();
  const attachment = writeAttachment(dir, 'a.bin', Buffer.from('abc'));
  fs.writeFileSync(attachment.file_path, Buffer.from('tampered'));
  const row = makeRow(dir, 'scp-173', [attachment]);
  assert.throws(() => buildExpectedFilesForRow(row), /attachment sha256 mismatch/u);
});

test('buildExpectedFilesForRow fails closed when bytes do not match recorded size', () => {
  const dir = makeTempDir();
  const attachment = writeAttachment(dir, 'a.bin', Buffer.from('abc'));
  // keep sha256 wrong if size changed? easier: make size mismatch by lying size but keep file same length impossible;
  // instead write different bytes with same size? no. change recorded size to wrong value.
  attachment.size = 99;
  // sha256 still matches actual bytes, size mismatch triggers
  const row = makeRow(dir, 'scp-173', [attachment]);
  assert.throws(() => buildExpectedFilesForRow(row), /attachment size mismatch/u);
});

test('readManifestRows reads JSONL and JSON array manifests', () => {
  const dir = makeTempDir();
  const rows = [{ fullname: 'b', attachments: [] }, { fullname: 'a', attachments: [] }];
  const jsonlPath = path.join(dir, 'manifest.jsonl');
  fs.writeFileSync(jsonlPath, `${rows.map((row) => JSON.stringify(row)).join('\n')}\n`);
  assert.deepEqual(readManifestRows(jsonlPath), rows);

  const jsonPath = path.join(dir, 'manifest.json');
  fs.writeFileSync(jsonPath, `${JSON.stringify(rows)}\n`);
  assert.deepEqual(readManifestRows(jsonPath), rows);
});

test('readManifestRows fails closed on malformed JSONL', () => {
  const dir = makeTempDir();
  const bad = path.join(dir, 'bad.jsonl');
  fs.writeFileSync(bad, '{"fullname":"ok"}\n{not json}\n');
  assert.throws(() => readManifestRows(bad), /line 2 is not valid JSON/u);
});

test('indexManifestRows fails closed on duplicate fullname', () => {
  assert.throws(
    () => indexManifestRows([{ fullname: 'scp-173', attachments: [] }, { fullname: 'scp-173', attachments: [] }]),
    /duplicate fullname scp-173/u,
  );
});

test('readPageMap accepts object and array forms', () => {
  const dir = makeTempDir();
  const objectPath = path.join(dir, 'map.json');
  fs.writeFileSync(objectPath, JSON.stringify({ 'scp-173': 3000000023, 'scp-682': 3000000100 }));
  assert.deepEqual(readPageMap(objectPath), [
    { slug: 'scp-173', page_id: 3000000023 },
    { slug: 'scp-682', page_id: 3000000100 },
  ]);

  const arrayPath = path.join(dir, 'map-array.json');
  fs.writeFileSync(arrayPath, JSON.stringify([
    { slug: 'scp-173', page_id: 3000000023 },
    { fullname: 'scp-682', page_id: 3000000100 },
  ]));
  assert.deepEqual(readPageMap(arrayPath), [
    { slug: 'scp-173', page_id: 3000000023 },
    { slug: 'scp-682', page_id: 3000000100 },
  ]);
});

test('readPageMap fails closed on malformed entries', () => {
  const dir = makeTempDir();
  const bad = path.join(dir, 'bad.json');
  fs.writeFileSync(bad, JSON.stringify([{ slug: 'scp-173' }]));
  assert.throws(() => readPageMap(bad), /page_id must be a safe integer/u);

  fs.writeFileSync(bad, JSON.stringify([{ slug: 'scp-173', page_id: 1, extra: true }]));
  assert.throws(() => readPageMap(bad), /unknown field 'extra'/u);

  fs.writeFileSync(bad, JSON.stringify([]));
  assert.throws(() => readPageMap(bad), /must not be empty/u);
});

test('generateImportedPageFilesInventory emits exact single-page inventory shape', () => {
  const dir = makeTempDir();
  const bytes = Buffer.from('payload');
  const row = makeRow(dir, 'scp-173', [writeAttachment(dir, 'theend.jpg', bytes)]);
  const result = generateImportedPageFilesInventory({
    siteId: 6000006,
    manifestRows: [row],
    slug: 'scp-173',
    pageId: 3000000023,
  });

  assert.deepEqual(result, {
    site_id: 6000006,
    page_id: 3000000023,
    expected: [
      { name: 'theend.jpg', size: bytes.length, s3_hash: sha512(bytes) },
    ],
  });
});

test('generateImportedPageFilesInventory emits deterministic output for the same input', () => {
  const dir = makeTempDir();
  const a = writeAttachment(dir, 'b.bin', Buffer.from('b'));
  const b = writeAttachment(dir, 'a.bin', Buffer.from('a'));
  const row = makeRow(dir, 'scp-173', [a, b]);
  const input = { siteId: 6000006, manifestRows: [row], slug: 'scp-173', pageId: 3000000023 };
  const first = generateImportedPageFilesInventory(input);
  const second = generateImportedPageFilesInventory(input);
  assert.deepEqual(first, second);
  assert.deepEqual(first.expected.map((entry) => entry.name), ['a.bin', 'b.bin']);
});

test('generateImportedPageFilesInventory fails closed on unknown slug', () => {
  const row = { fullname: 'scp-173', attachments: [] };
  assert.throws(
    () => generateImportedPageFilesInventory({ siteId: 1, manifestRows: [row], slug: 'scp-999', pageId: 2 }),
    /manifest has no row for slug scp-999/u,
  );
});

test('generateImportedPageFilesInventory fails closed on unknown page/site identity', () => {
  const row = { fullname: 'scp-173', attachments: [] };
  assert.throws(
    () => generateImportedPageFilesInventory({ siteId: null, manifestRows: [row], slug: 'scp-173', pageId: 2 }),
    /site_id must be a safe integer/u,
  );
  assert.throws(
    () => generateImportedPageFilesInventory({ siteId: 1, manifestRows: [row], slug: 'scp-173', pageId: null }),
    /page_id must be a safe integer/u,
  );
});

test('generateImportedPageFilesInventory batch mode emits pages wrapper', () => {
  const dir = makeTempDir();
  const rowA = makeRow(dir, 'scp-173', [writeAttachment(dir, 'a.bin', Buffer.from('a'))]);
  const rowB = { fullname: 'scp-682', attachments: [] };
  const result = generateImportedPageFilesInventory({
    siteId: 6000006,
    manifestRows: [rowA, rowB],
    pageMap: [
      { slug: 'scp-173', page_id: 3000000023 },
      { slug: 'scp-682', page_id: 3000000100 },
    ],
  });

  assert.deepEqual(result, {
    pages: [
      {
        site_id: 6000006,
        page_id: 3000000023,
        expected: [{ name: 'a.bin', size: 1, s3_hash: sha512(Buffer.from('a')) }],
      },
      {
        site_id: 6000006,
        page_id: 3000000100,
        expected: [],
      },
    ],
  });
});

test('batch mode fails closed on missing mapped slug, duplicate slug, and duplicate page_id', () => {
  const row = { fullname: 'scp-173', attachments: [] };
  assert.throws(
    () => generateImportedPageFilesInventory({ siteId: 1, manifestRows: [row], pageMap: [{ slug: 'missing', page_id: 2 }] }),
    /manifest has no row for slug missing/u,
  );
  assert.throws(
    () => generateImportedPageFilesInventory({
      siteId: 1,
      manifestRows: [row, { fullname: 'scp-682', attachments: [] }],
      pageMap: [{ slug: 'scp-173', page_id: 2 }, { slug: 'scp-173', page_id: 3 }],
    }),
    /duplicate slug scp-173/u,
  );
  assert.throws(
    () => generateImportedPageFilesInventory({
      siteId: 1,
      manifestRows: [row, { fullname: 'scp-682', attachments: [] }],
      pageMap: [{ slug: 'scp-173', page_id: 2 }, { slug: 'scp-682', page_id: 2 }],
    }),
    /duplicate page_id 2/u,
  );
});

test('generated single-page and batch outputs are accepted by verify-imported-page-files normalization', () => {
  const dir = makeTempDir();
  const row = makeRow(dir, 'scp-173', [writeAttachment(dir, 'a.bin', Buffer.from('abc'))]);
  const single = generateImportedPageFilesInventory({ siteId: 6000006, manifestRows: [row], slug: 'scp-173', pageId: 3000000023 });
  const normalizedSingle = normalizeInventory(single);
  assert.equal(normalizedSingle.length, 1);
  assert.equal(normalizedSingle[0].site_id, 6000006);
  assert.equal(normalizedSingle[0].expected[0].s3_hash, sha512(Buffer.from('abc')));

  const batch = generateImportedPageFilesInventory({
    siteId: 6000006,
    manifestRows: [row, { fullname: 'scp-682', attachments: [] }],
    pageMap: [
      { slug: 'scp-173', page_id: 3000000023 },
      { slug: 'scp-682', page_id: 3000000100 },
    ],
  });
  const normalizedBatch = normalizeInventory(batch);
  assert.equal(normalizedBatch.length, 2);
  assert.deepEqual(normalizedBatch[1], { site_id: 6000006, page_id: 3000000100, expected: [] });
});

test('parseArgs validates required arguments and mode conflicts', () => {
  assert.throws(() => parseArgs([]), /exactly one of --manifest or --row is required/u);
  assert.throws(() => parseArgs(['--manifest', 'm.jsonl', '--row', 'r.json', '--site-id', '1', '--page-id', '2', '--slug', 'x']), /exactly one of --manifest or --row is required/u);
  assert.throws(() => parseArgs(['--manifest', 'm.jsonl', '--page-id', '2', '--slug', 'x']), /--site-id is required/u);
  assert.throws(() => parseArgs(['--manifest', 'm.jsonl', '--site-id', '1', '--slug', 'x']), /requires --page-id/u);
  assert.throws(() => parseArgs(['--manifest', 'm.jsonl', '--site-id', '1', '--page-id', '2']), /requires --slug/u);
  assert.throws(() => parseArgs(['--manifest', 'm.jsonl', '--site-id', '1', '--page-id', '2', '--slug', 'x', '--page-map', 'm.json']), /cannot be combined/u);
});

test('parseArgs accepts single and batch modes', () => {
  const single = parseArgs(['--manifest', 'm.jsonl', '--site-id', '6000006', '--page-id', '3000000023', '--slug', 'scp-173']);
  assert.equal(single.siteId, 6000006);
  assert.equal(single.pageId, 3000000023);
  assert.equal(single.slug, 'scp-173');

  const batch = parseArgs(['--manifest', 'm.jsonl', '--site-id', '6000006', '--page-map', 'map.json']);
  assert.equal(batch.pageMap, 'map.json');
  assert.equal(batch.pageId, null);

  const rowMode = parseArgs(['--row', 'row.json', '--site-id', '6000006', '--page-id', '3000000023']);
  assert.equal(rowMode.row, 'row.json');
  assert.equal(rowMode.slug, null);
});

test('loadManifestRows reads a single row file', () => {
  const dir = makeTempDir();
  const rowPath = path.join(dir, 'row.json');
  const row = { fullname: 'scp-173', attachments: [] };
  fs.writeFileSync(rowPath, `${JSON.stringify(row)}\n`);
  assert.deepEqual(loadManifestRows({ row: rowPath, manifest: null }), [row]);
});

test('main emits deterministic JSON and writes output file', async () => {
  const dir = makeTempDir();
  const bytes = Buffer.from('hello');
  const row = makeRow(dir, 'scp-173', [writeAttachment(dir, 'hello.bin', bytes)]);
  const manifestPath = path.join(dir, 'manifest.jsonl');
  fs.writeFileSync(manifestPath, `${JSON.stringify(row)}\n`);
  const outputPath = path.join(dir, 'out', 'inventory.json');

  const stdout = captureStdout();
  try {
    const code = await main([
      '--manifest', manifestPath,
      '--site-id', '6000006',
      '--slug', 'scp-173',
      '--page-id', '3000000023',
      '--output', outputPath,
    ]);
    assert.equal(code, 0);
    const emitted = JSON.parse(stdout.text());
    const written = JSON.parse(fs.readFileSync(outputPath, 'utf8'));
    assert.deepEqual(emitted, written);
    assert.deepEqual(emitted, {
      site_id: 6000006,
      page_id: 3000000023,
      expected: [{ name: 'hello.bin', size: 5, s3_hash: sha512(bytes) }],
    });
  } finally {
    stdout.restore();
  }
});

test('main fails closed for missing manifest row slug', async () => {
  const dir = makeTempDir();
  const manifestPath = path.join(dir, 'manifest.jsonl');
  fs.writeFileSync(manifestPath, `${JSON.stringify({ fullname: 'scp-173', attachments: [] })}\n`);

  await assert.rejects(
    () => main([
      '--manifest', manifestPath,
      '--site-id', '6000006',
      '--slug', 'scp-999',
      '--page-id', '3000000023',
    ]),
    /manifest has no row for slug scp-999/u,
  );
});

test('row mode infers slug from a single manifest row', async () => {
  const dir = makeTempDir();
  const bytes = Buffer.from('row-mode');
  const row = makeRow(dir, 'scp-173', [writeAttachment(dir, 'r.bin', bytes)]);
  const rowPath = path.join(dir, 'row.json');
  fs.writeFileSync(rowPath, `${JSON.stringify(row)}\n`);

  const stdout = captureStdout();
  try {
    const code = await main(['--row', rowPath, '--site-id', '1', '--page-id', '2']);
    assert.equal(code, 0);
    const emitted = JSON.parse(stdout.text());
    assert.deepEqual(emitted, {
      site_id: 1,
      page_id: 2,
      expected: [{ name: 'r.bin', size: bytes.length, s3_hash: sha512(bytes) }],
    });
  } finally {
    stdout.restore();
  }
});

test('main emits batch pages wrapper from page-map', async () => {
  const dir = makeTempDir();
  const row = makeRow(dir, 'scp-173', []);
  const manifestPath = path.join(dir, 'manifest.jsonl');
  fs.writeFileSync(manifestPath, `${JSON.stringify(row)}\n`);
  const mapPath = path.join(dir, 'map.json');
  fs.writeFileSync(mapPath, JSON.stringify([{ slug: 'scp-173', page_id: 99 }]));

  const stdout = captureStdout();
  try {
    const code = await main(['--manifest', manifestPath, '--site-id', '7', '--page-map', mapPath]);
    assert.equal(code, 0);
    const emitted = JSON.parse(stdout.text());
    assert.deepEqual(emitted, { pages: [{ site_id: 7, page_id: 99, expected: [] }] });
    const normalized = normalizeInventory(emitted);
    assert.equal(normalized.length, 1);
  } finally {
    stdout.restore();
  }
});

