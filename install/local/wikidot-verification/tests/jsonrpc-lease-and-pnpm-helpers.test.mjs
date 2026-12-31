import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  DeepwellJsonRpcClient,
  validateLocalDeepwellRpcUrl,
} from "../src/deepwell-jsonrpc-client.mjs";
import {
  acquirePageEditLease,
  leasedPageEdit,
  releasePageEditLease,
} from "../src/page-edit-lease.mjs";

const TOKEN = "a".repeat(64);
const scriptPath = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../scripts/ensure-pnpm-dependencies.mjs",
);

function stubResponse({ status = 200, ok = status >= 200 && status < 300, body }) {
  return {
    status,
    ok,
    async text() {
      return typeof body === "string" ? body : JSON.stringify(body);
    },
  };
}

function createStubCall(handlers) {
  const calls = [];
  const call = async (method, params) => {
    calls.push({ method, params });
    const handler = handlers[method];
    if (!handler) throw new Error(`unexpected RPC method: ${method}`);
    return await handler(params, calls);
  };
  return { calls, call };
}

function runEnsureCli(args, env = {}) {
  const baseEnv = { ...process.env };
  delete baseEnv.PNPM_CONFIG_OFFLINE;
  delete baseEnv.npm_config_offline;
  delete baseEnv.WIKIJUMP_PNPM_STORE_DIR;
  delete baseEnv.XDG_STATE_HOME;
  delete baseEnv.WIKIJUMP_TEST_NETWORK_GUARD_ACTIVE;
  delete baseEnv.WIKIJUMP_BROWSER_TEST_NETNS_ACTIVE;
  return spawnSync(process.execPath, [scriptPath, ...args], {
    encoding: "utf8",
    env: { ...baseEnv, ...env },
  });
}

function withTempDir(prefix, fn) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  try {
    return fn(tmp);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

const FAKE_PNPM_SCRIPT = [
  "#!/bin/sh",
  "count=0",
  'if [ -f "$FAKE_PNPM_COUNT" ]; then',
  '  count=$(cat "$FAKE_PNPM_COUNT")',
  "fi",
  "count=$((count + 1))",
  "printf '%s\\n' \"$count\" > \"$FAKE_PNPM_COUNT\"",
  "{",
  "  printf 'call=%s\\n' \"$count\"",
  "  printf 'cwd=%s\\n' \"$PWD\"",
  '  for arg in "$@"; do',
  "    printf 'arg=%s\\n' \"$arg\"",
  "  done",
  "  printf 'offline=%s\\n' \"${PNPM_CONFIG_OFFLINE-}\"",
  "  printf 'npm_offline=%s\\n' \"${npm_config_offline-}\"",
  "  printf 'store=%s\\n' \"${PNPM_CONFIG_STORE_DIR-}\"",
  "} >> \"$FAKE_PNPM_LOG\"",
  'if [ "$count" -eq 1 ] && [ "${FAKE_PNPM_MODE:-heal}" = "heal" ]; then',
  "  printf 'ERR_PNPM_NO_OFFLINE_TARBALL https://registry.npmjs.org/pg/-/pg-8.22.0.tgz\\n' >&2",
  "  exit 1",
  "fi",
  'if [ "${FAKE_PNPM_EXIT:-0}" != "0" ]; then',
  "  printf 'fake pnpm stdout\\n'",
  "  printf 'fake pnpm stderr\\n' >&2",
  '  exit "${FAKE_PNPM_EXIT}"',
  "fi",
  "exit 0",
].join("\n");

function installFakePnpm(tmp) {
  const binDir = path.join(tmp, "bin");
  fs.mkdirSync(binDir, { recursive: true });
  fs.writeFileSync(path.join(binDir, "pnpm"), FAKE_PNPM_SCRIPT, { mode: 0o755 });
  return {
    binDir,
    logFile: path.join(tmp, "pnpm.log"),
    countFile: path.join(tmp, "pnpm.count"),
  };
}

function parsePnpmLog(file) {
  const calls = [];
  let current = null;
  for (const line of fs.readFileSync(file, "utf8").split("\n")) {
    if (!line) continue;
    const separator = line.indexOf("=");
    const key = line.slice(0, separator);
    const value = line.slice(separator + 1);
    if (key === "call") {
      current = { args: [] };
      calls.push(current);
    } else if (key === "arg") {
      current.args.push(value);
    } else {
      current[key] = value;
    }
  }
  return calls;
}

test("validateLocalDeepwellRpcUrl accepts uncredentialed loopback /jsonrpc endpoints", () => {
  assert.equal(
    validateLocalDeepwellRpcUrl("http://127.0.0.1:2747/jsonrpc"),
    "http://127.0.0.1:2747/jsonrpc",
  );
  assert.equal(
    validateLocalDeepwellRpcUrl("http://localhost/jsonrpc"),
    "http://localhost/jsonrpc",
  );
  assert.equal(
    validateLocalDeepwellRpcUrl("http://LOCALHOST:8080/jsonrpc"),
    "http://localhost:8080/jsonrpc",
  );
});

test("validateLocalDeepwellRpcUrl rejects non-loopback, non-HTTP, credentialed, query, hash, and wrong-path URLs", () => {
  for (const value of [
    "https://127.0.0.1:2747/jsonrpc",
    "http://example.com/jsonrpc",
    "http://10.0.0.1/jsonrpc",
    "http://127.0.0.1:2747/rpc",
    "http://127.0.0.1:2747/jsonrpc/",
    "http://user:pass@127.0.0.1:2747/jsonrpc",
    "http://user@127.0.0.1:2747/jsonrpc",
    "http://127.0.0.1:2747/jsonrpc?x=1",
    "http://127.0.0.1:2747/jsonrpc#frag",
  ]) {
    assert.throws(
      () => validateLocalDeepwellRpcUrl(value),
      /Deepwell RPC URL must be an uncredentialed loopback HTTP \/jsonrpc endpoint/u,
      value,
    );
  }
  assert.throws(() => validateLocalDeepwellRpcUrl("not-a-url"), TypeError);
});

test("DeepwellJsonRpcClient constructor applies defaults and validates options", () => {
  const fetchImpl = async () => stubResponse({ body: { result: null } });
  const client = new DeepwellJsonRpcClient({ rpcToken: TOKEN, fetchImpl });
  assert.equal(client.rpcUrl, "http://127.0.0.1:2747/jsonrpc");
  assert.equal(client.timeoutMs, 30_000);
  assert.equal(client.fetchImpl, fetchImpl);
  assert.equal(client.nextId, 1);

  for (const timeoutMs of [0, -1, 1.5, Number.NaN, Number.POSITIVE_INFINITY, Number.MAX_SAFE_INTEGER + 1, "1000"]) {
    assert.throws(
      () => new DeepwellJsonRpcClient({ rpcToken: TOKEN, fetchImpl, timeoutMs }),
      /Deepwell RPC timeout must be a positive integer/u,
    );
  }

  for (const invalidFetch of [null, {}, "fetch", 42]) {
    assert.throws(
      () => new DeepwellJsonRpcClient({ rpcToken: TOKEN, fetchImpl: invalidFetch }),
      /Deepwell RPC fetch implementation is required/u,
    );
  }

  assert.throws(
    () => new DeepwellJsonRpcClient({ rpcToken: TOKEN, fetchImpl, rpcUrl: "https://127.0.0.1/jsonrpc" }),
    /Deepwell RPC URL must be an uncredentialed loopback HTTP \/jsonrpc endpoint/u,
  );

  for (const invalidToken of ["", "abc", "A".repeat(64), "g".repeat(64), "a".repeat(63), "a".repeat(65)]) {
    assert.throws(
      () => new DeepwellJsonRpcClient({ rpcToken: invalidToken, fetchImpl }),
      /DEEPWELL_RPC_TOKEN must be exactly 64 lowercase hexadecimal characters/u,
    );
  }
});

test("DeepwellJsonRpcClient.call posts JSON-RPC requests, increments ids, and returns the result", async () => {
  const requests = [];
  const fetchImpl = async (url, options) => {
    requests.push({ url, options, body: JSON.parse(options.body) });
    if (requests.length === 1) return stubResponse({ body: { jsonrpc: "2.0", id: 1, result: { ok: true } } });
    return stubResponse({ body: { jsonrpc: "2.0", id: 2, result: null } });
  };
  const client = new DeepwellJsonRpcClient({
    rpcUrl: "http://localhost:2747/jsonrpc",
    rpcToken: TOKEN,
    fetchImpl,
  });

  const first = await client.call("site.get", { slug: "scp-wiki" });
  assert.deepEqual(first, { ok: true });
  assert.equal(requests.length, 1);
  assert.equal(requests[0].url, "http://localhost:2747/jsonrpc");
  assert.equal(requests[0].options.method, "POST");
  assert.equal(requests[0].options.redirect, "error");
  assert.equal(requests[0].options.signal instanceof AbortSignal, true);
  assert.deepEqual(Object.keys(requests[0].options).sort(), [
    "body",
    "headers",
    "method",
    "redirect",
    "signal",
  ]);
  assert.deepEqual(requests[0].options.headers, {
    authorization: `Bearer ${TOKEN}`,
    "content-type": "application/json",
  });
  assert.deepEqual(requests[0].body, {
    jsonrpc: "2.0",
    id: 1,
    method: "site.get",
    params: { slug: "scp-wiki" },
  });
  assert.equal(client.nextId, 2);

  const second = await client.call("ping");
  assert.equal(second, null);
  assert.equal(requests.length, 2);
  assert.deepEqual(requests[1].body, {
    jsonrpc: "2.0",
    id: 2,
    method: "ping",
    params: {},
  });
  assert.equal(client.nextId, 3);
});

test("DeepwellJsonRpcClient.call forwards context headers", async () => {
  const requests = [];
  const fetchImpl = async (url, options) => {
    requests.push({ url, options });
    return stubResponse({ body: { jsonrpc: "2.0", id: 1, result: "done" } });
  };
  const client = new DeepwellJsonRpcClient({ rpcToken: TOKEN, fetchImpl });

  await client.call("page.edit", { page: "scp-001" }, {
    sessionToken: "session-secret",
    siteId: 42,
    page: "scp-001",
  });
  assert.deepEqual(requests[0].options.headers, {
    authorization: `Bearer ${TOKEN}`,
    "content-type": "application/json",
    "X-Deepwell-Session-Token": "session-secret",
    "X-Deepwell-Site-Id": "42",
    "X-Deepwell-Page": "scp-001",
  });

  await client.call("page.get", {}, { siteId: 0, sessionToken: "", page: "" });
  assert.deepEqual(requests[1].options.headers, {
    authorization: `Bearer ${TOKEN}`,
    "content-type": "application/json",
  });
});

test("DeepwellJsonRpcClient.call reports transport and timeout failures", async () => {
  const transportClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    timeoutMs: 100,
    fetchImpl: async () => {
      throw new TypeError("fetch failed");
    },
  });
  await assert.rejects(
    () => transportClient.call("site.get"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC site.get transport failed: fetch failed",
  );
  assert.equal(transportClient.nextId, 2);

  const abortClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    timeoutMs: 25,
    fetchImpl: async () => {
      const error = new Error("aborted");
      error.name = "AbortError";
      throw error;
    },
  });
  await assert.rejects(
    () => abortClient.call("page.edit"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC page.edit timed out after 25ms",
  );

  let aborted = false;
  const hangingClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    timeoutMs: 10,
    fetchImpl: (_url, options) =>
      new Promise((_resolve, reject) => {
        options.signal.addEventListener("abort", () => {
          aborted = true;
          const error = new Error("aborted");
          error.name = "AbortError";
          reject(error);
        });
      }),
  });
  await assert.rejects(
    () => hangingClient.call("slow.op"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC slow.op timed out after 10ms",
  );
  assert.equal(aborted, true);
});

test("DeepwellJsonRpcClient.call reports invalid JSON and JSON-RPC errors", async () => {
  const invalidJsonClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    fetchImpl: async () => stubResponse({ status: 502, body: "<html>bad gateway</html>" }),
  });
  await assert.rejects(
    () => invalidJsonClient.call("site.get"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC site.get returned invalid JSON with HTTP 502",
  );

  const httpErrorClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    fetchImpl: async () =>
      stubResponse({ status: 500, body: { error: { message: "database offline" } } }),
  });
  await assert.rejects(
    () => httpErrorClient.call("site.get"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC site.get failed with HTTP 500: database offline",
  );

  const unknownErrorClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    fetchImpl: async () => stubResponse({ status: 404, body: {} }),
  });
  await assert.rejects(
    () => unknownErrorClient.call("missing.method"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC missing.method failed with HTTP 404: unknown error",
  );

  const rpcErrorClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    fetchImpl: async () =>
      stubResponse({ status: 200, body: { error: { message: "permission denied" } } }),
  });
  await assert.rejects(
    () => rpcErrorClient.call("page.edit"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC page.edit failed with HTTP 200: permission denied",
  );

  const rpcErrorWithoutMessageClient = new DeepwellJsonRpcClient({
    rpcToken: TOKEN,
    fetchImpl: async () => stubResponse({ status: 200, body: { error: { code: -1 } } }),
  });
  await assert.rejects(
    () => rpcErrorWithoutMessageClient.call("page.edit"),
    (error) =>
      error instanceof Error &&
      error.message === "Deepwell RPC page.edit failed with HTTP 200: unknown error",
  );
});

test("acquirePageEditLease requests a page-mode lease and returns its grant", async () => {
  const { calls, call } = createStubCall({
    page_edit_lock_acquire: () => ({
      grant: { lock_id: "lock-1", lock_secret: "secret-1", expires_at: "ignored" },
    }),
  });

  const lease = await acquirePageEditLease(call, "scp-001");
  assert.deepEqual(lease, {
    lock_id: "lock-1",
    lock_secret: "secret-1",
    mode: "page",
    section_index: null,
  });
  assert.deepEqual(calls, [
    {
      method: "page_edit_lock_acquire",
      params: { page: "scp-001", mode: "page", section_index: null },
    },
  ]);
});

test("acquirePageEditLease reports conflicts and missing grants", async () => {
  const page = "scp-002";
  for (const acquired of [null, undefined, {}, { grant: null }]) {
    const { call } = createStubCall({
      page_edit_lock_acquire: () => acquired,
    });
    await assert.rejects(
      () => acquirePageEditLease(call, page),
      (error) =>
        error instanceof Error &&
        error.message === `page_edit_lock_acquire did not grant an edit lease for scp-002: []`,
    );
  }

  const conflicts = [{ lock_id: "lock-9", holder: "other-session" }];
  const { call } = createStubCall({
    page_edit_lock_acquire: () => ({ grant: null, conflicts }),
  });
  await assert.rejects(
    () => acquirePageEditLease(call, page),
    (error) =>
      error instanceof Error &&
      error.message ===
        `page_edit_lock_acquire did not grant an edit lease for scp-002: ${JSON.stringify(conflicts)}`,
  );
});

test("releasePageEditLease sends the page, lock id, and lock secret", async () => {
  const { calls, call } = createStubCall({
    page_edit_lock_release: () => ({ released: true }),
  });

  const result = await releasePageEditLease(call, "scp-001", {
    lock_id: "lock-1",
    lock_secret: "secret-1",
    mode: "page",
    section_index: null,
  });
  assert.equal(result, undefined);
  assert.deepEqual(calls, [
    {
      method: "page_edit_lock_release",
      params: { page: "scp-001", lock_id: "lock-1", lock_secret: "secret-1" },
    },
  ]);

  const failing = createStubCall({
    page_edit_lock_release: () => {
      throw new Error("release failed");
    },
  });
  await assert.rejects(
    () =>
      releasePageEditLease(failing.call, "scp-001", {
        lock_id: "lock-1",
        lock_secret: "secret-1",
      }),
    /release failed/u,
  );
});

test("leasedPageEdit acquires, edits with the lease, releases, and preserves params", async () => {
  const params = { page: "scp-002", title: "Title", wikitext: "body" };
  const lease = {
    lock_id: "lock-1",
    lock_secret: "secret-1",
    mode: "page",
    section_index: null,
  };
  const { calls, call } = createStubCall({
    page_edit_lock_acquire: () => ({ grant: { lock_id: "lock-1", lock_secret: "secret-1" } }),
    page_edit: (received) => {
      assert.deepEqual(received, { ...params, lease });
      return { page_id: 99, revision_id: 3 };
    },
    page_edit_lock_release: (received) => {
      assert.deepEqual(received, {
        page: "scp-002",
        lock_id: "lock-1",
        lock_secret: "secret-1",
      });
      return {};
    },
  });

  const result = await leasedPageEdit(call, params);
  assert.deepEqual(result, { page_id: 99, revision_id: 3 });
  assert.deepEqual(
    calls.map((entry) => entry.method),
    ["page_edit_lock_acquire", "page_edit", "page_edit_lock_release"],
  );
  assert.deepEqual(calls[1].params.lease, lease);
  assert.deepEqual(params, { page: "scp-002", title: "Title", wikitext: "body" });
});

test("leasedPageEdit overrides a caller-supplied lease with the acquired lease", async () => {
  const params = { page: "scp-003", lease: { lock_id: "forged", lock_secret: "forged" } };
  const { calls, call } = createStubCall({
    page_edit_lock_acquire: () => ({ grant: { lock_id: "lock-3", lock_secret: "secret-3" } }),
    page_edit: () => ({ page_id: 3 }),
    page_edit_lock_release: () => ({}),
  });

  const result = await leasedPageEdit(call, params);
  assert.deepEqual(result, { page_id: 3 });
  assert.deepEqual(calls[1].params.lease, {
    lock_id: "lock-3",
    lock_secret: "secret-3",
    mode: "page",
    section_index: null,
  });
  assert.deepEqual(params.lease, { lock_id: "forged", lock_secret: "forged" });
});

test("leasedPageEdit releases the lease when edit fails and propagates the edit error", async () => {
  const editError = new Error("edit failed");
  let released = false;
  const { calls, call } = createStubCall({
    page_edit_lock_acquire: () => ({ grant: { lock_id: "lock-1", lock_secret: "secret-1" } }),
    page_edit: () => {
      throw editError;
    },
    page_edit_lock_release: () => {
      released = true;
      return {};
    },
  });

  await assert.rejects(() => leasedPageEdit(call, { page: "scp-004" }), (error) => error === editError);
  assert.equal(released, true);
  assert.deepEqual(
    calls.map((entry) => entry.method),
    ["page_edit_lock_acquire", "page_edit", "page_edit_lock_release"],
  );
});

test("leasedPageEdit swallows release failures and keeps the edit result or error", async () => {
  const success = createStubCall({
    page_edit_lock_acquire: () => ({ grant: { lock_id: "lock-1", lock_secret: "secret-1" } }),
    page_edit: () => ({ page_id: 7 }),
    page_edit_lock_release: () => {
      throw new Error("release failed");
    },
  });
  assert.deepEqual(await leasedPageEdit(success.call, { page: "scp-005" }), { page_id: 7 });
  assert.equal(success.calls.length, 3);

  const editError = new Error("edit failed");
  const failure = createStubCall({
    page_edit_lock_acquire: () => ({ grant: { lock_id: "lock-1", lock_secret: "secret-1" } }),
    page_edit: () => {
      throw editError;
    },
    page_edit_lock_release: () => {
      throw new Error("release failed");
    },
  });
  await assert.rejects(() => leasedPageEdit(failure.call, { page: "scp-006" }), (error) => error === editError);
  assert.equal(failure.calls.length, 3);
});

test("leasedPageEdit does not edit or release when acquiring the lease fails", async () => {
  const acquireError = new Error("lock unavailable");
  const { calls, call } = createStubCall({
    page_edit_lock_acquire: () => {
      throw acquireError;
    },
    page_edit: () => ({ page_id: 1 }),
    page_edit_lock_release: () => ({}),
  });

  await assert.rejects(() => leasedPageEdit(call, { page: "scp-007" }), (error) => error === acquireError);
  assert.deepEqual(
    calls.map((entry) => entry.method),
    ["page_edit_lock_acquire"],
  );
});

test("ensure-pnpm-dependencies prints usage for --help and -h", () => {
  for (const flag of ["--help", "-h"]) {
    const result = runEnsureCli([flag]);
    assert.equal(result.status, 0);
    assert.equal(result.stderr, "");
    assert.match(
      result.stdout,
      /^Usage: ensure-pnpm-dependencies\.mjs --dir <package-dir> \[--require-path <relpath>\] \[--store-dir <dir>\]\n/u,
    );
    assert.match(result.stdout, /pnpm install --frozen-lockfile --offline/u);
    assert.match(result.stdout, /fetches missing tarballs once and retries the offline install once/u);
  }
});

test("ensure-pnpm-dependencies rejects unknown arguments and missing --dir", () => {
  const unknown = runEnsureCli(["--bogus"]);
  assert.equal(unknown.status, 1);
  assert.equal(unknown.stdout, "");
  assert.equal(unknown.stderr, "unknown argument: --bogus\n");

  const unknownAfterValid = runEnsureCli(["--dir", "/somewhere", "--maybe"]);
  assert.equal(unknownAfterValid.status, 1);
  assert.equal(unknownAfterValid.stdout, "");
  assert.equal(unknownAfterValid.stderr, "unknown argument: --maybe\n");

  for (const args of [[], ["--store-dir", "/var/tmp/store"], ["--dir"]]) {
    const result = runEnsureCli(args);
    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.equal(result.stderr, "--dir is required\n");
  }
});

test("ensure-pnpm-dependencies returns early when --require-path exists without touching the store", () => {
  withTempDir("ensure-pnpm-present-", (tmp) => {
    const pkgDir = path.join(tmp, "pkg");
    const storeDir = path.join(tmp, "store");
    fs.mkdirSync(path.join(pkgDir, "node_modules"), { recursive: true });
    fs.writeFileSync(path.join(pkgDir, "node_modules", ".modules.yaml"), "ok\n");

    const result = runEnsureCli([
      "--dir",
      pkgDir,
      "--require-path",
      "node_modules/.modules.yaml",
      "--store-dir",
      storeDir,
    ]);
    assert.equal(result.status, 0);
    assert.equal(result.stdout, "");
    assert.equal(result.stderr, "");
    assert.equal(fs.existsSync(storeDir), false);
  });
});

test("ensure-pnpm-dependencies fails when the default store override points into /tmp", () => {
  withTempDir("ensure-pnpm-tmp-store-", (tmp) => {
    const pkgDir = path.join(tmp, "pkg");
    fs.mkdirSync(pkgDir, { recursive: true });
    fs.writeFileSync(path.join(pkgDir, "marker.txt"), "ok\n");

    const result = runEnsureCli(["--dir", pkgDir, "--require-path", "marker.txt"], {
      WIKIJUMP_PNPM_STORE_DIR: "/tmp/denied-pnpm-store",
    });
    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.match(
      result.stderr,
      /WIKIJUMP_PNPM_STORE_DIR must point to a persistent directory outside \/tmp, got \/tmp\/denied-pnpm-store/u,
    );
  });
});

test("ensure-pnpm-dependencies runs offline install and heals once through the CLI", () => {
  withTempDir("ensure-pnpm-heal-", (tmp) => {
    const pkgDir = path.join(tmp, "pkg");
    const storeDir = path.join(tmp, "store");
    fs.mkdirSync(pkgDir, { recursive: true });
    const fake = installFakePnpm(tmp);

    const result = runEnsureCli(
      [
        "--dir",
        pkgDir,
        "--require-path",
        "node_modules/.modules.yaml",
        "--store-dir",
        storeDir,
      ],
      {
        PATH: `${fake.binDir}${path.delimiter}${process.env.PATH}`,
        FAKE_PNPM_LOG: fake.logFile,
        FAKE_PNPM_COUNT: fake.countFile,
        FAKE_PNPM_MODE: "heal",
      },
    );

    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout, "");
    assert.match(
      result.stderr,
      /pnpm offline store .* missing https:\/\/registry\.npmjs\.org\/pg\/-\/pg-8\.22\.0\.tgz; fetching missing tarball\(s\) once and retrying offline install once/u,
    );
    assert.equal(fs.existsSync(storeDir), true);

    const calls = parsePnpmLog(fake.logFile);
    assert.equal(calls.length, 3);
    assert.deepEqual(calls[0].args, [
      "install",
      "--frozen-lockfile",
      "--offline",
      "--store-dir",
      storeDir,
    ]);
    assert.equal(calls[0].offline, "true");
    assert.equal(calls[0].npm_offline, "true");
    assert.equal(calls[0].store, storeDir);
    assert.equal(fs.realpathSync(calls[0].cwd), fs.realpathSync(pkgDir));
    assert.deepEqual(calls[1].args, [
      "fetch",
      "--frozen-lockfile",
      "--ignore-scripts",
      "--store-dir",
      storeDir,
    ]);
    assert.equal(calls[1].offline, "");
    assert.equal(calls[1].npm_offline, "");
    assert.equal(calls[1].store, storeDir);
    assert.equal(calls[2].offline, "true");
    assert.equal(calls[2].store, storeDir);
  });
});

test("ensure-pnpm-dependencies surfaces pnpm failures to stderr with exit code 1", () => {
  withTempDir("ensure-pnpm-fail-", (tmp) => {
    const pkgDir = path.join(tmp, "pkg");
    const storeDir = path.join(tmp, "store");
    fs.mkdirSync(pkgDir, { recursive: true });
    const fake = installFakePnpm(tmp);

    const result = runEnsureCli(
      ["--dir", pkgDir, "--require-path", "missing.marker", "--store-dir", storeDir],
      {
        PATH: `${fake.binDir}${path.delimiter}${process.env.PATH}`,
        FAKE_PNPM_LOG: fake.logFile,
        FAKE_PNPM_COUNT: fake.countFile,
        FAKE_PNPM_MODE: "fail",
        FAKE_PNPM_EXIT: "3",
      },
    );

    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.match(result.stderr, /pnpm offline install failed in /u);
    assert.match(result.stderr, /\(exit 3\)/u);
    assert.match(result.stderr, /fake pnpm stdout/u);
    assert.match(result.stderr, /fake pnpm stderr/u);
    assert.equal(parsePnpmLog(fake.logFile).length, 1);
  });
});

test("ensure-pnpm-dependencies refuses to fetch inside an offline test guard", () => {
  withTempDir("ensure-pnpm-guard-", (tmp) => {
    const pkgDir = path.join(tmp, "pkg");
    const storeDir = path.join(tmp, "store");
    fs.mkdirSync(pkgDir, { recursive: true });
    const fake = installFakePnpm(tmp);

    const result = runEnsureCli(
      ["--dir", pkgDir, "--require-path", "missing.marker", "--store-dir", storeDir],
      {
        PATH: `${fake.binDir}${path.delimiter}${process.env.PATH}`,
        FAKE_PNPM_LOG: fake.logFile,
        FAKE_PNPM_COUNT: fake.countFile,
        FAKE_PNPM_MODE: "heal",
        WIKIJUMP_TEST_NETWORK_GUARD_ACTIVE: "1",
      },
    );

    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.match(result.stderr, /inside an offline test guard/u);
    assert.match(result.stderr, /pg\/-\/pg-8\.22\.0\.tgz/u);
    assert.equal(parsePnpmLog(fake.logFile).length, 1);
  });
});
