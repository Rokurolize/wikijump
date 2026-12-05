import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import {
  formatResult,
  main,
  normalizeExpectedFiles,
  normalizeInventory,
  parseArgs,
  readInventoryFile,
  verifyImportedPageFiles,
} from "../scripts/verify-imported-page-files.mjs";

function captureStdout() {
  const chunks = [];
  const original = process.stdout.write.bind(process.stdout);
  process.stdout.write = (chunk) => {
    chunks.push(String(chunk));
    return true;
  };
  return {
    text() {
      return chunks.join("");
    },
    restore() {
      process.stdout.write = original;
    },
  };
}

test("parseArgs accepts inventory and rpc url", () => {
  const args = parseArgs([
    "--inventory", "/tmp/inventory.json",
    "--site-id", "6000006",
    "--page-id", "3000000023",
    "--rpc-url", "http://127.0.0.1:2747/jsonrpc",
  ]);
  assert.deepEqual(args, {
    inventory: "/tmp/inventory.json",
    siteId: 6000006,
    pageId: 3000000023,
    rpcUrl: "http://127.0.0.1:2747/jsonrpc",
  });
});

test("parseArgs rejects unknown args and partial identity", () => {
  assert.throws(() => parseArgs(["--inventory", "x.json", "--bogus"]), /unknown argument: --bogus/u);
  assert.throws(() => parseArgs(["--inventory", "x.json", "--site-id", "1"]), /must be provided together/u);
});

test("normalizeExpectedFiles accepts the RPC expectation shape", () => {
  const expected = normalizeExpectedFiles([
    { name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) },
  ]);
  assert.deepEqual(expected, [{ name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) }]);
});

test("normalizeExpectedFiles rejects malformed entries", () => {
  assert.throws(() => normalizeExpectedFiles({}), /expected must be an array/u);
  assert.throws(() => normalizeExpectedFiles([{ size: 1, s3_hash: "ab" }]), /only name, size, and s3_hash/u);
  assert.throws(() => normalizeExpectedFiles([{ name: "", size: 1, s3_hash: "ab" }]), /name must be a non-empty string/u);
  assert.throws(() => normalizeExpectedFiles([{ name: "a.png", size: -1, s3_hash: "ab" }]), /size must be a non-negative safe integer/u);
  assert.throws(() => normalizeExpectedFiles([{ name: "a.png", size: 1, s3_hash: "" }]), /s3_hash must be a non-empty string/u);
});

test("normalizeInventory accepts a single RPC-shaped page object", () => {
  const requests = normalizeInventory({
    site_id: 6000006,
    page_id: 3000000023,
    expected: [{ name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) }],
  });
  assert.deepEqual(requests, [{
    site_id: 6000006,
    page_id: 3000000023,
    expected: [{ name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) }],
  }]);
});

test("normalizeInventory accepts a batch array and pages wrapper", () => {
  const batch = normalizeInventory([
    { site_id: 1, page_id: 2, expected: [] },
    { site_id: 1, page_id: 3, expected: [{ name: "a.bin", size: 0, s3_hash: "00".repeat(32) }] },
  ]);
  assert.equal(batch.length, 2);
  assert.equal(batch[1].page_id, 3);

  const wrapped = normalizeInventory({
    pages: [{ site_id: 4, page_id: 5, expected: [] }],
  });
  assert.deepEqual(wrapped, [{ site_id: 4, page_id: 5, expected: [] }]);
});

test("normalizeInventory accepts an expected-file list with defaults", () => {
  const requests = normalizeInventory(
    [{ name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) }],
    { siteId: 6000006, pageId: 3000000023 },
  );
  assert.deepEqual(requests, [{
    site_id: 6000006,
    page_id: 3000000023,
    expected: [{ name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) }],
  }]);
});

test("normalizeInventory rejects malformed or ambiguous input", () => {
  assert.throws(() => normalizeInventory([]), /must not be empty/u);
  assert.throws(() => normalizeInventory({}), /must be a page verification object/u);
  assert.throws(() => normalizeInventory([{ name: "a.png", size: 1, s3_hash: "ab" }]), /requires --site-id and --page-id/u);
  assert.throws(() => normalizeInventory([{ site_id: 1, expected: [] }]), /page_id/u);
  assert.throws(() => normalizeInventory([{ page_id: 1, expected: [] }]), /site_id/u);
  assert.throws(() => normalizeInventory({ pages: [] }), /inventory.pages must not be empty/u);
  assert.throws(() => normalizeInventory({ pages: [], extra: true }), /must contain only pages/u);
  assert.throws(() => normalizeInventory({ site_id: 1, page_id: 2, expected: [], extra: true }), /unknown field 'extra'/u);
});

test("readInventoryFile reports missing and invalid JSON", () => {
  assert.throws(() => readInventoryFile("/tmp/no-such-wj2095-inventory.json"), /unable to read inventory file/u);
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "wj2095-verify-"));
  const bad = path.join(root, "bad.json");
  fs.writeFileSync(bad, "{");
  assert.throws(() => readInventoryFile(bad), /is not valid JSON/u);
});

test("verifyImportedPageFiles reports success from mocked RPC", async () => {
  const calls = [];
  const result = await verifyImportedPageFiles([
    { site_id: 6000006, page_id: 3000000023, expected: [{ name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) }] },
  ], {
    rpcUrl: "http://127.0.0.1:2747/jsonrpc",
    rpcToken: "token",
    rpcCallImpl: async (rpcUrl, method, params) => {
      calls.push({ rpcUrl, method, params });
      return { site_id: 6000006, page_id: 3000000023, verified_files: 1 };
    },
  });

  assert.deepEqual(calls, [{
    rpcUrl: "http://127.0.0.1:2747/jsonrpc",
    method: "import_wikidot_page_files_verify",
    params: {
      site_id: 6000006,
      page_id: 3000000023,
      expected: [{ name: "theend.jpg", size: 28650, s3_hash: "ab".repeat(32) }],
    },
  }]);
  assert.deepEqual(result, {
    schema: "wikijump.imported_page_file_verification.v1",
    ok: true,
    pages: [{
      site_id: 6000006,
      page_id: 3000000023,
      ok: true,
      expected_files: 1,
      verified_files: 1,
    }],
  });
});

test("verifyImportedPageFiles records mismatch and RPC errors as nonzero result", async () => {
  const result = await verifyImportedPageFiles([
    { site_id: 1, page_id: 2, expected: [{ name: "a.bin", size: 1, s3_hash: "aa".repeat(32) }] },
    { site_id: 1, page_id: 3, expected: [] },
  ], {
    rpcUrl: "http://127.0.0.1:2747/jsonrpc",
    rpcCallImpl: async (_rpcUrl, _method, params) => {
      if (params.page_id === 2) {
        throw new Error("import_wikidot_page_files_verify: {\"code\":-32000,\"message\":\"mismatch\"}");
      }
      return { site_id: 1, page_id: 3, verified_files: 0 };
    },
  });

  assert.equal(result.ok, false);
  assert.equal(result.pages[0].ok, false);
  assert.match(result.pages[0].error, /mismatch/u);
  assert.equal(result.pages[0].verified_files, null);
  assert.equal(result.pages[1].ok, true);
});

test("verifyImportedPageFiles rejects malformed RPC response identity/count", async () => {
  const badIdentity = await verifyImportedPageFiles([
    { site_id: 1, page_id: 2, expected: [] },
  ], {
    rpcUrl: "http://127.0.0.1:2747/jsonrpc",
    rpcCallImpl: async () => ({ site_id: 1, page_id: 999, verified_files: 0 }),
  });
  assert.equal(badIdentity.ok, false);
  assert.match(badIdentity.pages[0].error, /mismatched page identity/u);

  const badCount = await verifyImportedPageFiles([
    { site_id: 1, page_id: 2, expected: [{ name: "a.bin", size: 1, s3_hash: "aa".repeat(32) }] },
  ], {
    rpcUrl: "http://127.0.0.1:2747/jsonrpc",
    rpcCallImpl: async () => ({ site_id: 1, page_id: 2, verified_files: 0 }),
  });
  assert.equal(badCount.ok, false);
  assert.match(badCount.pages[0].error, /reported 0 verified file/u);
});

test("main returns JSON error and nonzero exit for malformed input", async () => {
  const stdout = captureStdout();
  try {
    const code = await main(["--inventory", "/tmp/no-such-wj2095-inventory.json"], {});
    assert.equal(code, 1);
    const result = JSON.parse(stdout.text());
    assert.equal(result.schema, "wikijump.imported_page_file_verification.v1");
    assert.equal(result.ok, false);
    assert.match(result.error, /unable to read inventory file/u);
    assert.deepEqual(result.pages, []);
  } finally {
    stdout.restore();
  }
});

test("main returns JSON error and nonzero exit for malformed inventory content", async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "wj2095-verify-"));
  const inventory = path.join(root, "inventory.json");
  fs.writeFileSync(inventory, JSON.stringify([{ name: "a.bin", size: 1, s3_hash: "aa" }]));
  const stdout = captureStdout();
  try {
    const code = await main(["--inventory", inventory], {});
    assert.equal(code, 1);
    const result = JSON.parse(stdout.text());
    assert.equal(result.ok, false);
    assert.match(result.error, /requires --site-id and --page-id/u);
  } finally {
    stdout.restore();
  }
});

test("formatResult is deterministic JSON", () => {
  const result = { schema: "wikijump.imported_page_file_verification.v1", ok: true, pages: [] };
  assert.equal(formatResult(result), `${JSON.stringify(result, null, 2)}\n`);
});
