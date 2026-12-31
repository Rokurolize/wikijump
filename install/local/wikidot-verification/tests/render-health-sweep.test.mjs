import assert from 'node:assert/strict';
import {EventEmitter} from 'node:events';
import fs from 'node:fs';
import https from 'node:https';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {main, parseArgs, usage} from '../scripts/render-health-sweep.mjs';

function makeTempRoot(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'render-health-sweep-'));
  t.after(() => fs.rmSync(root, {recursive: true, force: true}));
  return root;
}

function writeManifest(root, rows, name = 'manifest.jsonl') {
  const manifestPath = path.join(root, name);
  const content = rows.map((row) => JSON.stringify(row)).join('\n');
  fs.writeFileSync(manifestPath, `${content}\n`);
  return manifestPath;
}

function captureConsole(t) {
  const logs = [];
  const errors = [];
  const originalLog = console.log;
  const originalError = console.error;
  console.log = (...args) => logs.push(args.map(String).join(' '));
  console.error = (...args) => errors.push(args.map(String).join(' '));
  t.after(() => {
    console.log = originalLog;
    console.error = originalError;
  });
  return {logs, errors};
}

function deliverResponse(onResponse, spec = {}) {
  const response = new EventEmitter();
  response.statusCode = spec.status;
  response.headers = spec.headers ?? {};
  response.resumed = false;
  response.resume = () => {
    response.resumed = true;
  };
  onResponse(response);
  if (spec.body !== undefined) response.emit('data', spec.body);
  response.emit('end');
}

function mockHttps(t, respond) {
  const originalRequest = https.request;
  const requests = [];
  https.request = (options, onResponse) => {
    const request = new EventEmitter();
    const record = {
      options,
      destroyed: false,
      responded: false,
      respond(spec = {}) {
        record.responded = true;
        deliverResponse(onResponse, spec);
      },
    };
    request.destroy = () => {
      record.destroyed = true;
    };
    request.end = () => {
      const action = respond(record, requests.length - 1);
      if (action?.kind === 'timeout') {
        request.emit('timeout');
      } else if (action?.kind === 'error') {
        request.emit('error', action.error);
      } else if (action?.kind !== 'deferred') {
        record.respond(action);
      }
    };
    requests.push(record);
    return request;
  };
  t.after(() => {
    https.request = originalRequest;
  });
  return requests;
}

test('usage lists the sweep command flags', () => {
  const text = usage();
  assert.match(text, /^Usage: render-health-sweep\.mjs/u);
  for (const flag of [
    '--manifest',
    '--host',
    '--output-dir',
    '--run-id',
    '--family',
    '--threshold',
    '--concurrency',
    '--previous',
    '--import-summary',
    '--disposition',
  ]) {
    assert.ok(text.includes(flag), `usage missing ${flag}`);
  }
});

test('parseArgs applies defaults and parses all supported options', () => {
  const defaults = parseArgs(['--manifest', 'm.jsonl', '--host', 'site.test', '--output-dir', 'out']);
  assert.equal(defaults.manifest, 'm.jsonl');
  assert.equal(defaults.host, 'site.test');
  assert.equal(defaults.outputDir, 'out');
  assert.match(defaults.runId, /^v2-\d{4}-\d{2}-\d{2}T/u);
  assert.ok(!defaults.runId.includes(':'));
  assert.ok(!defaults.runId.includes('.'));
  assert.equal(defaults.family, 'EN');
  assert.equal(defaults.threshold, null);
  assert.equal(defaults.concurrency, 8);
  assert.equal(defaults.address, '127.0.0.1');
  assert.equal(defaults.port, 443);
  assert.equal(defaults.previous, null);
  assert.equal(defaults.importSummary, null);
  assert.deepEqual(defaults.dispositions, {});
  assert.equal(defaults.insecureLocalTls, false);

  const parsed = parseArgs([
    '--manifest',
    'pages.jsonl',
    '--host',
    'jp.example.test',
    '--output-dir',
    'artifacts',
    '--run-id',
    'run-7',
    '--family',
    'JP',
    '--threshold',
    '0.85',
    '--concurrency',
    '3',
    '--address',
    '10.2.3.4',
    '--http-port',
    '8443',
    '--previous',
    'prev.json',
    '--insecure-local-tls',
    '--import-summary',
    'summary.json',
    '--disposition',
    'leaked-marker=known-unsupported',
    '--disposition',
    'route-missing=accepted',
  ]);
  assert.deepEqual(parsed, {
    manifest: 'pages.jsonl',
    host: 'jp.example.test',
    outputDir: 'artifacts',
    runId: 'run-7',
    family: 'JP',
    threshold: 0.85,
    concurrency: 3,
    address: '10.2.3.4',
    port: 8443,
    previous: 'prev.json',
    importSummary: 'summary.json',
    dispositions: {
      'leaked-marker': 'known-unsupported',
      'route-missing': 'accepted',
    },
    insecureLocalTls: true,
  });
});

test('parseArgs returns help before required option validation', () => {
  assert.deepEqual(parseArgs(['--help']), {help: true});
  assert.deepEqual(parseArgs(['--manifest', 'm.jsonl', '-h', '--host', 'h']), {help: true});
});

test('parseArgs rejects unknown arguments and missing required options', () => {
  assert.throws(() => parseArgs(['--manifest', 'm', '--unknown']), /Unknown argument: --unknown/u);
  assert.throws(() => parseArgs(['--host', 'h', '--output-dir', 'o']), /--manifest is required/u);
  assert.throws(() => parseArgs(['--manifest', 'm', '--output-dir', 'o']), /--host is required/u);
  assert.throws(() => parseArgs(['--manifest', 'm', '--host', 'h']), /--output-dir is required/u);
});

test('main prints usage and exits zero for --help', async (t) => {
  const {logs, errors} = captureConsole(t);
  const exitCode = await main(['--help']);
  assert.equal(exitCode, 0);
  assert.equal(errors.length, 0);
  assert.equal(logs.length, 1);
  assert.match(logs[0], /^Usage: render-health-sweep\.mjs/u);
});

test('main rejects missing options and unreadable manifests', async (t) => {
  const root = makeTempRoot(t);
  await assert.rejects(() => main([]), /--manifest is required/u);
  await assert.rejects(
    () =>
      main([
        '--manifest',
        path.join(root, 'missing.jsonl'),
        '--host',
        'site.test',
        '--output-dir',
        path.join(root, 'out'),
      ]),
    /ENOENT/u,
  );
});

test('main audits manifest rows, writes verdict and dashboard, and reports aggregate', async (t) => {
  const root = makeTempRoot(t);
  const leakSource = path.join(root, 'leak.wikidot.txt');
  const cleanSource = path.join(root, 'clean.wikidot.txt');
  fs.writeFileSync(leakSource, '[[div class="x"]]\ncontent\n[[/div]]\n');
  fs.writeFileSync(cleanSource, 'Clean page source\n');
  const manifest = writeManifest(root, [
    {fullname: 'scp-leak', source_path: leakSource},
    {fullname: 'scp-clean', sourcePath: cleanSource},
    {fullname: 'scp-404'},
  ]);
  const outputDir = path.join(root, 'nested', 'out');
  const {logs, errors} = captureConsole(t);
  const requests = mockHttps(t, (record) => {
    if (record.options.path === '/scp-leak') {
      return {status: 200, body: '<body><p>[[div class="x"]]</p></body>'};
    }
    if (record.options.path === '/scp-clean') {
      return {status: 200, body: '<body><p>Hello</p></body>'};
    }
    return {status: 404, body: 'missing'};
  });

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'scp-wiki.wikijump.localhost',
    '--output-dir',
    outputDir,
    '--run-id',
    'run-42',
    '--family',
    'JP',
    '--threshold',
    '0.9',
    '--concurrency',
    '1',
  ]);

  assert.equal(exitCode, 1);
  assert.equal(errors.length, 0);
  assert.equal(requests.length, 3);
  for (const request of requests) {
    assert.equal(request.options.host, '127.0.0.1');
    assert.equal(request.options.port, 443);
    assert.equal(request.options.servername, 'scp-wiki.wikijump.localhost');
    assert.deepEqual(request.options.headers, {Host: 'scp-wiki.wikijump.localhost'});
    assert.equal(request.options.rejectUnauthorized, true);
    assert.equal(request.options.timeout, 30000);
  }
  assert.deepEqual(
    requests.map((request) => request.options.path),
    ['/scp-leak', '/scp-clean', '/scp-404'],
  );

  const verdict = JSON.parse(fs.readFileSync(path.join(outputDir, 'verdict.json'), 'utf8'));
  assert.equal(verdict.schema, 'wikijump_local_lab.render_health.v1');
  assert.equal(verdict.run_id, 'run-42');
  assert.equal(verdict.family, 'JP');
  assert.deepEqual(
    verdict.pages.map((page) => page.fixture_id),
    ['JP:scp-404', 'JP:scp-clean', 'JP:scp-leak'],
  );
  for (const page of verdict.pages) {
    assert.ok(!('findings' in page));
    assert.ok(!('needs_review' in page));
  }
  const leaked = verdict.pages.find((page) => page.fixture_id === 'JP:scp-leak');
  assert.equal(leaked.status, 'failed');
  assert.equal(leaked.severity, 'S3');
  assert.deepEqual(leaked.categories, ['leaked-marker']);
  assert.equal(verdict.aggregate.pages_total, 3);
  assert.equal(verdict.aggregate.pages_healthy, 1);
  assert.equal(verdict.aggregate.health_rate, 0.3333);
  assert.deepEqual(verdict.aggregate.category_counts, {
    'leaked-marker': 1,
    'route-missing': 1,
  });

  const dashboard = fs.readFileSync(path.join(outputDir, 'lab-health-dashboard.html'), 'utf8');
  assert.ok(dashboard.includes('Render health — family JP'));
  assert.ok(dashboard.includes('run-42'));
  assert.ok(dashboard.includes('1/3'));
  assert.ok(dashboard.includes('leaked-marker'));
  assert.ok(dashboard.includes('href="verdict.json"'));

  assert.equal(logs.length, 1);
  const summary = JSON.parse(logs[0]);
  assert.equal(summary.run_id, 'run-42');
  assert.equal(summary.exit_code, 1);
  assert.equal(summary.family, 'JP');
  assert.equal(summary.pages_total, 3);
  assert.equal(summary.pages_healthy, 1);
  assert.equal(summary.health_rate, 0.3333);
  assert.deepEqual(summary.category_counts, {
    'leaked-marker': 1,
    'route-missing': 1,
  });
});

test('main reads source_path, sourcePath, and treats missing sources as empty', async (t) => {
  const root = makeTempRoot(t);
  const sourceFile = path.join(root, 'source.txt');
  fs.writeFileSync(sourceFile, 'non-empty source\n');
  const manifest = writeManifest(root, [
    {fullname: 'snake-path', source_path: sourceFile},
    {fullname: 'camel-path', sourcePath: sourceFile},
    {fullname: 'missing-file', source_path: path.join(root, 'absent.txt')},
    {fullname: 'no-source'},
  ]);
  const {logs} = captureConsole(t);
  mockHttps(t, () => ({status: 200, body: '<body>   </body>'}));

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'sources',
  ]);

  assert.equal(exitCode, 0);
  assert.equal(logs.length, 1);
  const verdict = JSON.parse(
    fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'),
  );
  const categoriesByFixture = Object.fromEntries(
    verdict.pages.map((page) => [page.fixture_id, page.categories]),
  );
  assert.deepEqual(categoriesByFixture['EN:snake-path'], ['empty-render']);
  assert.deepEqual(categoriesByFixture['EN:camel-path'], ['empty-render']);
  assert.deepEqual(categoriesByFixture['EN:missing-file'], []);
  assert.deepEqual(categoriesByFixture['EN:no-source'], []);
});

test('main accepts disposition overrides and enforces threshold exit codes', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [{fullname: 'leak', source_path: null}]);
  const {logs} = captureConsole(t);
  mockHttps(t, () => ({status: 200, body: '<body>[[module Rate]]</body>'}));

  const acceptedDir = path.join(root, 'accepted');
  const acceptedCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    acceptedDir,
    '--run-id',
    'accepted',
    '--threshold',
    '0.9',
    '--disposition',
    'leaked-marker=accepted',
  ]);
  assert.equal(acceptedCode, 0);
  const acceptedVerdict = JSON.parse(fs.readFileSync(path.join(acceptedDir, 'verdict.json'), 'utf8'));
  assert.equal(acceptedVerdict.pages[0].status, 'pass-with-warnings');
  assert.equal(acceptedVerdict.pages[0].severity, 'S1');
  assert.equal(acceptedVerdict.aggregate.pages_healthy, 1);
  assert.equal(acceptedVerdict.aggregate.health_rate, 1);
  const acceptedDashboard = fs.readFileSync(
    path.join(acceptedDir, 'lab-health-dashboard.html'),
    'utf8',
  );
  assert.ok(acceptedDashboard.includes('Worst pages (0)'));

  const knownDir = path.join(root, 'known');
  const knownCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    knownDir,
    '--run-id',
    'known',
    '--threshold',
    '0.9',
    '--disposition',
    'leaked-marker=known-unsupported',
  ]);
  assert.equal(knownCode, 1);
  const knownVerdict = JSON.parse(fs.readFileSync(path.join(knownDir, 'verdict.json'), 'utf8'));
  assert.equal(knownVerdict.pages[0].status, 'unsupported-known');
  assert.equal(knownVerdict.pages[0].severity, 'S2');
  assert.equal(knownVerdict.aggregate.pages_healthy, 0);
  assert.equal(knownVerdict.aggregate.health_rate, 0);
  const knownDashboard = fs.readFileSync(path.join(knownDir, 'lab-health-dashboard.html'), 'utf8');
  assert.ok(knownDashboard.includes('Worst pages (1)'));
  assert.ok(knownDashboard.includes('EN:leak'));

  const strictDir = path.join(root, 'strict');
  const strictCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    strictDir,
    '--run-id',
    'strict',
    '--threshold',
    '0.5',
  ]);
  assert.equal(strictCode, 1);
  assert.equal(JSON.parse(logs.at(-1)).exit_code, 1);
});

test('main uses taxonomy review exit code ahead of threshold failure', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [{fullname: 'unknown'}]);
  const {logs} = captureConsole(t);
  mockHttps(t, () => ({status: 302, body: 'redirect body'}));

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'review',
    '--threshold',
    '0.1',
  ]);

  assert.equal(exitCode, 2);
  assert.equal(JSON.parse(logs[0]).exit_code, 2);
  const verdict = JSON.parse(fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'));
  assert.equal(verdict.pages[0].status, 'failed');
  assert.equal(verdict.pages[0].severity, 'S4');
  assert.deepEqual(verdict.pages[0].categories, ['taxonomy-unknown']);
  assert.match(verdict.pages[0].excerpt, /unhandled HTTP status 302/u);
});

test('fetch follows 301, 302, 307, and 308 redirects while updating host and path', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [{fullname: 'redirected'}]);
  const {logs} = captureConsole(t);
  const requests = mockHttps(t, (record) => {
    const requestPath = record.options.path;
    if (requestPath === '/redirected') {
      return {status: 301, headers: {location: 'https://target.example.test/step-b'}, body: 'moved'};
    }
    if (requestPath === '/step-b') {
      return {status: 302, headers: {location: '/step-c?x=1'}, body: ''};
    }
    if (requestPath === '/step-c?x=1') {
      return {status: 307, headers: {location: '/step-d'}, body: ''};
    }
    if (requestPath === '/step-d') {
      return {status: 308, headers: {location: 'https://target.example.test/done?ok=1'}, body: ''};
    }
    return {status: 200, body: '<body><p>ok</p></body>'};
  });

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'source.example.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'redirects',
  ]);

  assert.equal(exitCode, 0);
  assert.deepEqual(
    requests.map((request) => request.options.path),
    ['/redirected', '/step-b', '/step-c?x=1', '/step-d', '/done?ok=1'],
  );
  assert.equal(requests[0].options.servername, 'source.example.test');
  assert.deepEqual(requests[0].options.headers, {Host: 'source.example.test'});
  for (const request of requests.slice(1)) {
    assert.equal(request.options.servername, 'target.example.test');
    assert.deepEqual(request.options.headers, {Host: 'target.example.test'});
    assert.equal(request.options.host, '127.0.0.1');
    assert.equal(request.options.port, 443);
  }
  const verdict = JSON.parse(fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'));
  assert.equal(verdict.pages[0].fixture_id, 'EN:redirected');
  assert.equal(verdict.pages[0].status, 'pass');
  assert.equal(JSON.parse(logs[0]).exit_code, 0);
});

test('fetch stops after too many redirects and reports taxonomy review', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [{fullname: 'loop'}]);
  const {logs} = captureConsole(t);
  const requests = mockHttps(t, () => ({
    status: 302,
    headers: {location: '/loop'},
    body: '',
  }));

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'loop',
    '--threshold',
    '0',
  ]);

  assert.equal(exitCode, 2);
  assert.equal(requests.length, 6);
  assert.ok(requests.every((request) => request.options.path === '/loop'));
  assert.equal(JSON.parse(logs[0]).exit_code, 2);
  const verdict = JSON.parse(fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'));
  assert.deepEqual(verdict.pages[0].categories, ['taxonomy-unknown']);
});

test('fetch resolves timeouts and network errors as runtime failures', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [{fullname: 'slow'}, {fullname: 'broken'}]);
  const {logs} = captureConsole(t);
  const requests = mockHttps(t, (record) => {
    if (record.options.path === '/slow') return {kind: 'timeout'};
    return {kind: 'error', error: new Error('connection refused')};
  });

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'network',
    '--threshold',
    '0.9',
    '--concurrency',
    '1',
  ]);

  assert.equal(exitCode, 1);
  assert.equal(requests.length, 2);
  assert.equal(requests[0].destroyed, true);
  assert.equal(requests[1].destroyed, false);
  const verdict = JSON.parse(fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'));
  for (const page of verdict.pages) {
    assert.equal(page.status, 'failed');
    assert.equal(page.severity, 'S4');
    assert.deepEqual(page.categories, ['local-runtime-error']);
    assert.match(page.excerpt, /network error/u);
  }
  assert.equal(verdict.aggregate.pages_total, 2);
  assert.equal(verdict.aggregate.pages_healthy, 0);
  assert.equal(JSON.parse(logs[0]).exit_code, 1);
});

test('main classifies 404, 500, and missing response status codes', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [
    {fullname: 'missing'},
    {fullname: 'server-error'},
    {fullname: 'no-status'},
  ]);
  captureConsole(t);
  mockHttps(t, (record) => {
    if (record.options.path === '/missing') return {status: 404, body: 'not found'};
    if (record.options.path === '/server-error') return {status: 500, body: 'error'};
    return {body: '<p>no status</p>'};
  });

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'statuses',
    '--threshold',
    '0.9',
  ]);

  assert.equal(exitCode, 1);
  const verdict = JSON.parse(fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'));
  const categoriesByFixture = Object.fromEntries(
    verdict.pages.map((page) => [page.fixture_id, page.categories]),
  );
  assert.deepEqual(categoriesByFixture['EN:missing'], ['route-missing']);
  assert.deepEqual(categoriesByFixture['EN:server-error'], ['local-runtime-error']);
  assert.deepEqual(categoriesByFixture['EN:no-status'], ['local-runtime-error']);
});

test('main encodes page slugs in request paths and honors custom address, port, and TLS flags', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [{fullname: 'page with space'}]);
  captureConsole(t);
  const requests = mockHttps(t, () => ({status: 200, body: '<p>ok</p>'}));

  const localCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.example.test',
    '--output-dir',
    path.join(root, 'local'),
    '--address',
    '127.0.0.1',
    '--http-port',
    '8443',
    '--insecure-local-tls',
  ]);
  assert.equal(localCode, 0);
  assert.equal(requests[0].options.host, '127.0.0.1');
  assert.equal(requests[0].options.port, 8443);
  assert.equal(requests[0].options.path, '/page%20with%20space');
  assert.equal(requests[0].options.servername, 'site.example.test');
  assert.deepEqual(requests[0].options.headers, {Host: 'site.example.test'});
  assert.equal(requests[0].options.rejectUnauthorized, false);

  const remoteCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.example.test',
    '--output-dir',
    path.join(root, 'remote'),
    '--address',
    '192.0.2.10',
    '--http-port',
    '9443',
    '--insecure-local-tls',
  ]);
  assert.equal(remoteCode, 0);
  assert.equal(requests[1].options.host, '192.0.2.10');
  assert.equal(requests[1].options.port, 9443);
  assert.equal(requests[1].options.rejectUnauthorized, true);
});

test('main bounds concurrent page fetches to the configured concurrency', async (t) => {
  const root = makeTempRoot(t);
  const rows = Array.from({length: 5}, (_, index) => ({fullname: `page-${index + 1}`}));
  const manifest = writeManifest(root, rows);
  captureConsole(t);
  const requests = mockHttps(t, () => ({kind: 'deferred'}));
  let maxInFlight = 0;

  const mainPromise = main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'bounded',
    '--concurrency',
    '2',
  ]);

  while (requests.filter((request) => request.responded).length < rows.length) {
    await new Promise((resolve) => setImmediate(resolve));
    const open = requests.filter((request) => !request.responded);
    assert.ok(open.length > 0);
    assert.ok(open.length <= 2, `in-flight requests ${open.length} exceeded concurrency`);
    maxInFlight = Math.max(maxInFlight, open.length);
    open[0].respond({status: 200, body: '<p>ok</p>'});
  }

  const exitCode = await mainPromise;
  assert.equal(exitCode, 0);
  assert.equal(maxInFlight, 2);
  assert.deepEqual(
    requests.map((request) => request.options.path).sort(),
    ['/page-1', '/page-2', '/page-3', '/page-4', '/page-5'],
  );
  const verdict = JSON.parse(fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'));
  assert.equal(verdict.aggregate.pages_total, 5);
  assert.equal(verdict.aggregate.pages_healthy, 5);
});

test('main logs percent progress every 50 completed pages', async (t) => {
  const root = makeTempRoot(t);
  const rows = Array.from({length: 50}, (_, index) => ({fullname: `page-${index}`}));
  const manifest = writeManifest(root, rows);
  const {logs, errors} = captureConsole(t);
  const requests = mockHttps(t, () => ({status: 200, body: '<p>ok</p>'}));

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'progress',
    '--concurrency',
    '8',
  ]);

  assert.equal(exitCode, 0);
  assert.equal(requests.length, 50);
  assert.deepEqual(errors, ['50/50']);
  assert.equal(JSON.parse(logs[0]).pages_total, 50);
  const verdict = JSON.parse(fs.readFileSync(path.join(root, 'out', 'verdict.json'), 'utf8'));
  assert.equal(verdict.pages.length, 50);
  assert.deepEqual(
    verdict.pages.map((page) => page.fixture_id),
    [...verdict.pages.map((page) => page.fixture_id)].sort((a, b) => a.localeCompare(b)),
  );
});

test('main includes previous verdict trend and import summary in dashboard', async (t) => {
  const root = makeTempRoot(t);
  const manifest = writeManifest(root, [{fullname: 'a-good'}, {fullname: 'b-bad'}]);
  const previousPath = path.join(root, 'previous.json');
  const importSummaryPath = path.join(root, 'summary.json');
  fs.writeFileSync(previousPath, JSON.stringify({aggregate: {health_rate: 0.9}}));
  fs.writeFileSync(importSummaryPath, JSON.stringify({imported: 3, total: 4}));
  captureConsole(t);
  mockHttps(t, (record) =>
    record.options.path === '/a-good'
      ? {status: 200, body: '<p>ok</p>'}
      : {status: 404, body: 'missing'},
  );

  const exitCode = await main([
    '--manifest',
    manifest,
    '--host',
    'site.test',
    '--output-dir',
    path.join(root, 'out'),
    '--run-id',
    'dash',
    '--previous',
    previousPath,
    '--import-summary',
    importSummaryPath,
  ]);

  assert.equal(exitCode, 0);
  const dashboard = fs.readFileSync(path.join(root, 'out', 'lab-health-dashboard.html'), 'utf8');
  assert.ok(dashboard.includes('<p>Import: 3/4 (75.0%)</p>'));
  assert.ok(dashboard.includes('trend vs previous: -0.4000'));
  assert.ok(dashboard.includes('Worst pages (1)'));
  assert.ok(dashboard.includes('EN:b-bad'));
});
