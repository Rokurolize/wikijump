#!/usr/bin/env node

import { readFileSync } from "node:fs";

import { runCliIfMain } from "../src/cli-entry.mjs";
import { rpcCall, validateRpcUrl } from "../src/import-page.mjs";

export function usage() {
  return "Usage: verify-imported-page-files.mjs --inventory <file.json> [--site-id <id> --page-id <id>] [--rpc-url <url>]";
}

function fail(message) {
  throw new Error(message);
}

function parseInteger(value, flag) {
  if (!/^-?\d+$/u.test(value)) fail(`${flag} must be an integer`);
  const parsed = Number.parseInt(value, 10);
  if (!Number.isSafeInteger(parsed)) fail(`${flag} must be a safe integer`);
  return parsed;
}

export function parseArgs(argv, env = process.env) {
  const args = {
    inventory: null,
    siteId: null,
    pageId: null,
    rpcUrl: env.WIKIDOT_VERIFY_RPC_URL ?? "http://127.0.0.1:2747/jsonrpc",
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const next = () => {
      index += 1;
      if (index >= argv.length) fail(`${arg} requires a value`);
      return argv[index];
    };
    if (arg === "--inventory") args.inventory = next();
    else if (arg === "--site-id") args.siteId = parseInteger(next(), "--site-id");
    else if (arg === "--page-id") args.pageId = parseInteger(next(), "--page-id");
    else if (arg === "--rpc-url") args.rpcUrl = next();
    else if (arg === "--help" || arg === "-h") return { help: true };
    else fail(`unknown argument: ${arg}`);
  }
  if (!args.inventory) fail("--inventory is required");
  if ((args.siteId === null) !== (args.pageId === null)) {
    fail("--site-id and --page-id must be provided together");
  }
  args.rpcUrl = validateRpcUrl(args.rpcUrl).rpcUrl;
  return args;
}

function isObject(value) {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function expectObject(value, label) {
  if (!isObject(value)) fail(`${label} must be an object`);
  return value;
}

function expectArray(value, label) {
  if (!Array.isArray(value)) fail(`${label} must be an array`);
  return value;
}

function parseId(value, label) {
  if (typeof value !== "number" || !Number.isInteger(value) || !Number.isSafeInteger(value)) {
    fail(`${label} must be a safe integer`);
  }
  return value;
}

export function normalizeExpectedFiles(value, label = "expected") {
  const entries = expectArray(value, label);
  return entries.map((entry, index) => {
    const item = expectObject(entry, `${label}[${index}]`);
    const keys = Object.keys(item).sort();
    const allowed = ["name", "s3_hash", "size"];
    if (keys.length !== allowed.length || keys.some((key, keyIndex) => key !== allowed[keyIndex])) {
      fail(`${label}[${index}] must contain only name, size, and s3_hash`);
    }
    if (typeof item.name !== "string" || item.name.length === 0) {
      fail(`${label}[${index}].name must be a non-empty string`);
    }
    if (typeof item.size !== "number" || !Number.isInteger(item.size) || !Number.isSafeInteger(item.size) || item.size < 0) {
      fail(`${label}[${index}].size must be a non-negative safe integer`);
    }
    if (typeof item.s3_hash !== "string" || item.s3_hash.length === 0) {
      fail(`${label}[${index}].s3_hash must be a non-empty string`);
    }
    return { name: item.name, size: item.size, s3_hash: item.s3_hash };
  });
}

function parsePageRequest(value, label, defaults) {
  const item = expectObject(value, label);
  const keys = new Set(Object.keys(item));
  const allowed = new Set(["site_id", "page_id", "expected"]);
  for (const key of keys) {
    if (!allowed.has(key)) fail(`${label} contains unknown field '${key}'`);
  }
  if (!("expected" in item)) fail(`${label}.expected is required`);
  const siteId = "site_id" in item ? parseId(item.site_id, `${label}.site_id`) : defaults.siteId;
  const pageId = "page_id" in item ? parseId(item.page_id, `${label}.page_id`) : defaults.pageId;
  if (siteId === null || pageId === null) {
    fail(`${label} must include site_id and page_id (or pass --site-id and --page-id)`);
  }
  return {
    site_id: siteId,
    page_id: pageId,
    expected: normalizeExpectedFiles(item.expected, `${label}.expected`),
  };
}

export function normalizeInventory(value, defaults = { siteId: null, pageId: null }) {
  if (Array.isArray(value)) {
    if (value.length === 0) fail("inventory must not be empty");
    const first = value[0];
    if (isObject(first) && ("expected" in first || "site_id" in first || "page_id" in first)) {
      return value.map((entry, index) => parsePageRequest(entry, `inventory[${index}]`, defaults));
    }
    if (defaults.siteId === null || defaults.pageId === null) {
      fail("inventory expected-file list requires --site-id and --page-id");
    }
    return [{
      site_id: defaults.siteId,
      page_id: defaults.pageId,
      expected: normalizeExpectedFiles(value, "inventory"),
    }];
  }

  const item = expectObject(value, "inventory");
  if ("pages" in item) {
    const keys = Object.keys(item).sort();
    if (keys.length !== 1 || keys[0] !== "pages") fail("inventory.pages wrapper must contain only pages");
    const pages = expectArray(item.pages, "inventory.pages");
    if (pages.length === 0) fail("inventory.pages must not be empty");
    return pages.map((entry, index) => parsePageRequest(entry, `inventory.pages[${index}]`, defaults));
  }

  if ("expected" in item) {
    return [parsePageRequest(item, "inventory", defaults)];
  }

  fail("inventory must be a page verification object, a batch array, or an expected-file list with --site-id and --page-id");
}

export function readInventoryFile(filePath) {
  let text;
  try {
    text = readFileSync(filePath, "utf8");
  } catch (error) {
    fail(`unable to read inventory file '${filePath}': ${error.message}`);
  }
  try {
    return JSON.parse(text);
  } catch (error) {
    fail(`inventory file '${filePath}' is not valid JSON: ${error.message}`);
  }
}

export async function verifyImportedPageFiles(requests, options = {}) {
  const rpc = options.rpcCallImpl ?? rpcCall;
  const rpcUrl = options.rpcUrl;
  const rpcToken = options.rpcToken;
  const pages = [];
  for (const request of requests) {
    try {
      const result = await rpc(
        rpcUrl,
        "import_wikidot_page_files_verify",
        request,
        options.fetchImpl,
        rpcToken,
      );
      const verifiedFiles = result?.verified_files;
      const siteId = result?.site_id;
      const pageId = result?.page_id;
      if (!Number.isInteger(verifiedFiles) || verifiedFiles < 0) {
        throw new Error(`import_wikidot_page_files_verify returned invalid verified_files: ${JSON.stringify(verifiedFiles)}`);
      }
      if (siteId !== request.site_id || pageId !== request.page_id) {
        throw new Error(`import_wikidot_page_files_verify returned mismatched page identity: expected site_id=${request.site_id} page_id=${request.page_id}, got site_id=${JSON.stringify(siteId)} page_id=${JSON.stringify(pageId)}`);
      }
      if (verifiedFiles !== request.expected.length) {
        throw new Error(`import_wikidot_page_files_verify reported ${verifiedFiles} verified file(s) for ${request.expected.length} expected attachment(s)`);
      }
      pages.push({
        site_id: request.site_id,
        page_id: request.page_id,
        ok: true,
        expected_files: request.expected.length,
        verified_files: verifiedFiles,
      });
    } catch (error) {
      pages.push({
        site_id: request.site_id,
        page_id: request.page_id,
        ok: false,
        expected_files: request.expected.length,
        verified_files: null,
        error: error.message,
      });
    }
  }
  return {
    schema: "wikijump.imported_page_file_verification.v1",
    ok: pages.every((page) => page.ok),
    pages,
  };
}

export function formatResult(result) {
  return `${JSON.stringify(result, null, 2)}\n`;
}

export async function main(argv = process.argv.slice(2), env = process.env) {
  let args;
  try {
    args = parseArgs(argv, env);
  } catch (error) {
    process.stdout.write(formatResult({
      schema: "wikijump.imported_page_file_verification.v1",
      ok: false,
      error: error.message,
      pages: [],
    }));
    return 1;
  }
  if (args.help) {
    console.log(usage());
    return 0;
  }
  let requests;
  try {
    const inventory = readInventoryFile(args.inventory);
    requests = normalizeInventory(inventory, { siteId: args.siteId, pageId: args.pageId });
  } catch (error) {
    process.stdout.write(formatResult({
      schema: "wikijump.imported_page_file_verification.v1",
      ok: false,
      error: error.message,
      pages: [],
    }));
    return 1;
  }
  const result = await verifyImportedPageFiles(requests, {
    rpcUrl: args.rpcUrl,
    rpcToken: env.DEEPWELL_RPC_TOKEN,
  });
  process.stdout.write(formatResult(result));
  return result.ok ? 0 : 1;
}

await runCliIfMain(import.meta.url, main, {
  onError: (error) => {
    console.error(error.message);
    return 1;
  },
});
