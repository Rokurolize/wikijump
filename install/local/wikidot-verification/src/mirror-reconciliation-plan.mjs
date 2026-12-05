import fs from 'node:fs';

export const NO_MUTATION_LABEL = 'plan/no-mutation';

const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/iu;

export const MEASURED_SCP_WIKI_SITE_ID = 6000006;
export const MEASURED_SCP_WIKI_SOURCE_SITE = 'scp-wiki';
export const MEASURED_SCP_WIKI_DECLARED_EXTRA_CANDIDATES = Object.freeze([
  '_admin',
  'art-7218:the-orbital-period-of-mars',
  'art-art-exchange-2025:gift-for-intercedent',
  'art-bk123:art-page',
  'art-forgotten-files-scp:bonus',
  'art-object-class:friend',
  'art-re:goi-arts',
  'art-scp-5125:the-gourmand',
  'art-scp-8200:the-phantom-sea',
  'art-site-13-incident-arc:scp-1730-fanart',
  'art-tuukon-s-submissions-goitober-2023:day-1',
  'art-uiu-bodycam-footage:2009',
  'art-visual-art-archive-entry:the-lost-star-circle-of-life',
  'codex-parser-compact-20260710',
  'codex-parser-compact-variant-20260710',
  'codex-parser-dense199-20260710',
  'codex-parser-dense200-20260710',
  'codex-parser-quoted-multiline-20260710',
  'codex-parser-quoted-sameline-20260710',
  'fragment-art:agente-shuffle-s-2022-art-exchange-gifts-0',
  'fragment-art:agente-shuffle-s-2022-art-exchange-gifts-1',
  'fragment-art:agente-shuffle-s-2022-art-exchange-gifts-2',
  'fragment-component:offset-timeline-0',
  'fragment-component:offset-timeline-1',
  'listpages-scp-tag-test',
]);

function fail(message) {
  throw new Error(message);
}

function expectObject(value, name) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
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

function optionalString(value, name) {
  if (value === undefined || value === null || value === '') return null;
  if (typeof value !== 'string') fail(`${name} must be a string or null`);
  return value;
}

function expectBoolean(value, name) {
  if (typeof value !== 'boolean') fail(`${name} must be a boolean`);
  return value;
}

function normalizeSlug(value, name) {
  return expectString(value, name).normalize('NFC').trim().toLowerCase();
}

function normalizeEntityId(value, name) {
  if (value === undefined || value === null || value === '') return null;
  const normalized = expectString(value, name).trim().toLowerCase();
  if (!UUID_PATTERN.test(normalized)) fail(`${name} must be a UUID`);
  return normalized;
}

function sortedUnique(values) {
  return [...new Set(values)].sort((a, b) => a.localeCompare(b));
}

function sameStringArray(actual, expected) {
  return actual.length === expected.length && actual.every((value, index) => value === expected[index]);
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

export function readStandingRows(value) {
  const rows = expectArray(value, 'standing export');
  const seen = new Set();
  return rows.map((row, index) => {
    const entry = expectObject(row, `standing export row ${index}`);
    const slug = normalizeSlug(entry.slug, `standing export row ${index}.slug`);
    if (seen.has(slug)) fail(`standing export contains duplicate slug ${slug}`);
    seen.add(slug);
    const deleted = entry.deleted === undefined ? false : expectBoolean(entry.deleted, `standing export row ${index}.deleted`);
    if (deleted) fail(`standing export row ${slug} is deleted; provide only live standing rows`);
    return {
      slug,
      from_wikidot: expectBoolean(entry.from_wikidot, `standing export row ${index}.from_wikidot`),
      source_site: optionalString(entry.source_site, `standing export row ${index}.source_site`),
      source_entity_id: normalizeEntityId(entry.source_entity_id, `standing export row ${index}.source_entity_id`),
      source_fullname: optionalString(entry.source_fullname, `standing export row ${index}.source_fullname`),
    };
  });
}

const CORPUS_STATUSES = new Set(['active', 'deleted', 'missing_current']);

export function readCorpusRows(value) {
  const rows = expectArray(value, 'corpus inventory');
  const seen = new Set();
  return rows.map((row, index) => {
    const entry = expectObject(row, `corpus inventory row ${index}`);
    const slug = normalizeSlug(entry.slug, `corpus inventory row ${index}.slug`);
    if (seen.has(slug)) fail(`corpus inventory contains duplicate slug ${slug}`);
    seen.add(slug);
    const status = expectString(entry.status, `corpus inventory row ${index}.status`);
    if (!CORPUS_STATUSES.has(status)) {
      fail(`corpus inventory row ${slug} has unsupported status ${status}`);
    }
    return {
      slug,
      entity_id: normalizeEntityId(entry.entity_id, `corpus inventory row ${index}.entity_id`),
      status,
    };
  });
}

export function indexCorpusRows(corpusRows) {
  const bySlug = new Map();
  const slugByEntity = new Map();
  let entityComplete = true;
  for (const row of corpusRows) {
    bySlug.set(row.slug, row);
    if (row.entity_id) {
      if (!slugByEntity.has(row.entity_id)) slugByEntity.set(row.entity_id, row.slug);
    } else {
      entityComplete = false;
    }
  }
  return { bySlug, slugByEntity, entityComplete, slugs: corpusRows.map((row) => row.slug) };
}

function classifyNonCorpusStandingRow(row, context) {
  const {
    sourceSite,
    corpusBySlug,
    corpusSlugByEntity,
    standingSlugs,
    declaredExtras,
  } = context;

  if (declaredExtras.has(row.slug)) {
    return { bucket: 'declared_extra_candidates', reason: 'declared-extra' };
  }

  if (!row.from_wikidot && !row.source_entity_id && !row.source_site) {
    return { bucket: 'declared_extra_candidates', reason: 'native-no-snapshot' };
  }

  const corpusSlug = row.source_entity_id ? corpusSlugByEntity.get(row.source_entity_id) : undefined;
  if (row.source_entity_id && corpusSlug && corpusSlug !== row.slug) {
    const targetInCorpus = corpusBySlug.has(corpusSlug);
    const targetOnStanding = standingSlugs.has(corpusSlug);
    return {
      bucket: 'rename_consumed_candidates',
      reason: targetOnStanding ? 'rename-target-occupied' : 'rename-candidate',
      target_slug: corpusSlug,
      target_in_corpus: targetInCorpus,
      target_already_on_standing: targetOnStanding,
    };
  }

  if (row.from_wikidot && row.source_site && row.source_site !== sourceSite) {
    return {
      bucket: 'foreign_sourced_rows_needing_governance_review',
      reason: 'foreign-source-site',
    };
  }

  if (row.from_wikidot && row.source_site === sourceSite && row.source_entity_id && !corpusSlug) {
    return {
      bucket: 'scp_wiki_sourced_delete_candidates_needing_entity_proof',
      reason: 'source-entity-missing-from-corpus-inventory',
    };
  }

  if (row.from_wikidot && row.source_site === sourceSite && !row.source_entity_id) {
    return {
      bucket: 'needs_manual_provenance_review',
      reason: 'scp-wiki-sourced-missing-source-entity-id',
    };
  }

  if (!row.from_wikidot) {
    return {
      bucket: 'needs_manual_provenance_review',
      reason: 'native-row-with-unexpected-provenance-shape',
    };
  }

  return {
    bucket: 'needs_manual_provenance_review',
    reason: 'unclassified-non-corpus-standing-row',
  };
}

export function buildMirrorReconciliationPlan(input) {
  const siteId = input.site_id;
  if (!Number.isInteger(siteId)) fail('site_id must be an integer');
  const sourceSite = normalizeSlug(input.source_site, 'source_site');
  const standingRows = readStandingRows(input.standing_pages);
  const corpusRows = readCorpusRows(input.corpus_pages);
  const declaredExtras = new Set(sortedUnique((input.declared_extras ?? []).map((value, index) => normalizeSlug(value, `declared_extras[${index}]`))));
  const knownConsumedSlugs = new Set(sortedUnique((input.consumed_slugs ?? []).map((value, index) => normalizeSlug(value, `consumed_slugs[${index}]`))));

  const corpus = indexCorpusRows(corpusRows);
  const corpusBySlug = corpus.bySlug;
  const standingSlugs = new Set(standingRows.map((row) => row.slug));
  const standingBySlug = new Map(standingRows.map((row) => [row.slug, row]));

  const buckets = {
    declared_extra_candidates: [],
    rename_consumed_candidates: [],
    scp_wiki_sourced_delete_candidates_needing_entity_proof: [],
    foreign_sourced_rows_needing_governance_review: [],
    needs_manual_provenance_review: [],
  };

  const corpusDeletedRowsStillLiveOnStanding = [];
  const corpusSlugReassignedConflicts = [];

  for (const row of standingRows) {
    const corpusRow = corpusBySlug.get(row.slug);
    if (corpusRow) {
      if (corpusRow.status === 'deleted') {
        corpusDeletedRowsStillLiveOnStanding.push({
          slug: row.slug,
          corpus_status: corpusRow.status,
          source_site: row.source_site,
          source_entity_id: row.source_entity_id,
          from_wikidot: row.from_wikidot,
        });
        continue;
      }
      // Slug exists in corpus (active/missing_current). Check for entity reassignment conflict.
      if (row.source_entity_id && corpus.entityComplete) {
        const expectedSlug = corpus.slugByEntity.get(row.source_entity_id);
        if (expectedSlug && expectedSlug !== row.slug) {
          corpusSlugReassignedConflicts.push({
            slug: row.slug,
            source_site: row.source_site,
            source_entity_id: row.source_entity_id,
            corpus_slug_for_entity: expectedSlug,
            reason: 'standing-slug-present-in-corpus-but-entity-maps-elsewhere',
          });
        }
      }
      continue;
    }

    const classification = classifyNonCorpusStandingRow(row, {
      sourceSite,
      corpusBySlug,
      corpusSlugByEntity: corpus.slugByEntity,
      standingSlugs,
      declaredExtras,
    });
    const item = {
      slug: row.slug,
      from_wikidot: row.from_wikidot,
      source_site: row.source_site,
      source_entity_id: row.source_entity_id,
      source_fullname: row.source_fullname,
      reason: classification.reason,
    };
    if (classification.target_slug !== undefined) item.target_slug = classification.target_slug;
    if (classification.target_in_corpus !== undefined) item.target_in_corpus = classification.target_in_corpus;
    if (classification.target_already_on_standing !== undefined) item.target_already_on_standing = classification.target_already_on_standing;
    if (knownConsumedSlugs.has(row.slug)) item.already_consumed = true;
    buckets[classification.bucket].push(item);
  }

  for (const bucket of Object.values(buckets)) {
    bucket.sort((a, b) => a.slug.localeCompare(b.slug));
  }
  corpusDeletedRowsStillLiveOnStanding.sort((a, b) => a.slug.localeCompare(b.slug));
  corpusSlugReassignedConflicts.sort((a, b) => a.slug.localeCompare(b.slug));

  const corpusActiveRowsMissingFromStanding = corpusRows
    .filter((row) => row.status === 'active' && !standingSlugs.has(row.slug))
    .map((row) => ({ slug: row.slug, entity_id: row.entity_id, status: row.status }))
    .sort((a, b) => a.slug.localeCompare(b.slug));

  const corpusDeletedRowsMissingFromStandingCount = corpusRows
    .filter((row) => row.status === 'deleted' && !standingSlugs.has(row.slug))
    .length;

  const corpusMissingCurrentRowsMissingFromStandingCount = corpusRows
    .filter((row) => row.status === 'missing_current' && !standingSlugs.has(row.slug))
    .length;

  const nonCorpusStandingRows = Object.values(buckets).reduce((sum, rows) => sum + rows.length, 0);

  const measuredScpWiki6000006InventoryMatch = matchesMeasuredScpWiki6000006InventoryInvariants({
    site_id: siteId,
    source_site: sourceSite,
    standing_pages: standingRows,
    corpus_pages: corpusRows,
  });

  return {
    label: NO_MUTATION_LABEL,
    mutation_performed: false,
    matches_measured_scp_wiki_6000006_inventory_invariants: measuredScpWiki6000006InventoryMatch,
    inputs: {
      site_id: siteId,
      source_site: sourceSite,
      standing_live_row_count: standingRows.length,
      corpus_inventory_count: corpusRows.length,
      corpus_entity_complete: corpus.entityComplete,
      declared_extra_input_count: declaredExtras.size,
      known_consumed_slug_input_count: knownConsumedSlugs.size,
    },
    summary: {
      non_corpus_standing_row_count: nonCorpusStandingRows,
      declared_extra_candidate_count: buckets.declared_extra_candidates.length,
      rename_consumed_candidate_count: buckets.rename_consumed_candidates.length,
      rename_target_occupied_count: buckets.rename_consumed_candidates.filter((row) => row.target_already_on_standing === true).length,
      scp_wiki_sourced_delete_candidate_count: buckets.scp_wiki_sourced_delete_candidates_needing_entity_proof.length,
      foreign_sourced_governance_review_count: buckets.foreign_sourced_rows_needing_governance_review.length,
      needs_manual_provenance_review_count: buckets.needs_manual_provenance_review.length,
      corpus_active_missing_from_standing_count: corpusActiveRowsMissingFromStanding.length,
      corpus_deleted_still_live_on_standing_count: corpusDeletedRowsStillLiveOnStanding.length,
      corpus_deleted_missing_from_standing_count: corpusDeletedRowsMissingFromStandingCount,
      corpus_missing_current_missing_from_standing_count: corpusMissingCurrentRowsMissingFromStandingCount,
      corpus_slug_reassigned_conflict_count: corpusSlugReassignedConflicts.length,
    },
    buckets,
    corpus_active_rows_missing_from_standing: corpusActiveRowsMissingFromStanding,
    corpus_deleted_rows_still_live_on_standing: corpusDeletedRowsStillLiveOnStanding,
    corpus_slug_reassigned_conflicts: corpusSlugReassignedConflicts,
  };
}

const MEASURED_SCP_WIKI_INVENTORY_INVARIANTS = Object.freeze({
  standing_live_row_count: 25255,
  corpus_inventory_count: 25534,
  corpus_active_count: 25435,
  corpus_deleted_count: 10,
  corpus_missing_current_count: 89,
  non_corpus_standing_row_count: 374,
  corpus_active_missing_from_standing_count: 653,
  corpus_deleted_still_live_on_standing_count: 10,
});

export function matchesMeasuredScpWiki6000006InventoryInvariants(input) {
  const siteId = input.site_id;
  const sourceSite = typeof input.source_site === 'string' ? input.source_site.normalize('NFC').trim().toLowerCase() : input.source_site;
  if (siteId !== MEASURED_SCP_WIKI_SITE_ID) return false;
  if (sourceSite !== MEASURED_SCP_WIKI_SOURCE_SITE) return false;
  const standingRows = readStandingRows(input.standing_pages);
  const corpusRows = readCorpusRows(input.corpus_pages);
  if (standingRows.length !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.standing_live_row_count) return false;
  if (corpusRows.length !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.corpus_inventory_count) return false;

  const corpusActiveCount = corpusRows.filter((row) => row.status === 'active').length;
  const corpusDeletedCount = corpusRows.filter((row) => row.status === 'deleted').length;
  const corpusMissingCurrentCount = corpusRows.filter((row) => row.status === 'missing_current').length;
  if (corpusActiveCount !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.corpus_active_count) return false;
  if (corpusDeletedCount !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.corpus_deleted_count) return false;
  if (corpusMissingCurrentCount !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.corpus_missing_current_count) return false;

  const corpus = indexCorpusRows(corpusRows);
  const standingSlugs = new Set(standingRows.map((row) => row.slug));

  const nonCorpusStandingRows = standingRows.filter((row) => !corpus.bySlug.has(row.slug));
  if (nonCorpusStandingRows.length !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.non_corpus_standing_row_count) return false;

  const corpusActiveMissing = corpusRows.filter((row) => row.status === 'active' && !standingSlugs.has(row.slug));
  if (corpusActiveMissing.length !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.corpus_active_missing_from_standing_count) return false;

  const corpusDeletedStillLive = corpusRows.filter((row) => row.status === 'deleted' && standingSlugs.has(row.slug));
  if (corpusDeletedStillLive.length !== MEASURED_SCP_WIKI_INVENTORY_INVARIANTS.corpus_deleted_still_live_on_standing_count) return false;

  const nativeNoSnapshotCandidates = nonCorpusStandingRows
    .filter((row) => !row.from_wikidot && !row.source_entity_id && !row.source_site)
    .map((row) => row.slug)
    .sort((a, b) => a.localeCompare(b));
  const measured = [...MEASURED_SCP_WIKI_DECLARED_EXTRA_CANDIDATES];
  return sameStringArray(nativeNoSnapshotCandidates, measured);
}


function normalizeOptionalPin(value) {
  if (value === undefined || value === null || value === '') return null;
  if (typeof value !== 'string') fail('source_pin must be a string or null');
  if (value.trim().length === 0 || /[\x00-\x1f\x7f]/u.test(value)) {
    fail('source_pin must be a non-blank token');
  }
  return value;
}

function normalizeScope(value) {
  const scope = expectString(value, 'scope');
  if (scope !== 'full' && scope !== 'partial') fail("scope must be 'full' or 'partial'");
  return scope;
}

function normalizeCount(value) {
  if (!Number.isInteger(value) || value < 0) {
    fail('inventoried_source_count must be a non-negative integer');
  }
  return value;
}

export function buildMirrorScopeSetDraft(plan, options = {}) {
  const explicitDeclaredExtras = options.declared_extras !== undefined
    ? sortedUnique(expectArray(options.declared_extras, 'declared_extras').map((value, index) => normalizeSlug(value, `declared_extras[${index}]`)))
    : null;
  const explicitConsumedSlugs = options.consumed_slugs !== undefined
    ? sortedUnique(expectArray(options.consumed_slugs, 'consumed_slugs').map((value, index) => normalizeSlug(value, `consumed_slugs[${index}]`)))
    : null;

  let declaredExtras = explicitDeclaredExtras;
  let declaredExtrasSource = 'explicit-operator-input';
  if (declaredExtras === null) {
    if (plan.matches_measured_scp_wiki_6000006_inventory_invariants === true) {
      declaredExtras = [...MEASURED_SCP_WIKI_DECLARED_EXTRA_CANDIDATES];
      declaredExtrasSource = 'measured-scp-wiki-6000006-inventory-invariants';
    } else {
      fail('declared_extras require explicit operator input unless the input matches the measured scp-wiki/site-6000006 inventory invariants');
    }
  }

  const consumedSlugs = explicitConsumedSlugs ?? [];
  const consumedSlugsSource = explicitConsumedSlugs === null ? 'default-empty' : 'explicit-operator-input';

  return {
    payload: {
      site_id: plan.inputs.site_id,
      scope: normalizeScope(options.scope),
      source_pin: normalizeOptionalPin(options.source_pin),
      inventoried_source_count: normalizeCount(options.inventoried_source_count),
      declared_extras: declaredExtras,
      consumed_slugs: consumedSlugs,
    },
    declared_extras_source: declaredExtrasSource,
    consumed_slugs_source: consumedSlugsSource,
    matches_measured_scp_wiki_6000006_inventory_invariants: plan.matches_measured_scp_wiki_6000006_inventory_invariants === true,
  };
}
