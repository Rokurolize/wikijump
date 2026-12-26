#!/usr/bin/env node

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {spawn, spawnSync} from 'node:child_process';
import {fileURLToPath, pathToFileURL} from 'node:url';

import {
  ensurePnpmDependencies,
  resolvePersistentPnpmStoreDir,
} from '../../wikidot-verification/src/pnpm-offline-store.mjs';

const themeLabRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const repoRoot = path.resolve(themeLabRoot, '../../..');
export const framerailRoot = path.join(repoRoot, 'framerail');

export function framerailPlaywrightMissing(root = framerailRoot) {
  return !fs.existsSync(path.join(root, 'node_modules', '@playwright', 'test', 'package.json'));
}

export function collectTestFiles(args, root = themeLabRoot) {
  if (args.length > 0) return args;
  return fs.readdirSync(path.join(root, 'tests'))
    .filter((name) => name.endsWith('.test.mjs'))
    .sort()
    .map((name) => path.join('tests', name));
}

export function ensureFramerailDependencies(root = framerailRoot, run = spawnSync, options = {}) {
  if (!framerailPlaywrightMissing(root)) return false;
  const storeDir = options.storeDir ?? resolvePersistentPnpmStoreDir(options.env ?? process.env);
  process.stderr.write(`theme-lab tests: framerail dependencies missing; installing offline from ${storeDir}\n`);
  const runner =
    run === spawnSync
      ? undefined
      : (command, args, runOptions) => run(command, args, runOptions);
  ensurePnpmDependencies({
    dir: root,
    storeDir,
    env: options.env ?? process.env,
    ...(runner ? {run: runner} : {}),
  });
  if (framerailPlaywrightMissing(root)) {
    throw new Error('framerail dependencies installed but @playwright/test is still unresolvable');
  }
  return true;
}

const SUMMARY_PATTERN = /ℹ tests (\d+)\nℹ suites (\d+)\nℹ pass (\d+)\nℹ fail (\d+)\nℹ cancelled (\d+)\nℹ skipped (\d+)\nℹ todo (\d+)\nℹ duration_ms ([\d.]+)/;

export function extractTestSummary(output) {
  const match = SUMMARY_PATTERN.exec(output);
  if (!match) return null;
  return {
    counts: {
      tests: Number(match[1]),
      suites: Number(match[2]),
      pass: Number(match[3]),
      fail: Number(match[4]),
      cancelled: Number(match[5]),
      skipped: Number(match[6]),
      todo: Number(match[7]),
    },
    durationMs: Number(match[8]),
    index: match.index,
    length: match[0].length,
  };
}

export function stripTestSummary(output, summary) {
  return output.slice(0, summary.index) + output.slice(summary.index + summary.length);
}

export function splitFailingSection(output) {
  const marker = '\n✖ failing tests:\n';
  const index = output.indexOf(marker);
  if (index === -1) return {body: output, failing: ''};
  return {body: output.slice(0, index + 1), failing: output.slice(index + 1)};
}

const EMPTY_COUNTS = Object.freeze({tests: 0, suites: 0, pass: 0, fail: 0, cancelled: 0, skipped: 0, todo: 0});

export function assessFileResults(results) {
  const totals = {...EMPTY_COUNTS};
  const problems = [];
  for (const result of results) {
    if (result.summary) {
      for (const key of Object.keys(EMPTY_COUNTS)) totals[key] += result.summary.counts[key];
    }
    if (result.signal) {
      problems.push({file: result.file, reason: `killed by signal ${result.signal}`});
    } else if (result.status !== 0) {
      const detail = result.summary && result.summary.counts.fail > 0 ? `, ${result.summary.counts.fail} failing test(s) reported` : '';
      problems.push({file: result.file, reason: `exited ${result.status}${detail}`});
    } else if (!result.summary) {
      problems.push({file: result.file, reason: 'no test summary in its output; its results cannot be verified'});
    } else if (result.summary.counts.fail > 0) {
      problems.push({file: result.file, reason: `reported ${result.summary.counts.fail} failing test(s) but exited 0`});
    }
  }
  return {totals, problems};
}

function runOneFile(file, {root, tmpDir, index, spawnImpl}) {
  const stdoutPath = path.join(tmpDir, `${index}.stdout`);
  const stderrPath = path.join(tmpDir, `${index}.stderr`);
  const stdoutFd = fs.openSync(stdoutPath, 'w');
  const stderrFd = fs.openSync(stderrPath, 'w');
  return new Promise((resolve, reject) => {
    const child = spawnImpl(
      process.execPath,
      ['--test', '--test-isolation=none', '--test-timeout=240000', '--test-force-exit', file],
      {cwd: root, env: process.env, stdio: ['ignore', stdoutFd, stderrFd]},
    );
    child.on('error', reject);
    child.on('close', (status, signal) => {
      fs.closeSync(stdoutFd);
      fs.closeSync(stderrFd);
      resolve({
        file,
        status,
        signal,
        stdout: fs.readFileSync(stdoutPath, 'utf8'),
        stderr: fs.readFileSync(stderrPath, 'utf8'),
      });
    });
  });
}

export async function runSuite(files, {
  root = themeLabRoot,
  concurrency = 4,
  spawnImpl = spawn,
  out = process.stdout,
  err = process.stderr,
} = {}) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'theme-lab-run-tests-'));
  const started = Date.now();
  try {
    const results = new Array(files.length);
    const failingSections = new Array(files.length).fill('');
    let cursor = 0;
    const worker = async () => {
      while (cursor < files.length) {
        const index = cursor;
        cursor += 1;
        const raw = await runOneFile(files[index], {root, tmpDir, index, spawnImpl});
        const summary = extractTestSummary(raw.stdout);
        results[index] = {file: raw.file, status: raw.status, signal: raw.signal, summary};
        const stripped = summary ? stripTestSummary(raw.stdout, summary) : raw.stdout;
        const {body, failing} = splitFailingSection(stripped);
        failingSections[index] = failing;
        out.write(body);
        if (raw.stderr) err.write(raw.stderr);
      }
    };
    await Promise.all(Array.from({length: Math.min(concurrency, files.length)}, () => worker()));
    const {totals, problems} = assessFileResults(results);
    out.write(
      `ℹ tests ${totals.tests}\n` +
      `ℹ suites ${totals.suites}\n` +
      `ℹ pass ${totals.pass}\n` +
      `ℹ fail ${totals.fail}\n` +
      `ℹ cancelled ${totals.cancelled}\n` +
      `ℹ skipped ${totals.skipped}\n` +
      `ℹ todo ${totals.todo}\n` +
      `ℹ duration_ms ${Date.now() - started}\n`,
    );
    for (const section of failingSections) if (section) out.write(`\n${section}`);
    if (problems.length > 0) {
      err.write(`theme-lab tests: ${problems.length} file(s) failed or could not be verified:\n`);
      for (const problem of problems) err.write(`theme-lab tests: ${problem.file}: ${problem.reason}\n`);
      return 1;
    }
    err.write(`theme-lab tests: verified per-file test counts for ${files.length} files: ${totals.tests} tests\n`);
    return 0;
  } finally {
    fs.rmSync(tmpDir, {recursive: true, force: true});
  }
}

export async function main(argv = process.argv.slice(2)) {
  ensureFramerailDependencies();
  const files = collectTestFiles(argv);
  const rawConcurrency = process.env.THEME_LAB_TEST_CONCURRENCY ?? '4';
  const concurrency = Number(rawConcurrency);
  if (!Number.isInteger(concurrency) || concurrency < 1) {
    throw new Error(`THEME_LAB_TEST_CONCURRENCY must be a positive integer, got ${JSON.stringify(rawConcurrency)}`);
  }
  process.exitCode = await runSuite(files, {concurrency});
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    console.error(error?.stack ?? error?.message ?? String(error));
    process.exitCode = 1;
  });
}
