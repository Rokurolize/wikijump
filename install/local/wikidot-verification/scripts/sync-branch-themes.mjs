#!/usr/bin/env node

import fs from "node:fs/promises";

import { deepwellRpcAuthorization } from "../src/deepwell-rpc-auth.mjs";
import { runCliIfMain } from "../src/cli-entry.mjs";
import { OFFICIAL_WIKIDOT_BRANCHES } from "./official-branches.mjs";

const DEFAULT_RPC_URL = "http://127.0.0.1:2747/jsonrpc";
const LOOPBACK_RPC_HOSTS = new Set(["127.0.0.1", "localhost", "[::1]"]);
const IP_ADDRESS = "127.0.0.1";
const CATEGORY = "_default";

export const SCP_PL_CUSTOM_CSS = [
  '@import url("https://d3g0gp89917ko0.cloudfront.net/v--1e049c54eb7c/common--theme/shiny/css/style.css");',
  '@import url("https://scp-pl.wdfiles.com/local--theme/scp-sigma-9/style.css");',
].join("\n");

const REDIRECTED_THEME_URLS = Object.freeze({
  "https://lafundacionscp.wikidot.com/component:theme/code/1":
    "https://lafundacionscp.wdfiles.com/local--code/component%3Atheme/1",
  "https://scp-id.wikidot.com/local--code/theme:site/1":
    "https://scp-id.wdfiles.com/local--code/theme%3Asite/1",
  "https://scpko.wikidot.com/component:theme/code/1":
    "https://scpko.wdfiles.com/local--code/component%3Atheme/1",
  "https://scp-th.wikidot.com/component:theme/code/1":
    "https://scp-th.wdfiles.com/local--code/component%3Atheme/1",
  "https://scp-ukrainian.wikidot.com/component:theme/code/1":
    "https://scp-ukrainian.wdfiles.com/local--code/component%3Atheme/1",
});

const RAW_BRANCH_THEME_CONFIGS = [
  ["cn", "scp-wiki-cn", "https://sigma9.scpwikicn.com/cn/cn/sigma9_ch.min.css"],
  ["cs", "scp-cs", "https://scp-cs.wdfiles.com/local--code/component:theme/1"],
  [
    "de",
    "scp-wiki-de",
    "https://grombald.github.io/SCP-DE/css/Sigma-10-DE-Edition.css",
  ],
  [
    "en",
    "scp-wiki",
    "https://cdn.scpwiki.com/theme/en/sigma/css/sigma.min.css",
  ],
  [
    "es",
    "lafundacionscp",
    "https://lafundacionscp.wikidot.com/component:theme/code/1",
  ],
  ["fr", "fondationscp", "https://fondationscp.github.io/theme/sigma9.min.css"],
  ["id", "scp-id", "/local--code/theme:site/1"],
  [
    "int",
    "scp-int",
    "https://fondationscp.github.io/theme/int/sigma9int.min.css",
  ],
  [
    "it",
    "fondazionescp",
    "https://fondazionescp.wdfiles.com/local--code/component:theme/1",
  ],
  [
    "jp",
    "scp-jp",
    "https://scp-jp.github.io/files/util/main/styles/sigma-9.min.css",
  ],
  ["ko", "scpko", "https://scpko.wikidot.com/component:theme/code/1"],
  ["pl", "scp-pl", null],
  [
    "pt-br",
    "scp-pt-br",
    "https://scp-pt-br.wdfiles.com/local--code/theme:site/1",
  ],
  ["th", "scp-th", "https://scp-th.wikidot.com/component:theme/code/1"],
  [
    "ua",
    "scp-ukrainian",
    "https://scp-ukrainian.wikidot.com/component:theme/code/1",
  ],
  ["vn", "scp-vn", "https://scp-vn.wdfiles.com/local--code/theme:site"],
  [
    "zh-tr",
    "scp-zh-tr",
    "https://scp-zh-tr.wdfiles.com/local--code/theme:site/1",
  ],
];

const freeze = (value) => {
  if (value && typeof value === "object" && !Object.isFrozen(value)) {
    for (const child of Object.values(value)) freeze(child);
    Object.freeze(value);
  }
  return value;
};

export function canonicalizeThemeUrl(sourceUrl, siteUnix) {
  if (typeof sourceUrl !== "string" || sourceUrl.trim() === "") {
    throw new Error("theme source URL must be a non-empty string");
  }
  const base = `https://${siteUnix}.wdfiles.com/`;
  const parsed = new URL(sourceUrl, base);
  if (
    parsed.username ||
    parsed.password ||
    parsed.port ||
    parsed.protocol !== "https:"
  ) {
    throw new Error(`unsupported theme source URL: ${sourceUrl}`);
  }
  const absolute = parsed.href;
  const redirected = REDIRECTED_THEME_URLS[absolute];
  if (redirected) return redirected;
  if (parsed.hostname.endsWith(".wikidot.com")) {
    throw new Error(
      `theme source URL did not match a retained Wikidot redirect: ${sourceUrl}`,
    );
  }
  if (!parsed.hostname.endsWith(".wdfiles.com")) return absolute;
  const match = /^\/local--code\/([^/]+)(\/.*)?$/u.exec(parsed.pathname);
  if (!match) return absolute;
  const page = encodeURIComponent(decodeURIComponent(match[1]));
  return `https://${parsed.hostname}/local--code/${page}${match[2] ?? ""}`;
}

export const BRANCH_THEME_CONFIGS = freeze(
  RAW_BRANCH_THEME_CONFIGS.map(([code, siteUnix, sourceUrl]) => {
    const theme =
      sourceUrl === null
        ? { type: "custom", css: SCP_PL_CUSTOM_CSS }
        : { type: "external", url: canonicalizeThemeUrl(sourceUrl, siteUnix) };
    return { code, siteUnix, sourceUrl, theme };
  }),
);

export function buildThemePlan(configs = BRANCH_THEME_CONFIGS) {
  if (
    !Array.isArray(configs) ||
    configs.length !== OFFICIAL_WIKIDOT_BRANCHES.length
  ) {
    throw new Error(
      `branch theme plan must contain exactly ${OFFICIAL_WIKIDOT_BRANCHES.length} configurations`,
    );
  }
  const seen = new Set();
  const officialSites = new Set(
    OFFICIAL_WIKIDOT_BRANCHES.map((branch) => branch.siteUnix),
  );
  return configs.map((config) => {
    if (
      !config ||
      typeof config.siteUnix !== "string" ||
      !officialSites.has(config.siteUnix) ||
      seen.has(config.siteUnix)
    ) {
      throw new Error(
        "branch theme plan contains an invalid or duplicate site",
      );
    }
    seen.add(config.siteUnix);
    if (config.theme?.type === "external") {
      const canonical = canonicalizeThemeUrl(config.sourceUrl, config.siteUnix);
      if (canonical !== config.theme.url) {
        throw new Error(`theme URL is not canonical for ${config.siteUnix}`);
      }
    } else if (
      config.siteUnix !== "scp-pl" ||
      config.theme?.type !== "custom" ||
      config.theme.css !== SCP_PL_CUSTOM_CSS
    ) {
      throw new Error(`invalid theme configuration for ${config.siteUnix}`);
    }
    return {
      code: config.code,
      site: config.siteUnix,
      category: CATEGORY,
      theme: { ...config.theme },
    };
  });
}

export function parseArgs(argv, env = process.env) {
  const args = {
    apply: false,
    rpcUrl: env.WIKIDOT_VERIFY_RPC_URL ?? DEFAULT_RPC_URL,
    sessionToken: env.DEEPWELL_SESSION_TOKEN ?? null,
    sessionFile: null,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const next = () => {
      index += 1;
      if (index >= argv.length) throw new Error(`${arg} requires a value`);
      return argv[index];
    };
    if (arg === "--apply") args.apply = true;
    else if (arg === "--dry-run") args.apply = false;
    else if (arg === "--rpc-url") args.rpcUrl = next();
    else if (arg === "--session-token") args.sessionToken = next();
    else if (arg === "--session-file") args.sessionFile = next();
    else if (arg === "--help" || arg === "-h") return { help: true };
    else throw new Error(`unknown option: ${arg}`);
  }
  return args;
}

async function readSessionToken(args) {
  if (args.sessionToken) return args.sessionToken;
  if (!args.sessionFile) return null;
  const parsed = JSON.parse(await fs.readFile(args.sessionFile, "utf8"));
  return typeof parsed.session_token === "string" && parsed.session_token !== ""
    ? parsed.session_token
    : null;
}

export function createDeepwellRpc({ rpcUrl, sessionToken, fetchImpl = fetch }) {
  return async (method, params) => {
    const url = new URL(rpcUrl);
    if (url.protocol !== "http:" && url.protocol !== "https:") {
      throw new Error("RPC URL must use http or https");
    }
    if (url.protocol === "http:" && !LOOPBACK_RPC_HOSTS.has(url.hostname)) {
      throw new Error("RPC URL must use HTTPS for non-loopback hosts");
    }
    const headers = {
      Authorization: deepwellRpcAuthorization(),
      "Content-Type": "application/json",
    };
    if (sessionToken) headers["X-Deepwell-Session-Token"] = sessionToken;
    const response = await fetchImpl(url.href, {
      method: "POST",
      redirect: "error",
      headers,
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    });
    if (!response.ok) throw new Error(`${method}: RPC HTTP ${response.status}`);
    const body = await response.json();
    if (body.error) throw new Error(`${method}: ${JSON.stringify(body.error)}`);
    return body.result;
  };
}

export async function syncBranchThemes({
  apply = false,
  rpcCallImpl = null,
  configs = BRANCH_THEME_CONFIGS,
} = {}) {
  const plan = buildThemePlan(configs);
  if (!apply) return { dry_run: true, updates: plan };
  if (typeof rpcCallImpl !== "function")
    throw new Error("--apply requires an RPC client");
  const results = [];
  for (const update of plan) {
    const site = await rpcCallImpl("site_get", { site: update.site });
    if (!site || !Number.isInteger(site.site_id)) {
      throw new Error(`site_get did not resolve site '${update.site}'`);
    }
    const category = await rpcCallImpl("category_get", {
      site: site.site_id,
      category: CATEGORY,
    });
    if (!category || !Number.isInteger(category.settings_revision)) {
      throw new Error(
        `category_get did not resolve ${update.site}/${CATEGORY}`,
      );
    }
    const result = await rpcCallImpl("category_update", {
      site: site.site_id,
      category: CATEGORY,
      user_id: -1,
      expected_settings_revision: category.settings_revision,
      theme: update.theme,
      ip_address: IP_ADDRESS,
    });
    results.push({
      site: update.site,
      site_id: site.site_id,
      category: CATEGORY,
      result,
    });
  }
  return { dry_run: false, updates: results };
}

export async function main(argv = process.argv.slice(2)) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(
      "Usage: sync-branch-themes.mjs [--dry-run] [--apply] [--rpc-url URL] [--session-token TOKEN] [--session-file FILE]",
    );
    return 0;
  }
  if (!args.apply) {
    console.log(JSON.stringify(await syncBranchThemes()));
    return 0;
  }
  const sessionToken = await readSessionToken(args);
  if (!sessionToken)
    throw new Error(
      "--apply requires --session-token, --session-file, or DEEPWELL_SESSION_TOKEN",
    );
  const rpcCallImpl = createDeepwellRpc({ rpcUrl: args.rpcUrl, sessionToken });
  console.log(
    JSON.stringify(await syncBranchThemes({ apply: true, rpcCallImpl })),
  );
  return 0;
}

await runCliIfMain(import.meta.url, main);
