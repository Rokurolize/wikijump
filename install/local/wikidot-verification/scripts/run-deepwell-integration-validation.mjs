#!/usr/bin/env node

import {spawn} from "node:child_process";
import {mkdir, writeFile} from "node:fs/promises";
import {dirname, join} from "node:path";
import process from "node:process";
import {fileURLToPath} from "node:url";

import {runCliIfMain} from "../src/cli-entry.mjs";
import {
  REPOSITORY_ROOT,
  SEED_CAPTURE_ENV,
  compiledSeedBinary,
  deepwellNextestPartition,
  deepwellTestShards,
  deepwellTestThreads,
  prepareShardSeedCapture,
  prepareSingleSeedCapture,
  runValidationCommand,
  withProvisionedDeepwellStack,
} from "../src/deepwell-integration-stack.mjs";
import {
  buildNextestExactFilterset,
  parseNextestSummary,
  planTimeoutOnlyRetry,
} from "../src/nextest-shard-summary.mjs";

function withPreflightProfile(cargoTestArgs) {
  const hasProfile = cargoTestArgs.some(
    (arg) => arg === "-P" || arg === "--profile" || arg.startsWith("--profile="),
  );
  return hasProfile ? cargoTestArgs : ["--profile", "preflight", ...cargoTestArgs];
}

function deepwellTestCompileArgs(cargoTestArgs) {
  return cargoTestArgs.includes("--no-run") ? cargoTestArgs : [...cargoTestArgs, "--no-run"];
}

function runChildScript(script, argv, env) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [script, ...argv], {env, stdio: ["ignore", "pipe", "pipe"]});
    let output = "";
    for (const [stream, sink] of [[child.stdout, process.stdout], [child.stderr, process.stderr]]) {
      stream.setEncoding("utf8");
      stream.on("data", (chunk) => {
        output += chunk;
        sink.write(chunk);
      });
    }
    child.on("error", reject);
    child.on("close", (code, signal) => resolve({code, signal, output}));
  });
}

async function writeCompletionVerdict(verdict, env = process.env) {
  const path = env.WIKIJUMP_DEEPWELL_COMPLETION_FILE?.trim();
  if (!path) return;
  try {
    await mkdir(dirname(path), {recursive: true});
    await writeFile(path, `${JSON.stringify(verdict, null, 2)}\n`, "utf8");
  } catch (error) {
    console.error(`Failed to write the Deepwell integration completion verdict to ${path}: ${error?.message ?? error}`);
  }
}

function classifyShards(results) {
  return results.map(({shard, code, signal, output}) => ({
    shard,
    code,
    signal,
    summary: parseNextestSummary(output),
  }));
}

function missingSummaryShards(classified) {
  return classified
    .filter(({signal, summary}) => Boolean(signal) || summary === null)
    .map(({shard}) => shard)
    .join(", ");
}

export async function runShards(shards, argv, seedBinary, deps = {}) {
  const script = fileURLToPath(import.meta.url);
  const env = deps.env ?? process.env;
  const prepareCapture = deps.prepareCapture ?? ((captureEnv, options) => prepareShardSeedCapture(captureEnv, options));
  const writeVerdict = deps.writeVerdict ?? ((verdict) => writeCompletionVerdict(verdict, env));
  const runRetry = deps.runRetry ?? ((scriptPath, retryArgv, retryEnv) => runChildScript(scriptPath, retryArgv, retryEnv));
  let verdictRecorded = false;
  const recordVerdict = async (verdict) => {
    if (verdictRecorded) return;
    verdictRecorded = true;
    await writeVerdict(verdict);
  };
  let capture;
  try {
    capture = await prepareCapture(env, {seedBinary});
  } catch (error) {
    await recordVerdict({completed: false, shards: [], reason: "seed-capture-failed"});
    throw error;
  }
  const spawnShard = deps.spawnShard ?? ((index, shardCount, shardArgv, shardEnv) => new Promise((resolve, reject) => {
    const label = `[shard ${index + 1}/${shardCount}] `;
    const child = spawn(process.execPath, [script, ...shardArgv], {env: shardEnv, stdio: ["ignore", "pipe", "pipe"]});
    let output = "";
    for (const [stream, sink] of [[child.stdout, process.stdout], [child.stderr, process.stderr]]) {
      let pending = "";
      stream.setEncoding("utf8");
      stream.on("data", (chunk) => {
        output += chunk;
        const lines = (pending + chunk).split("\n");
        pending = lines.pop();
        for (const line of lines) sink.write(`${label}${line}\n`);
      });
      stream.on("end", () => { if (pending) sink.write(`${label}${pending}\n`); });
    }
    child.on("error", reject);
    child.on("exit", (code, signal) => resolve({shard: index + 1, code, signal, output}));
  }));
  try {
    const results = await Promise.all(Array.from({length: shards}, (_, index) => {
      const shardEnv = {...env, WIKIJUMP_DEEPWELL_NEXTEST_PARTITION: `hash:${index + 1}/${shards}`};
      delete shardEnv.WIKIJUMP_DEEPWELL_TEST_SHARDS;
      delete shardEnv.WIKIJUMP_DEEPWELL_NEXTEST_FILTERSET;
      if (capture.directory) shardEnv[SEED_CAPTURE_ENV] = capture.directory;
      else delete shardEnv[SEED_CAPTURE_ENV];
      return spawnShard(index, shards, argv, shardEnv);
    }));
    const classified = classifyShards(results);
    const allShardsReported = classified.every(({signal, summary}) => !signal && summary !== null);
    const failed = results.filter(({code, signal}) => code !== 0 || Boolean(signal));
    if (failed.length === 0) {
      await recordVerdict({
        completed: allShardsReported,
        shards: classified,
        reason: allShardsReported ? "all-shards-reported" : "shard-missing-final-summary",
      });
      if (!allShardsReported) {
        throw new Error(
          `Deepwell test shards exited without a final nextest summary: ${missingSummaryShards(classified)}`,
        );
      }
      return;
    }

    if (env.WIKIJUMP_DEEPWELL_TIMEOUT_RETRY !== "0") {
      const plan = planTimeoutOnlyRetry(
        results.map(({shard, code, signal, output}) => ({shard, code, signal, text: output})),
      );
      if (plan.shouldRetry) {
        const filterset = buildNextestExactFilterset(plan.retryTargets);
        const summary = plan.retryTargets.map((target) => `${target.binaryId} ${target.testName}`).join(", ");
        console.error(
          `Deepwell shards failed only due to ${plan.retryTargets.length} TIMEOUT(s); running one unloaded retry (--profile preflight --test-threads 1): ${summary}`,
        );
        const retryEnv = {
          ...env,
          WIKIJUMP_DEEPWELL_TEST_THREADS: "1",
          WIKIJUMP_DEEPWELL_NEXTEST_FILTERSET: filterset,
        };
        delete retryEnv.WIKIJUMP_DEEPWELL_TEST_SHARDS;
        delete retryEnv.WIKIJUMP_DEEPWELL_NEXTEST_PARTITION;
        if (capture.directory) retryEnv[SEED_CAPTURE_ENV] = capture.directory;
        else delete retryEnv[SEED_CAPTURE_ENV];
        const retryResult = await runRetry(script, argv, retryEnv);
        const retryReported = !retryResult.signal && parseNextestSummary(retryResult.output) !== null;
        await recordVerdict({
          completed: retryReported && allShardsReported,
          shards: classified,
          reason: !allShardsReported
            ? "shard-missing-final-summary"
            : retryReported
              ? "timeout-retry-reported"
              : "timeout-retry-not-reported",
        });
        if (retryResult.code === 0 && !retryResult.signal) {
          if (!retryReported || !allShardsReported) {
            const detail = !allShardsReported
              ? `shards missing final nextest summary: ${missingSummaryShards(classified)}`
              : "timeout-only retry exited without a final nextest summary";
            throw new Error(`Deepwell unloaded timeout-only retry did not report completion (${detail})`);
          }
          console.error("Deepwell unloaded timeout-only retry passed.");
          return;
        }
        throw new Error(
          `Deepwell unloaded timeout-only retry failed (${retryResult.signal ?? retryResult.code}) for: ${summary}`,
        );
      }
    }

    await recordVerdict({
      completed: allShardsReported,
      shards: classified,
      reason: allShardsReported ? "shards-failed-after-reporting" : "shard-died-mid-flight",
    });
    throw new Error(`Deepwell test shards failed: ${failed.map(({shard, code, signal}) => `${shard} (${signal ?? code})`).join(", ")}`);
  } catch (error) {
    await recordVerdict({completed: false, shards: [], reason: "shard-run-aborted"});
    throw error;
  } finally {
    await capture.dispose();
  }
}

export function runStreamingCommand(commandName, args, env, {cwd = REPOSITORY_ROOT} = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(commandName, args, {cwd, env, stdio: ["ignore", "pipe", "pipe"]});
    let output = "";
    for (const [stream, sink] of [[child.stdout, process.stdout], [child.stderr, process.stderr]]) {
      stream.setEncoding("utf8");
      stream.on("data", (chunk) => {
        output += chunk;
        sink.write(chunk);
      });
    }
    child.on("error", reject);
    child.on("close", (code, signal) => resolve({code, signal, output}));
  });
}

export async function runPartitionWithTimeoutRetry({
  cargo,
  args,
  retryBaseArgs,
  env,
  partition,
  filterset,
  harnessArgs,
  runCommand = runStreamingCommand,
  cwd = REPOSITORY_ROOT,
}) {
  const first = await runCommand(cargo, args, env, {cwd});
  if (first.code === 0 && !first.signal) {
    return;
  }
  const canRetry = Boolean(partition) && !filterset && env.WIKIJUMP_DEEPWELL_TIMEOUT_RETRY !== "0";
  if (canRetry) {
    const plan = planTimeoutOnlyRetry([{shard: 1, code: first.code, signal: first.signal, text: first.output}]);
    if (plan.shouldRetry) {
      const retryFilterset = buildNextestExactFilterset(plan.retryTargets);
      const summary = plan.retryTargets.map((target) => `${target.binaryId} ${target.testName}`).join(", ");
      console.error(
        `Deepwell partition ${partition} failed only due to ${plan.retryTargets.length} TIMEOUT(s); running one unloaded retry (--profile preflight --test-threads 1): ${summary}`,
      );
      const retryReportArgs = [];
      if (env.WIKIJUMP_DEEPWELL_JUNIT_DIR) {
        const retryConfig = join(env.WIKIJUMP_DEEPWELL_JUNIT_DIR, "integration-retry.toml");
        await writeFile(retryConfig, `[profile.preflight.junit]\npath = "integration-retry.xml"\n`);
        retryReportArgs.push("--tool-config-file", `wikijump:${retryConfig}`);
      }
      const retry = await runCommand(cargo, [
        ...retryBaseArgs,
        ...retryReportArgs,
        "--no-tests", "fail", "-E", retryFilterset,
        "--test-threads", "1",
        ...(harnessArgs.length ? ["--", ...harnessArgs] : []),
      ], env, {cwd});
      if (retry.code === 0 && !retry.signal) {
        if (parseNextestSummary(retry.output) === null) {
          throw new Error("Deepwell partition timeout-only retry exited without a final nextest summary");
        }
        console.error("Deepwell partition timeout-only retry passed.");
        return;
      }
      throw new Error(
        `Deepwell partition timeout-only retry failed (${retry.signal ?? retry.code}) for: ${summary}`,
      );
    }
  }
  throw new Error(`${cargo} failed with ${first.signal ? `signal ${first.signal}` : `status ${first.code}`}`);
}

async function run() {
  if (process.argv.slice(2).some((argument) => argument === "--help" || argument === "-h")) {
    process.stdout.write(
      [
        "Usage: run-deepwell-integration-validation.mjs [cargo-test-args...] [-- harness-args...]",
        "",
        "Runs Deepwell tests against a task-owned PostgreSQL/Valkey/MinIO stack.",
        "Arguments before -- are forwarded to `cargo test`; arguments after -- are forwarded",
        "to the Rust test harness after the runner's bounded `--test-threads` argument.",
        "Set WIKIJUMP_DEEPWELL_TEST_THREADS=1..16 to select task-owned integration-test concurrency.",
        "Set WIKIJUMP_DEEPWELL_NEXTEST_PARTITION=hash:I/N to run one independently provisioned",
        "nextest shard; each shard still defaults to one active test so task-owned state is isolated.",
        "Single runs prepare a keyed seed capture and restore it into the task-owned stack; sharded runs prepare",
        "one capture and restore it into every shard. WIKIJUMP_DEEPWELL_SEED_CAPTURE=off runs migrations and the",
        "seeder in each stack instead. Captures persist under WIKIJUMP_DEEPWELL_SEED_CAPTURE_ROOT=<dir>, which",
        "defaults to the user's cache directory.",
        "Set WIKIJUMP_DEEPWELL_TEST_SHARDS=N to run N such shards side by side.",
        "When sharded nextest runs fail solely due to TIMEOUT tests, one unloaded single-stack retry is run automatically",
        "unless WIKIJUMP_DEEPWELL_TIMEOUT_RETRY=0 is set.",
        "",
      ].join("\n"),
    );
    return;
  }

  const filterset = process.env.WIKIJUMP_DEEPWELL_NEXTEST_FILTERSET?.trim() || "";
  const shards = deepwellTestShards(process.env);
  const separator = process.argv.indexOf("--", 2);
  const cargoTestArgs = process.argv.slice(2, separator === -1 ? undefined : separator);
  const harnessArgs = separator === -1 ? [] : process.argv.slice(separator + 1);
  const coordinatedPartition = deepwellNextestPartition(process.env);
  const configuredCapture = process.env[SEED_CAPTURE_ENV]?.trim();
  const fanOut = shards > 1 && !coordinatedPartition && !filterset;
  const filteredCapture = filterset && !coordinatedPartition && !configuredCapture && cargoTestArgs.length === 0;
  let seedBinary;
  if (fanOut || filteredCapture) {
    const cargo = process.env.WIKIJUMP_OFFLINE_CARGO?.trim() || "cargo";
    const reportArtifacts = cargoTestArgs.length === 0;
    const {stdout} = await runValidationCommand(cargo, [
      "test", "--offline", "--locked",
      "--manifest-path", "deepwell/Cargo.toml", "--workspace",
      ...(reportArtifacts ? ["--message-format=json-render-diagnostics"] : []),
      ...deepwellTestCompileArgs(cargoTestArgs),
    ], {captureStdout: reportArtifacts, env: {...process.env, CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS?.trim() || "1"}});
    seedBinary = compiledSeedBinary(stdout);
    if (fanOut) {
      await runShards(shards, process.argv.slice(2), seedBinary);
      return;
    }
  }

  const capture = coordinatedPartition
    ? {directory: !configuredCapture || configuredCapture === "off" ? null : configuredCapture, dispose: async () => {}}
    : await prepareSingleSeedCapture(process.env, {seedBinary});
  try {
    await withProvisionedDeepwellStack(async ({env, cargo}) => {
      const partition = deepwellNextestPartition(env);
      if (partition || filterset) {
        const reportArgs = [];
        if (env.WIKIJUMP_DEEPWELL_JUNIT_DIR) {
          const label = partition ? partition.replace(/[:/]/gu, "-") : "retry";
          const config = join(env.WIKIJUMP_DEEPWELL_JUNIT_DIR, `integration-${label}.toml`);
          await writeFile(config, `[profile.preflight.junit]\npath = "integration-${label}.xml"\n`);
          reportArgs.push("--tool-config-file", `wikijump:${config}`);
        }
        const retryBaseArgs = [
          "nextest", "run", "--offline", "--locked",
          "--manifest-path", "deepwell/Cargo.toml", "--workspace",
          ...withPreflightProfile(cargoTestArgs),
        ];
        const nextestArgs = [
          ...retryBaseArgs,
          ...reportArgs,
          ...(partition ? ["--partition", partition] : []),
          ...(filterset ? ["--no-tests", "fail", "-E", filterset] : []),
          "--test-threads", deepwellTestThreads(env),
          ...(harnessArgs.length ? ["--", ...harnessArgs] : []),
        ];
        await runPartitionWithTimeoutRetry({
          cargo,
          args: nextestArgs,
          retryBaseArgs,
          env,
          partition,
          filterset,
          harnessArgs,
        });
      } else {
        await runValidationCommand(cargo, [
          "test", "--offline", "--locked",
          "--manifest-path", "deepwell/Cargo.toml", "--workspace", ...cargoTestArgs,
          "--", "--test-threads", deepwellTestThreads(env), ...harnessArgs,
        ], {env});
      }
    }, {seedCapture: capture.directory});
  } finally {
    await capture.dispose();
  }
}

await runCliIfMain(import.meta.url, run);
