import fs from 'node:fs';

import { attachmentS3KeyHex } from './corpus-attachment-direct.mjs';
import { readCorpusAttachmentBytes } from './corpus-import-attachments.mjs';

function fail(message) {
  throw new Error(message);
}

function expectObject(value, name) {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    fail(`${name} must be an object`);
  }
  return value;
}

function expectArray(value, name) {
  if (!Array.isArray(value)) fail(`${name} must be an array`);
  return value;
}

function expectString(value, name) {
  if (typeof value !== 'string' || value.length === 0) {
    fail(`${name} must be a non-empty string`);
  }
  return value;
}

function parseSafeInteger(value, name) {
  if (typeof value !== 'number' || !Number.isInteger(value) || !Number.isSafeInteger(value)) {
    fail(`${name} must be a safe integer`);
  }
  return value;
}

function normalizeSlug(value, name) {
  return expectString(value, name).normalize('NFC').trim();
}

function sortByName(entries) {
  return [...entries].sort((a, b) => {
    if (a.name < b.name) return -1;
    if (a.name > b.name) return 1;
    return 0;
  });
}

export function readJsonFile(filePath, name = 'input') {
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

export function readManifestRows(filePath) {
  let text;
  try {
    text = fs.readFileSync(filePath, 'utf8');
  } catch (error) {
    fail(`cannot read manifest ${filePath}: ${error.message}`);
  }
  const trimmed = text.trim();
  if (trimmed.length === 0) fail(`manifest ${filePath} is empty`);

  if (trimmed.startsWith('[')) {
    let value;
    try {
      value = JSON.parse(trimmed);
    } catch (error) {
      fail(`manifest ${filePath} is not valid JSON: ${error.message}`);
    }
    const rows = expectArray(value, 'manifest');
    return rows.map((row, index) => expectObject(row, `manifest[${index}]`));
  }

  const rows = [];
  const lines = text.split('\n');
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    if (line.trim().length === 0) continue;
    let value;
    try {
      value = JSON.parse(line);
    } catch (error) {
      fail(`manifest ${filePath} line ${index + 1} is not valid JSON: ${error.message}`);
    }
    rows.push(expectObject(value, `manifest line ${index + 1}`));
  }
  if (rows.length === 0) fail(`manifest ${filePath} contains no rows`);
  return rows;
}

function rowFullname(row, label) {
  const value = row.fullname ?? row.slug;
  return normalizeSlug(value, `${label}.fullname`);
}

export function indexManifestRows(rows) {
  expectArray(rows, 'manifest rows');
  const bySlug = new Map();
  rows.forEach((row, index) => {
    const entry = expectObject(row, `manifest row ${index}`);
    const slug = rowFullname(entry, `manifest row ${index}`);
    if (bySlug.has(slug)) {
      fail(`manifest contains duplicate fullname ${slug}`);
    }
    bySlug.set(slug, entry);
  });
  return bySlug;
}

export function readPageMap(filePath) {
  const value = readJsonFile(filePath, 'page map');

  if (Array.isArray(value)) {
    if (value.length === 0) fail('page map must not be empty');
    return value.map((entry, index) => {
      const item = expectObject(entry, `page map[${index}]`);
      const allowed = new Set(['slug', 'fullname', 'page_id']);
      for (const key of Object.keys(item)) {
        if (!allowed.has(key)) fail(`page map[${index}] contains unknown field '${key}'`);
      }
      const slug = normalizeSlug(item.slug ?? item.fullname, `page map[${index}].slug`);
      const pageId = parseSafeInteger(item.page_id, `page map[${index}].page_id`);
      return { slug, page_id: pageId };
    });
  }

  const item = expectObject(value, 'page map');
  const entries = Object.entries(item);
  if (entries.length === 0) fail('page map must not be empty');
  return entries.map(([key, pageId]) => {
    const slug = normalizeSlug(key, 'page map slug');
    return { slug, page_id: parseSafeInteger(pageId, `page map entry ${slug}.page_id`) };
  });
}

function assertUniquePageIds(entries) {
  const seen = new Set();
  for (const entry of entries) {
    if (seen.has(entry.page_id)) {
      fail(`page map contains duplicate page_id ${entry.page_id}`);
    }
    seen.add(entry.page_id);
  }
}

function assertUniqueSlugs(entries) {
  const seen = new Set();
  for (const entry of entries) {
    if (seen.has(entry.slug)) {
      fail(`page map contains duplicate slug ${entry.slug}`);
    }
    seen.add(entry.slug);
  }
}

export function buildExpectedFilesForRow(row, label = 'manifest row') {
  const entry = expectObject(row, label);
  const fullname = rowFullname(entry, label);
  if (!Object.hasOwn(entry, 'attachments')) {
    fail(`${label} (${fullname}) is missing attachments`);
  }
  const attachments = expectArray(entry.attachments, `${label}.attachments`);
  const seenNames = new Set();
  const expected = attachments.map((attachment, index) => {
    const itemLabel = `${label}.attachments[${index}]`;
    // readCorpusAttachmentBytes validates object shape, filename, file_path, sha256, size
    // and verifies the bytes match sha256/size. It is the authoritative source-metadata check.
    const bytes = readCorpusAttachmentBytes({ fullname }, attachment);
    const item = expectObject(attachment, itemLabel);
    const name = item.filename;
    if (seenNames.has(name)) {
      fail(`${label} (${fullname}) has ambiguous duplicate attachment filename ${name}`);
    }
    seenNames.add(name);
    return {
      name,
      size: item.size,
      s3_hash: attachmentS3KeyHex(bytes),
    };
  });

  return sortByName(expected);
}

export function buildPageInventory({ siteId, pageId, row, label }) {
  return {
    site_id: parseSafeInteger(siteId, 'site_id'),
    page_id: parseSafeInteger(pageId, 'page_id'),
    expected: buildExpectedFilesForRow(row, label),
  };
}

export function generateImportedPageFilesInventory({ siteId, manifestRows, pageMap, slug, pageId }) {
  const normalizedSiteId = parseSafeInteger(siteId, 'site_id');
  const rowsBySlug = indexManifestRows(manifestRows);

  if (pageMap !== undefined && pageMap !== null) {
    if (slug !== undefined && slug !== null || pageId !== undefined && pageId !== null) {
      fail('batch page-map mode does not accept --slug or --page-id');
    }
    const entries = pageMap;
    assertUniqueSlugs(entries);
    assertUniquePageIds(entries);
    const pages = entries.map((entry) => {
      const row = rowsBySlug.get(entry.slug);
      if (!row) {
        fail(`manifest has no row for slug ${entry.slug}`);
      }
      return buildPageInventory({
        siteId: normalizedSiteId,
        pageId: entry.page_id,
        row,
        label: `manifest row ${entry.slug}`,
      });
    });
    return { pages };
  }

  const normalizedPageId = parseSafeInteger(pageId, 'page_id');
  let normalizedSlug;
  if (slug !== undefined && slug !== null) {
    normalizedSlug = normalizeSlug(slug, 'slug');
  } else {
    if (rowsBySlug.size !== 1) {
      fail('slug is required when the input contains more than one manifest row');
    }
    normalizedSlug = [...rowsBySlug.keys()][0];
  }
  const row = rowsBySlug.get(normalizedSlug);
  if (!row) {
    fail(`manifest has no row for slug ${normalizedSlug}`);
  }
  const rowSlug = rowFullname(row, `manifest row ${normalizedSlug}`);
  if (rowSlug !== normalizedSlug) {
    fail(`manifest row slug mismatch: expected ${normalizedSlug}, got ${rowSlug}`);
  }
  return buildPageInventory({
    siteId: normalizedSiteId,
    pageId: normalizedPageId,
    row,
    label: `manifest row ${normalizedSlug}`,
  });
}
