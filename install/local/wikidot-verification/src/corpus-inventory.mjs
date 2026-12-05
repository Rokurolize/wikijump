import fs from 'node:fs';
import path from 'node:path';

const ACTIVE_OR_DELETED = new Set(['active', 'deleted']);

function fail(message) {
  throw new Error(message);
}

function expectObject(value, name) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    fail(`${name} must be an object`);
  }
  return value;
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

function readOptionalTextFile(filePath, name) {
  let text;
  try {
    text = fs.readFileSync(filePath, 'utf8');
  } catch (error) {
    if (error && error.code === 'ENOENT') return null;
    fail(`cannot read ${name} ${filePath}: ${error.message}`);
  }
  const trimmed = text.trim();
  return trimmed === '' ? null : trimmed;
}

function normalizeEntityId(value, name) {
  if (value === undefined || value === null || value === '') return null;
  if (typeof value !== 'string') fail(`${name} must be a string or null`);
  const trimmed = value.trim();
  return trimmed === '' ? null : trimmed;
}

function normalizeSlug(value, name) {
  if (typeof value !== 'string' || value.length === 0) {
    fail(`${name} must be a non-empty string`);
  }
  return value;
}

export function readCorpusPageInventoryEntry(pagesDir, slug) {
  const name = normalizeSlug(slug, 'corpus page slug');
  const pageDir = path.join(pagesDir, name);
  const currentPath = path.join(pageDir, 'current.json');

  let currentText = null;
  try {
    currentText = fs.readFileSync(currentPath, 'utf8');
  } catch (error) {
    if (!error || error.code !== 'ENOENT') {
      fail(`cannot read current.json for corpus page ${name}: ${error.message}`);
    }
  }

  if (currentText !== null) {
    let current;
    try {
      current = JSON.parse(currentText);
    } catch (error) {
      fail(`current.json for corpus page ${name} is not valid JSON: ${error.message}`);
    }
    const entry = expectObject(current, `current.json for corpus page ${name}`);
    const status = entry.status;
    if (typeof status !== 'string' || !ACTIVE_OR_DELETED.has(status)) {
      fail(`current.json for corpus page ${name} has unsupported status ${JSON.stringify(status)}`);
    }
    const entityId = normalizeEntityId(entry.entity_id, `current.json for corpus page ${name}.entity_id`);
    if (entityId === null) {
      fail(`current.json for corpus page ${name} is missing entity_id`);
    }
    return {
      slug: name,
      entity_id: entityId,
      status,
    };
  }

  const entityId = readOptionalTextFile(
    path.join(pageDir, 'entity_id.txt'),
    `entity_id.txt for corpus page ${name}`,
  );
  return {
    slug: name,
    entity_id: entityId,
    status: 'missing_current',
  };
}

export function readCorpusInventoryFromPagesDir(pagesDir) {
  let entries;
  try {
    entries = fs.readdirSync(pagesDir, { withFileTypes: true });
  } catch (error) {
    fail(`cannot read corpus pages directory ${pagesDir}: ${error.message}`);
  }

  const slugs = entries
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort((a, b) => a.localeCompare(b));

  return slugs.map((slug) => readCorpusPageInventoryEntry(pagesDir, slug));
}

export function readCorpusInventoryFromPagesDirs(pagesDirs) {
  if (!Array.isArray(pagesDirs) || pagesDirs.length === 0) {
    fail('pagesDirs must be a non-empty array');
  }
  const seen = new Set();
  const rows = [];
  for (const pagesDir of pagesDirs) {
    if (typeof pagesDir !== 'string' || pagesDir.length === 0) {
      fail('pages directory path must be a non-empty string');
    }
    for (const row of readCorpusInventoryFromPagesDir(pagesDir)) {
      if (seen.has(row.slug)) {
        fail(`corpus inventory contains duplicate slug ${row.slug}`);
      }
      seen.add(row.slug);
      rows.push(row);
    }
  }
  rows.sort((a, b) => a.slug.localeCompare(b.slug));
  return rows;
}

export function formatCorpusInventory(rows) {
  if (!Array.isArray(rows)) fail('corpus inventory rows must be an array');
  return `${JSON.stringify(rows, null, 2)}\n`;
}
