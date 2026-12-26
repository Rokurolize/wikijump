import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {resolveExistingContainedFile} from './package-path.mjs';

export const DEFAULT_SIGMA9_RUN_CONTRACT = 'ports/current-acceptance/run-contract.json';
export const DEFAULT_SIGMA10_RUN_CONTRACT = 'sigma10-migration/current-campaign/run-contract.json';
const SIGMA9_TASK = /^ports\/current-acceptance\/run-contract-[a-z][a-z0-9-]{2,55}\.json$/u;
const SIGMA10_TASK = /^sigma10-migration\/current-campaign\/run-contract-[a-z][a-z0-9-]{2,55}\.json$/u;

function optionArgument(args, flag) {
  const values = [];
  args.forEach((arg, index) => {
    if (arg === flag) {
      const next = args[index + 1];
      if (!next || next.startsWith('--')) throw new Error(`${flag} needs a path`);
      values.push(next);
    } else if (arg.startsWith(`${flag}=`)) {
      const path = arg.slice(flag.length + 1);
      if (!path) throw new Error(`${flag} needs a path`);
      values.push(path);
    }
  });
  if (values.length > 1) throw new Error(`${flag} may be supplied only once`);
  return values.length ? values[0] : null;
}

export function runContractArgument(args) {
  return optionArgument(args, '--run-contract');
}

export function sigma10RunContractArgument(args) {
  return optionArgument(args, '--sigma10-run-contract');
}

export function resolveRunContractOption(root, value, {generation = 'sigma9'} = {}) {
  const fallback = generation === 'sigma10' ? DEFAULT_SIGMA10_RUN_CONTRACT : DEFAULT_SIGMA9_RUN_CONTRACT;
  if (value === undefined || value === null) return fallback;
  if (typeof value !== 'string' || !value) throw new Error('--run-contract needs a path');
  const resolved = path.resolve(root, value);
  const relative = path.relative(root, resolved).split(path.sep).join('/');
  if (relative.startsWith('..') || path.isAbsolute(relative)) throw new Error('--run-contract must stay inside Theme Lab');
  if (relative === fallback) return fallback;
  if (!(generation === 'sigma10' ? SIGMA10_TASK : SIGMA9_TASK).test(relative))
    throw new Error(`--run-contract must be the shared ${fallback} or a task-owned ${generation === 'sigma10' ? 'sigma10-migration/current-campaign/' : 'ports/current-acceptance/'}run-contract-<run-id>.json`);
  resolveExistingContainedFile(root, relative, 'Task-owned run contract');
  const document = JSON.parse(fs.readFileSync(path.join(root, relative), 'utf8'));
  const schema = generation === 'sigma10' ? 'scp_jp_sigma10_migration_run.v1' : 'scp_jp_interactive_acceptance_run.v1';
  if (document?.schema !== schema) throw new Error(`--run-contract is not a ${schema} document`);
  return relative;
}

export function auditMatchesRunContract(records, contractBytes) {
  const sha = crypto.createHash('sha256').update(contractBytes).digest('hex');
  if (!Array.isArray(records) || records.length === 0) return ['audit has no rows bound to the supplied run contract'];
  const failures = [];
  for (const row of records)
    if (row.run_contract_sha256 !== sha) failures.push(`audit row was not captured against the supplied run contract: ${row.surface}.${row.state}`);
  return failures;
}
