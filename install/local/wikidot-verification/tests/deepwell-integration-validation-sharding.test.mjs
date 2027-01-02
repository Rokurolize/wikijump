import assert from "node:assert/strict";
import {mkdtempSync, readFileSync, rmSync} from "node:fs";
import {tmpdir} from "node:os";
import path from "node:path";
import test from "node:test";
import {fileURLToPath} from "node:url";

import {
  runPartitionWithTimeoutRetry,
  runShards,
  runStreamingCommand,
} from "../scripts/run-deepwell-integration-validation.mjs";

const repositoryRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../../..");
const shardedScriptPath = path.join(
  repositoryRoot,
  "install/local/wikidot-verification/scripts/run-deepwell-integration-validation-sharded.mjs",
);
const source = readFileSync(
  path.join(repositoryRoot, "install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs"),
  "utf8",
);
const shardedSource = readFileSync(shardedScriptPath, "utf8");

function makeCapture() {
  return {
    directory: null,
    disposed: false,
    async dispose() {
      this.disposed = true;
    },
  };
}

test("sharded Deepwell validation compiles test artifacts once before fan-out", () => {
  assert.match(source, /"test", "--offline", "--locked",[\s\S]*--manifest-path", "deepwell\/Cargo.toml", "--workspace",[\s\S]*deepwellTestCompileArgs\(cargoTestArgs\)/u);
  assert.equal((source.match(/"--workspace"/gu) ?? []).length, 3);
  const compileIndex = source.indexOf("deepwellTestCompileArgs(cargoTestArgs)");
  const fanoutIndex = source.indexOf("await runShards(shards");
  assert.ok(compileIndex >= 0, "single compile step is present");
  assert.ok(fanoutIndex > compileIndex, "shard fan-out follows the single compile step");
});

test("the shard pre-compile never passes the nextest profile to cargo test", () => {
  const compileArgs = source.match(/function deepwellTestCompileArgs[\s\S]*?\n\}/u)?.[0] ?? "";
  assert.ok(compileArgs.length > 0, "deepwellTestCompileArgs is present");
  assert.doesNotMatch(compileArgs, /withPreflightProfile|--profile/u);
});

test("runShards resolves cleanly when every shard exits 0 with a nextest summary", async () => {
  const verdicts = [];
  const capture = makeCapture();
  await runShards(2, [], null, {
    env: {},
    prepareCapture: async () => capture,
    writeVerdict: async (verdict) => {
      verdicts.push(verdict);
    },
    spawnShard: async (index) => ({
      shard: index + 1,
      code: 0,
      signal: null,
      output: "     Summary [  1.234s] 5 tests run: 5 passed\n",
    }),
  });
  assert.equal(capture.disposed, true);
  assert.equal(verdicts.length, 1);
  assert.equal(verdicts[0].completed, true);
  assert.equal(verdicts[0].reason, "all-shards-reported");
});

test("runShards rejects when a shard exits 0 without a final nextest summary", async () => {
  const verdicts = [];
  const capture = makeCapture();
  await assert.rejects(
    runShards(2, [], null, {
      env: {},
      prepareCapture: async () => capture,
      writeVerdict: async (verdict) => {
        verdicts.push(verdict);
      },
      spawnShard: async (index) => ({
        shard: index + 1,
        code: 0,
        signal: null,
        output: index === 0
          ? "     Summary [  1.234s] 5 tests run: 5 passed\n"
          : "disk space below floor; aborting without running tests\n",
      }),
    }),
    /exited without a final nextest summary: 2/u,
  );
  assert.equal(capture.disposed, true);
  assert.equal(verdicts.length, 1);
  assert.equal(verdicts[0].completed, false);
  assert.equal(verdicts[0].reason, "shard-missing-final-summary");
});

test("runShards rejects when a timeout-only retry exits 0 without a final nextest summary", async () => {
  const verdicts = [];
  const capture = makeCapture();
  await assert.rejects(
    runShards(2, [], null, {
      env: {},
      prepareCapture: async () => capture,
      writeVerdict: async (verdict) => {
        verdicts.push(verdict);
      },
      spawnShard: async (index) => index === 0
        ? {
            shard: 1,
            code: 0,
            signal: null,
            output: "     Summary [  1.000s] 4 tests run: 4 passed\n",
          }
        : {
            shard: 2,
            code: 100,
            signal: null,
            output: [
              "     TIMEOUT [ 15.001s] deepwell::page slow_case",
              "     Summary [ 15.002s] 1 test run: 0 passed, 1 timed out",
            ].join("\n"),
          },
      runRetry: async () => ({
        code: 0,
        signal: null,
        output: "exited before nextest summary\n",
      }),
    }),
    /timeout-only retry exited without a final nextest summary/u,
  );
  assert.equal(capture.disposed, true);
  assert.equal(verdicts.length, 1);
  assert.equal(verdicts[0].completed, false);
  assert.equal(verdicts[0].reason, "timeout-retry-not-reported");
});

test("runShards rejects when a timeout-only retry passes but another shard exited 0 without a summary", async () => {
  const verdicts = [];
  const capture = makeCapture();
  await assert.rejects(
    runShards(2, [], null, {
      env: {},
      prepareCapture: async () => capture,
      writeVerdict: async (verdict) => {
        verdicts.push(verdict);
      },
      spawnShard: async (index) => index === 0
        ? {
            shard: 1,
            code: 0,
            signal: null,
            output: "no summary here\n",
          }
        : {
            shard: 2,
            code: 100,
            signal: null,
            output: [
              "     TIMEOUT [ 15.001s] deepwell::page slow_case",
              "     Summary [ 15.002s] 1 test run: 0 passed, 1 timed out",
            ].join("\n"),
          },
      runRetry: async () => ({
        code: 0,
        signal: null,
        output: "     Summary [  1.000s] 1 test run: 1 passed\n",
      }),
    }),
    /shards missing final nextest summary: 1/u,
  );
  assert.equal(capture.disposed, true);
  assert.equal(verdicts.length, 1);
  assert.equal(verdicts[0].completed, false);
  assert.equal(verdicts[0].reason, "shard-missing-final-summary");
});

test("runShards resolves when a timeout-only retry reports a passing nextest summary and all shards reported", async () => {
  const verdicts = [];
  const capture = makeCapture();
  await runShards(2, [], null, {
    env: {},
    prepareCapture: async () => capture,
    writeVerdict: async (verdict) => {
      verdicts.push(verdict);
    },
    spawnShard: async (index) => index === 0
      ? {
          shard: 1,
          code: 0,
          signal: null,
          output: "     Summary [  1.000s] 4 tests run: 4 passed\n",
        }
      : {
          shard: 2,
          code: 100,
          signal: null,
          output: [
            "     TIMEOUT [ 15.001s] deepwell::page slow_case",
            "     Summary [ 15.002s] 1 test run: 0 passed, 1 timed out",
          ].join("\n"),
        },
    runRetry: async () => ({
      code: 0,
      signal: null,
      output: "     Summary [  1.000s] 1 test run: 1 passed\n",
    }),
  });
  assert.equal(capture.disposed, true);
  assert.equal(verdicts.length, 1);
  assert.equal(verdicts[0].completed, true);
  assert.equal(verdicts[0].reason, "timeout-retry-reported");
});

test("sharded wrapper refuses timeout-only retry masking a shard missing its final summary", () => {
  assert.match(
    shardedSource,
    /const allShardsReported = !failedShardLogs\.some\([\s\S]*?evaluation\.missingSuccessfulSummary[\s\S]*?\);[\s\S]*?if \(failed && allShardsReported &&/u,
  );
});

test("runPartitionWithTimeoutRetry retries timeout-only failures once with test-threads 1", async () => {
  const junitDir = mkdtempSync(path.join(tmpdir(), "wj-retry-junit-"));
  const calls = [];
  try {
    await runPartitionWithTimeoutRetry({
      cargo: "cargo",
      args: ["nextest", "--partition", "hash:2/4"],
      retryBaseArgs: ["nextest", "run"],
      env: {WIKIJUMP_DEEPWELL_JUNIT_DIR: junitDir},
      partition: "hash:2/4",
      filterset: "",
      harnessArgs: [],
      runCommand: async (_cmd, args) => {
        calls.push(args);
        if (calls.length === 1) {
          return {
            code: 100,
            signal: null,
            output: [
              "     TIMEOUT [ 15.001s] deepwell::page slow_case",
              "     Summary [ 15.002s] 1 test run: 0 passed, 1 timed out",
            ].join("\n"),
          };
        }
        return {code: 0, signal: null, output: "     Summary [  1.000s] 1 test run: 1 passed\n"};
      },
    });
    assert.equal(calls.length, 2);
    assert.ok(calls[1].includes("--test-threads"));
    assert.ok(calls[1].includes("1"));
    assert.match(readFileSync(path.join(junitDir, "integration-retry.toml"), "utf8"), /integration-retry\.xml/u);
  } finally {
    rmSync(junitDir, {recursive: true, force: true});
  }
});

test("runPartitionWithTimeoutRetry rejects missing summary, failed retry, non-timeout failure, and disabled retry", async () => {
  const timeoutOutput = [
    "     TIMEOUT [ 15.001s] deepwell::page slow_case",
    "     Summary [ 15.002s] 1 test run: 0 passed, 1 timed out",
  ].join("\n");
  await assert.rejects(
    runPartitionWithTimeoutRetry({
      cargo: "cargo",
      args: [],
      retryBaseArgs: [],
      env: {},
      partition: "hash:1/4",
      filterset: "",
      harnessArgs: ["--nocapture"],
      runCommand: async (_cmd, args) => args.length === 0
        ? {code: 100, signal: null, output: timeoutOutput}
        : {code: 0, signal: null, output: "no summary\n"},
    }),
    /without a final nextest summary/u,
  );
  await assert.rejects(
    runPartitionWithTimeoutRetry({
      cargo: "cargo",
      args: [],
      retryBaseArgs: [],
      env: {},
      partition: "hash:1/4",
      filterset: "",
      harnessArgs: [],
      runCommand: async (_cmd, args) => args.length === 0
        ? {code: 100, signal: null, output: timeoutOutput}
        : {code: 100, signal: null, output: timeoutOutput},
    }),
    /timeout-only retry failed/u,
  );
  let calls = 0;
  await assert.rejects(
    runPartitionWithTimeoutRetry({
      cargo: "cargo",
      args: [],
      retryBaseArgs: [],
      env: {WIKIJUMP_DEEPWELL_TIMEOUT_RETRY: "0"},
      partition: "hash:1/4",
      filterset: "",
      harnessArgs: [],
      runCommand: async () => {
        calls += 1;
        return {code: 100, signal: null, output: timeoutOutput};
      },
    }),
    /status 100/u,
  );
  assert.equal(calls, 1);
  calls = 0;
  await assert.rejects(
    runPartitionWithTimeoutRetry({
      cargo: "cargo",
      args: [],
      retryBaseArgs: [],
      env: {},
      partition: "hash:1/4",
      filterset: "",
      harnessArgs: [],
      runCommand: async () => {
        calls += 1;
        return {
          code: 100,
          signal: null,
          output: [
            "     FAIL [ 0.500s] deepwell::page real_fail",
            "     Summary [ 0.501s] 1 test run: 0 passed, 1 failed",
          ].join("\n"),
        };
      },
    }),
    /status 100/u,
  );
  assert.equal(calls, 1);
  calls = 0;
  await assert.rejects(
    runPartitionWithTimeoutRetry({
      cargo: "cargo",
      args: [],
      retryBaseArgs: [],
      env: {},
      partition: "hash:1/4",
      filterset: "",
      harnessArgs: [],
      runCommand: async () => {
        calls += 1;
        return {
          code: 100,
          signal: null,
          output: "     TIMEOUT [ 15.001s] deepwell::page slow_case\n",
        };
      },
    }),
    /status 100/u,
  );
  assert.equal(calls, 1);
});

test("runPartitionWithTimeoutRetry runs the partition and timeout retry from the repository root", async () => {
  const cwds = [];
  await runPartitionWithTimeoutRetry({
    cargo: "cargo",
    args: ["nextest", "run", "--partition", "hash:2/4"],
    retryBaseArgs: ["nextest", "run"],
    env: {},
    partition: "hash:2/4",
    filterset: "",
    harnessArgs: [],
    runCommand: async (_cmd, _args, _env, options) => {
      cwds.push(options.cwd);
      if (cwds.length === 1) {
        return {
          code: 100,
          signal: null,
          output: [
            "     TIMEOUT [ 15.001s] deepwell::page slow_case",
            "     Summary [ 15.002s] 1 test run: 0 passed, 1 timed out",
          ].join("\n"),
        };
      }
      return {code: 0, signal: null, output: "     Summary [  1.000s] 1 test run: 1 passed\n"};
    },
  });
  assert.deepEqual(cwds, [repositoryRoot, repositoryRoot]);
});

test("runStreamingCommand resolves relative manifests from the repository root", async () => {
  const directory = mkdtempSync(path.join(tmpdir(), "wj-stream-cwd-"));
  try {
    const probe = path.join(directory, "cwd.txt");
    const result = await runStreamingCommand(
      process.execPath,
      ["-e", "require('node:fs').writeFileSync(process.argv[1], process.cwd())", probe],
      process.env,
    );
    assert.equal(result.code, 0);
    assert.equal(readFileSync(probe, "utf8"), repositoryRoot);
  } finally {
    rmSync(directory, {recursive: true, force: true});
  }
});
