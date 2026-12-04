import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';

import {discoverThemePackages, THEME_PACKAGE_KINDS} from '../src/theme-package.mjs';

const root = path.resolve(import.meta.dirname, '..');
const ports = path.join(root, 'ports');
const publication = path.join(root, 'publication');
const packages = discoverThemePackages(ports);
const sha256 = (file) => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const json = (file) => JSON.parse(fs.readFileSync(file, 'utf8'));
const STANDARD_FIXTURE = Object.freeze([
  'Rate',
  'Japanese glyph specimen',
  'TOC',
  'tabs',
  'collapsible',
  'table',
  'blockquote',
  'image block',
  'footnote',
  'code',
]);

test('every maintained legacy package binds the representative runtime fixture to its candidate source', () => {
  const legacy = packages.filter((pkg) => pkg.kind === THEME_PACKAGE_KINDS.LEGACY_EN);
  assert.equal(legacy.length, 34);
  for (const pkg of legacy) {
    const fixtureFile = path.join(pkg.directory, 'preview-fixture.json');
    assert.ok(fs.existsSync(fixtureFile), `${pkg.name}: preview fixture is missing`);
    const fixture = json(fixtureFile);
    assert.deepEqual(fixture.standard_runtime_fixture, STANDARD_FIXTURE, pkg.name);
    assert.match(fixture.source_sha256, /^[0-9a-f]{64}$/u, pkg.name);
    assert.ok(Array.isArray(fixture.omitted_unseeded_includes), pkg.name);
  }
});

test('maintenance source sets are hash-bound, canonical, and fully reviewed', () => {
  const legacy = packages.filter((pkg) => pkg.kind === THEME_PACKAGE_KINDS.LEGACY_EN);
  for (const pkg of legacy) {
    const directory = path.join(pkg.directory, 'maintenance');
    for (const file of ['base.wikidot.txt', 'jp-overrides.css', 'manifest.json', 'final.wikidot.txt']) {
      assert.ok(fs.existsSync(path.join(directory, file)), `${pkg.name}: maintenance/${file} is missing`);
    }
    const manifest = json(path.join(directory, 'manifest.json'));
    assert.equal(manifest.schema_version, 1, pkg.name);
    assert.match(manifest.frozen_candidate_source_sha256, /^[0-9a-f]{64}$/u, pkg.name);
    assert.equal(manifest.base_source_sha256, sha256(path.join(directory, 'base.wikidot.txt')), pkg.name);
    assert.equal(manifest.jp_overrides_sha256, sha256(path.join(directory, 'jp-overrides.css')), pkg.name);
    assert.equal(manifest.final_source_sha256, sha256(path.join(directory, 'final.wikidot.txt')), pkg.name);
    assert.equal(manifest.final_source_inputs.base_sha256, manifest.base_source_sha256, pkg.name);
    assert.equal(manifest.final_source_inputs.jp_overrides_sha256, manifest.jp_overrides_sha256, pkg.name);
    assert.ok(manifest.adaptation_block_count >= 0, pkg.name);
    assert.ok(manifest.canonical_override_rule_count <= manifest.raw_override_rule_count, pkg.name);
    for (const [key, review] of Object.entries(manifest.declaration_reviews ?? {})) {
      assert.notEqual(review.status, 'unresolved', `${pkg.name}:${key}`);
      assert.ok(typeof review.status === 'string' && review.status.length > 0, `${pkg.name}:${key}`);
      assert.ok(typeof review.rationale === 'string' && review.rationale.length > 0, `${pkg.name}:${key}`);
    }
  }
});

test('the foreign port carries strict surface, fixture, asset, acceptance, and publication evidence', () => {
  const foreign = packages.filter((pkg) => pkg.kind === THEME_PACKAGE_KINDS.FOREIGN_PORT);
  assert.deepEqual(foreign.map((pkg) => pkg.name), ['quand-le-soleil-se-couche']);
  const [pkg] = foreign;
  assert.ok(pkg.selectorsFile && fs.readFileSync(pkg.selectorsFile, 'utf8').trim().length > 0);
  const contract = json(pkg.surfaceContractFile);
  assert.equal(contract.schema, 'theme_lab_surface_contract.v1');
  assert.equal(contract.strict, true);
  assert.ok(Array.isArray(contract.custom_selectors));
  assert.ok(Array.isArray(contract.reviewed_exceptions));
  assert.deepEqual(pkg.publicationSourceNames, ['publishable-theme.wikidot.txt']);
  const verdict = json(path.join(pkg.directory, 'acceptance-verdict.json'));
  assert.equal(verdict.ok, true);
  assert.equal(verdict.result.overall_acceptance.port_verdict, 'pass');
  assert.ok(['pass', 'warn'].includes(verdict.result.overall_acceptance.status));
  assert.equal(verdict.result.actionable_issue_count, 0);
  assert.deepEqual(verdict.result.next_actions, []);
  const publishable = fs.readFileSync(path.join(pkg.directory, 'publishable-theme.wikidot.txt'), 'utf8');
  for (const asset of pkg.manifest.assets ?? []) {
    const file = path.join(pkg.directory, 'assets', asset.publish_attachment ?? asset.name);
    assert.ok(fs.existsSync(file), `${pkg.name}: ${asset.name} publication asset is missing`);
    assert.equal(sha256(file), asset.sha256, `${pkg.name}: ${asset.name}`);
    assert.ok(publishable.includes(asset.publish_attachment ?? asset.name), `${pkg.name}: ${asset.name} is not referenced by the publishable source`);
  }
});

test('publication machine data preserves dependency order and attachment preconditions', () => {
  const graphFile = path.join(publication, 'dependency-graph.json');
  const setFile = path.join(publication, 'final-manual-publication-set.json');
  const graph = json(graphFile);
  const set = json(setFile);
  assert.equal(graph.schema, 'theme_lab_publication_dependency_graph.v1');
  assert.equal(set.schema, 'theme_lab_final_manual_publication_set.v1');
  assert.equal(set.decision, 'ready-for-manual-scp-jp-publication');
  assert.equal(set.inventory.total_nodes, graph.nodes.length);
  assert.equal(set.inventory.graph_edges, graph.edges.filter((edge) => edge.relation === 'publish-before').length + graph.edges.filter((edge) => edge.relation !== 'publish-before').length);
  const ids = new Set(graph.nodes.map((node) => node.id));
  const publishBefore = graph.edges.filter((edge) => edge.relation === 'publish-before');
  for (const edge of publishBefore) {
    assert.ok(ids.has(edge.from), `missing edge source ${edge.from}`);
    assert.ok(ids.has(edge.to), `missing edge target ${edge.to}`);
  }
  const outgoing = new Map(publishBefore.map((edge) => [edge.from, []]));
  for (const edge of publishBefore) {
    if (!outgoing.has(edge.from)) outgoing.set(edge.from, []);
    outgoing.get(edge.from).push(edge.to);
  }
  const state = new Map();
  const visit = (id, stack) => {
    assert.notEqual(state.get(id), 'open', `publish-before cycle: ${[...stack, id].join(' -> ')}`);
    if (state.get(id) === 'done') return;
    state.set(id, 'open');
    for (const next of outgoing.get(id) ?? []) visit(next, [...stack, id]);
    state.set(id, 'done');
  };
  for (const id of ids) if (!state.has(id)) visit(id, []);
  for (const node of graph.nodes) {
    if (node.action === 'update' || node.action === 'create') {
      assert.ok(typeof node.publication_source === 'string' && node.publication_source.length > 0, `${node.id}: missing publication source`);
      assert.ok(fs.existsSync(path.join(publication, node.publication_source)), `${node.id}: ${node.publication_source}`);
    }
  }
  const preconditions = set.publication_preconditions.join('\n');
  assert.match(preconditions, /Upload each listed attachment/);
  assert.match(preconditions, /Follow every publish-before edge/);
  assert.match(preconditions, /invalidates acceptance/);
});
