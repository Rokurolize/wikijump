export const STANDING_INVENTORY_COLUMNS = Object.freeze([
  'slug',
  'from_wikidot',
  'source_site',
  'source_entity_id',
  'source_fullname',
]);

export const STANDING_INVENTORY_SELECT = `SELECT
  p.slug,
  p.from_wikidot,
  s.source_site,
  s.source_entity_id::text AS source_entity_id,
  s.source_fullname
FROM page p
LEFT JOIN wikidot_page_snapshot s ON s.page_id = p.page_id
WHERE p.site_id = __SITE_ID__
  AND p.deleted_at IS NULL
ORDER BY p.slug`;

function fail(message) {
  throw new Error(message);
}

export function parseSiteId(value, name = 'site_id') {
  const text = typeof value === 'number' ? String(value) : value;
  if (typeof text !== 'string' || !/^-?\d+$/u.test(text)) {
    fail(`${name} must be an integer`);
  }
  const parsed = Number.parseInt(text, 10);
  if (!Number.isSafeInteger(parsed)) fail(`${name} must be a safe integer`);
  return parsed;
}

export function buildStandingInventoryQuery(siteId) {
  const id = parseSiteId(siteId, 'site_id');
  return STANDING_INVENTORY_SELECT.replace('__SITE_ID__', String(id));
}

function expectObject(value, name) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    fail(`${name} must be an object`);
  }
  return value;
}

function normalizeBoolean(value, name) {
  if (value === true || value === false) return value;
  if (value === 't' || value === 'true' || value === '1') return true;
  if (value === 'f' || value === 'false' || value === '0') return false;
  fail(`${name} must be a boolean`);
}

function normalizeNullableText(value, name) {
  if (value === undefined || value === null) return null;
  if (typeof value !== 'string') fail(`${name} must be a string or null`);
  if (value === '') return null;
  return value;
}

function normalizeSlug(value, name) {
  if (typeof value !== 'string' || value.length === 0) {
    fail(`${name} must be a non-empty string`);
  }
  return value;
}

export function normalizeStandingInventoryRow(value, index = 0) {
  const row = expectObject(value, `standing inventory row ${index}`);
  const allowed = new Set([...STANDING_INVENTORY_COLUMNS, 'deleted']);
  for (const key of Object.keys(row)) {
    if (!allowed.has(key)) {
      fail(`standing inventory row ${index} has unknown field '${key}'`);
    }
  }
  for (const column of STANDING_INVENTORY_COLUMNS) {
    if (!(column in row)) {
      fail(`standing inventory row ${index} is missing '${column}'`);
    }
  }
  if ('deleted' in row) {
    const deleted = normalizeBoolean(row.deleted, `standing inventory row ${index}.deleted`);
    if (deleted) fail(`standing inventory row ${index} is deleted; provide only live standing rows`);
  }
  return {
    slug: normalizeSlug(row.slug, `standing inventory row ${index}.slug`),
    from_wikidot: normalizeBoolean(row.from_wikidot, `standing inventory row ${index}.from_wikidot`),
    source_site: normalizeNullableText(row.source_site, `standing inventory row ${index}.source_site`),
    source_entity_id: normalizeNullableText(row.source_entity_id, `standing inventory row ${index}.source_entity_id`),
    source_fullname: normalizeNullableText(row.source_fullname, `standing inventory row ${index}.source_fullname`),
  };
}

export function normalizeStandingInventoryRows(value) {
  if (!Array.isArray(value)) fail('standing inventory rows must be an array');
  return value.map((row, index) => normalizeStandingInventoryRow(row, index));
}

export function parseStandingInventoryTsv(text) {
  const lines = String(text)
    .split('\n')
    .map((line) => line.replace(/\r$/u, ''))
    .filter((line) => line.length > 0);
  return lines.map((line, index) => {
    const fields = line.split('\t');
    if (fields.length !== STANDING_INVENTORY_COLUMNS.length) {
      fail(`standing inventory TSV row ${index} expected ${STANDING_INVENTORY_COLUMNS.length} tab columns, got ${fields.length}`);
    }
    const row = {};
    for (let columnIndex = 0; columnIndex < STANDING_INVENTORY_COLUMNS.length; columnIndex += 1) {
      row[STANDING_INVENTORY_COLUMNS[columnIndex]] = fields[columnIndex];
    }
    return normalizeStandingInventoryRow(row, index);
  });
}

export function formatStandingInventory(rows) {
  return `${JSON.stringify(normalizeStandingInventoryRows(rows), null, 2)}\n`;
}
