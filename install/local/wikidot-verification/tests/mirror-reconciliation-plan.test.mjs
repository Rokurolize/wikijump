import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  MEASURED_SCP_WIKI_DECLARED_EXTRA_CANDIDATES,
  MEASURED_SCP_WIKI_SITE_ID,
  MEASURED_SCP_WIKI_SOURCE_SITE,
  NO_MUTATION_LABEL,
  buildMirrorReconciliationPlan,
  buildMirrorScopeSetDraft,
} from '../src/mirror-reconciliation-plan.mjs';
import { main, parseArgs } from '../scripts/plan-mirror-reconciliation.mjs';

function baseInput() {
  return {
    site_id: 99,
    source_site: 'scp-example',
    standing_pages: [
      { slug: 'kept-live', from_wikidot: true, deleted: false, source_site: 'scp-example', source_entity_id: '11111111-1111-4111-8111-111111111111', source_fullname: 'kept-live' },
      { slug: 'old-rename', from_wikidot: true, deleted: false, source_site: 'scp-example', source_entity_id: '22222222-2222-4222-8222-222222222222', source_fullname: 'old-rename' },
      { slug: 'occupied-old', from_wikidot: true, deleted: false, source_site: 'scp-example', source_entity_id: '33333333-3333-4333-8333-333333333333', source_fullname: 'occupied-old' },
      { slug: 'new-occupied', from_wikidot: true, deleted: false, source_site: 'scp-example', source_entity_id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa', source_fullname: 'new-occupied' },
      { slug: 'deleted-candidate', from_wikidot: true, deleted: false, source_site: 'scp-example', source_entity_id: '44444444-4444-4444-8444-444444444444', source_fullname: 'deleted-candidate' },
      { slug: 'foreign-row', from_wikidot: true, deleted: false, source_site: 'other-site', source_entity_id: '55555555-5555-4555-8555-555555555555', source_fullname: 'foreign-row' },
      { slug: 'native-extra', from_wikidot: false, deleted: false, source_site: null, source_entity_id: null, source_fullname: null },
      { slug: 'ambiguous-no-entity', from_wikidot: true, deleted: false, source_site: 'scp-example', source_entity_id: null, source_fullname: 'ambiguous-no-entity' },
      { slug: 'deleted-on-corpus', from_wikidot: true, deleted: false, source_site: 'scp-example', source_entity_id: '66666666-6666-4666-8666-666666666666', source_fullname: 'deleted-on-corpus' },
    ],
    corpus_pages: [
      { slug: 'kept-live', entity_id: '11111111-1111-4111-8111-111111111111', status: 'active' },
      { slug: 'new-rename', entity_id: '22222222-2222-4222-8222-222222222222', status: 'active' },
      { slug: 'new-occupied', entity_id: '33333333-3333-4333-8333-333333333333', status: 'active' },
      { slug: 'deleted-on-corpus', entity_id: '66666666-6666-4666-8666-666666666666', status: 'deleted' },
      { slug: 'missing-from-standing', entity_id: '77777777-7777-4777-8777-777777777777', status: 'active' },
    ],
    declared_extras: [],
    consumed_slugs: [],
  };
}

test('classifies every measured bucket deterministically and labels no mutation', () => {
  const plan = buildMirrorReconciliationPlan(baseInput());

  assert.equal(plan.label, NO_MUTATION_LABEL);
  assert.equal(plan.mutation_performed, false);
  assert.equal(plan.measured_exact_inventory_match, false);

  assert.deepEqual(plan.buckets.declared_extra_candidates, [
    {
      slug: 'native-extra',
      from_wikidot: false,
      source_site: null,
      source_entity_id: null,
      source_fullname: null,
      reason: 'native-no-snapshot',
    },
  ]);
  assert.deepEqual(plan.buckets.rename_consumed_candidates, [
    {
      slug: 'occupied-old',
      from_wikidot: true,
      source_site: 'scp-example',
      source_entity_id: '33333333-3333-4333-8333-333333333333',
      source_fullname: 'occupied-old',
      reason: 'rename-target-occupied',
      target_slug: 'new-occupied',
      target_in_corpus: true,
      target_already_on_standing: true,
    },
    {
      slug: 'old-rename',
      from_wikidot: true,
      source_site: 'scp-example',
      source_entity_id: '22222222-2222-4222-8222-222222222222',
      source_fullname: 'old-rename',
      reason: 'rename-candidate',
      target_slug: 'new-rename',
      target_in_corpus: true,
      target_already_on_standing: false,
    },
  ]);
  assert.deepEqual(plan.buckets.scp_wiki_sourced_delete_candidates_needing_entity_proof, [
    {
      slug: 'deleted-candidate',
      from_wikidot: true,
      source_site: 'scp-example',
      source_entity_id: '44444444-4444-4444-8444-444444444444',
      source_fullname: 'deleted-candidate',
      reason: 'source-entity-missing-from-corpus-inventory',
    },
  ]);
  assert.deepEqual(plan.buckets.foreign_sourced_rows_needing_governance_review, [
    {
      slug: 'foreign-row',
      from_wikidot: true,
      source_site: 'other-site',
      source_entity_id: '55555555-5555-4555-8555-555555555555',
      source_fullname: 'foreign-row',
      reason: 'foreign-source-site',
    },
  ]);
  assert.deepEqual(plan.buckets.needs_manual_provenance_review, [
    {
      slug: 'ambiguous-no-entity',
      from_wikidot: true,
      source_site: 'scp-example',
      source_entity_id: null,
      source_fullname: 'ambiguous-no-entity',
      reason: 'scp-wiki-sourced-missing-source-entity-id',
    },
  ]);

  assert.deepEqual(plan.corpus_active_rows_missing_from_standing, [
    { slug: 'missing-from-standing', entity_id: '77777777-7777-4777-8777-777777777777', status: 'active' },
    { slug: 'new-rename', entity_id: '22222222-2222-4222-8222-222222222222', status: 'active' },
  ]);
  assert.deepEqual(plan.corpus_deleted_rows_still_live_on_standing, [
    {
      slug: 'deleted-on-corpus',
      corpus_status: 'deleted',
      source_site: 'scp-example',
      source_entity_id: '66666666-6666-4666-8666-666666666666',
      from_wikidot: true,
    },
  ]);

  assert.deepEqual(plan.summary, {
    non_corpus_standing_row_count: 6,
    declared_extra_candidate_count: 1,
    rename_consumed_candidate_count: 2,
    rename_target_occupied_count: 1,
    scp_wiki_sourced_delete_candidate_count: 1,
    foreign_sourced_governance_review_count: 1,
    needs_manual_provenance_review_count: 1,
    corpus_active_missing_from_standing_count: 2,
    corpus_deleted_still_live_on_standing_count: 1,
    corpus_deleted_missing_from_standing_count: 0,
    corpus_missing_current_missing_from_standing_count: 0,
    corpus_slug_reassigned_conflict_count: 0,
  });
});

test('output is deterministic regardless of input row order', () => {
  const input = baseInput();
  const reversed = {
    ...input,
    standing_pages: [...input.standing_pages].reverse(),
    corpus_pages: [...input.corpus_pages].reverse(),
  };
  const a = buildMirrorReconciliationPlan(input);
  const b = buildMirrorReconciliationPlan(reversed);
  assert.deepEqual(a, b);
});

test('target-occupied rename conflicts are reported and not collapsed into plain renames', () => {
  const plan = buildMirrorReconciliationPlan(baseInput());
  const occupied = plan.buckets.rename_consumed_candidates.find((row) => row.slug === 'occupied-old');
  assert.equal(occupied.reason, 'rename-target-occupied');
  assert.equal(occupied.target_already_on_standing, true);
  assert.equal(occupied.target_slug, 'new-occupied');
});

test('malformed input fails closed', () => {
  assert.throws(() => buildMirrorReconciliationPlan({ ...baseInput(), site_id: 'x' }), /site_id must be an integer/);
  assert.throws(() => buildMirrorReconciliationPlan({ ...baseInput(), source_site: '' }), /source_site must be a non-empty string/);
  assert.throws(() => buildMirrorReconciliationPlan({ ...baseInput(), standing_pages: {} }), /standing export must be an array/);
  assert.throws(() => buildMirrorReconciliationPlan({ ...baseInput(), corpus_pages: {} }), /corpus inventory must be an array/);
  assert.throws(() => buildMirrorReconciliationPlan({
    ...baseInput(),
    standing_pages: [{ slug: 'a', from_wikidot: true, source_site: 'scp-example', source_entity_id: 'not-a-uuid' }],
  }), /source_entity_id must be a UUID/);
  assert.throws(() => buildMirrorReconciliationPlan({
    ...baseInput(),
    corpus_pages: [{ slug: 'a', entity_id: '11111111-1111-4111-8111-111111111111', status: 'mystery' }],
  }), /unsupported status/);
  assert.throws(() => buildMirrorReconciliationPlan({
    ...baseInput(),
    standing_pages: [
      { slug: 'dup', from_wikidot: false, source_site: null, source_entity_id: null },
      { slug: 'dup', from_wikidot: false, source_site: null, source_entity_id: null },
    ],
  }), /duplicate slug dup/);
  assert.throws(() => buildMirrorReconciliationPlan({
    ...baseInput(),
    standing_pages: [
      { slug: 'gone', from_wikidot: true, deleted: true, source_site: 'scp-example', source_entity_id: null },
    ],
  }), /deleted; provide only live standing rows/);
});

test('draft auto-fills 25 declared extras only for the exact measured scp-wiki/site-6000006 inventory', () => {
  const standing_pages = MEASURED_SCP_WIKI_DECLARED_EXTRA_CANDIDATES.map((slug) => ({
    slug,
    from_wikidot: false,
    deleted: false,
    source_site: null,
    source_entity_id: null,
    source_fullname: null,
  }));
  const plan = buildMirrorReconciliationPlan({
    site_id: MEASURED_SCP_WIKI_SITE_ID,
    source_site: MEASURED_SCP_WIKI_SOURCE_SITE,
    standing_pages,
    corpus_pages: [],
  });

  assert.equal(plan.measured_exact_inventory_match, true);
  const draft = buildMirrorScopeSetDraft(plan, {
    scope: 'full',
    source_pin: null,
    inventoried_source_count: 25534,
  });
  assert.deepEqual(draft.payload.declared_extras, [...MEASURED_SCP_WIKI_DECLARED_EXTRA_CANDIDATES]);
  assert.equal(draft.declared_extras_source, 'measured-scp-wiki-6000006-native-no-snapshot-candidates');
  assert.deepEqual(draft.payload.consumed_slugs, []);
  assert.equal(draft.payload.site_id, MEASURED_SCP_WIKI_SITE_ID);
});

test('draft requires explicit declared extras when inventory is not the exact measured scp-wiki/site-6000006 set', () => {
  const plan = buildMirrorReconciliationPlan(baseInput());
  assert.throws(
    () => buildMirrorScopeSetDraft(plan, { scope: 'full', source_pin: null, inventoried_source_count: 1 }),
    /declared_extras require explicit operator input/,
  );

  const explicit = buildMirrorScopeSetDraft(plan, {
    scope: 'partial',
    source_pin: 'pin-1',
    inventoried_source_count: 1,
    declared_extras: ['native-extra'],
    consumed_slugs: [],
  });
  assert.deepEqual(explicit.payload.declared_extras, ['native-extra']);
  assert.equal(explicit.declared_extras_source, 'explicit-operator-input');
  assert.equal(explicit.payload.scope, 'partial');
});

test('CLI emits deterministic no-mutation JSON plan with proposed draft', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mirror-reconcile-plan-'));
  const standingPath = path.join(dir, 'standing.json');
  const corpusPath = path.join(dir, 'corpus.json');
  const outputPath = path.join(dir, 'plan.json');
  const input = baseInput();
  fs.writeFileSync(standingPath, JSON.stringify(input.standing_pages));
  fs.writeFileSync(corpusPath, JSON.stringify(input.corpus_pages));

  const logs = [];
  const originalWrite = process.stdout.write.bind(process.stdout);
  process.stdout.write = (chunk) => { logs.push(String(chunk)); return true; };
  try {
    const code = await main([
      '--standing', standingPath,
      '--corpus', corpusPath,
      '--site-id', '99',
      '--source-site', 'scp-example',
      '--scope', 'full',
      '--inventoried-source-count', '5',
      '--declared-extra', 'native-extra',
      '--output', outputPath,
    ]);
    assert.equal(code, 0);
  } finally {
    process.stdout.write = originalWrite;
  }

  const stdout = logs.join('');
  const fileText = fs.readFileSync(outputPath, 'utf8');
  assert.equal(stdout, fileText);
  const plan = JSON.parse(fileText);
  assert.equal(plan.label, NO_MUTATION_LABEL);
  assert.equal(plan.mutation_performed, false);
  assert.equal(plan.proposed_mirror_scope_set.payload.site_id, 99);
  assert.equal(plan.proposed_mirror_scope_set.payload.scope, 'full');
  assert.equal(plan.proposed_mirror_scope_set.payload.inventoried_source_count, 5);
  assert.deepEqual(plan.proposed_mirror_scope_set.payload.declared_extras, ['native-extra']);
  assert.deepEqual(plan.proposed_mirror_scope_set.payload.consumed_slugs, []);
  assert.equal(plan.proposed_mirror_scope_set.declared_extras_source, 'explicit-operator-input');
});

test('CLI fails closed when required args are missing', () => {
  assert.throws(() => parseArgs([]), /--standing is required/);
  assert.throws(() => parseArgs(['--standing', 's.json']), /--corpus is required/);
  assert.throws(() => parseArgs(['--standing', 's.json', '--corpus', 'c.json']), /--site-id is required/);
  assert.throws(() => parseArgs(['--standing', 's.json', '--corpus', 'c.json', '--site-id', '1']), /--source-site is required/);
  assert.throws(() => parseArgs(['--standing', 's.json', '--corpus', 'c.json', '--site-id', '1', '--source-site', 'scp-wiki']), /--scope is required/);
  assert.throws(() => parseArgs(['--standing', 's.json', '--corpus', 'c.json', '--site-id', '1', '--source-site', 'scp-wiki', '--scope', 'full']), /--inventoried-source-count is required/);
});

test('CLI fails closed for malformed JSON input', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mirror-reconcile-plan-bad-'));
  const standingPath = path.join(dir, 'standing.json');
  const corpusPath = path.join(dir, 'corpus.json');
  fs.writeFileSync(standingPath, '{not json');
  fs.writeFileSync(corpusPath, '[]');

  await assert.rejects(() => main([
    '--standing', standingPath,
    '--corpus', corpusPath,
    '--site-id', '99',
    '--source-site', 'scp-example',
    '--scope', 'full',
    '--inventoried-source-count', '0',
    '--declared-extra', 'x',
  ]), /not valid JSON/);
});
