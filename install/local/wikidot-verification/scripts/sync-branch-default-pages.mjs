#!/usr/bin/env node

import fs from "node:fs/promises";

import { runCliIfMain } from "../src/cli-entry.mjs";
import { OFFICIAL_WIKIDOT_BRANCHES } from "./official-branches.mjs";
import { createDeepwellRpc, parseArgs } from "./sync-branch-themes.mjs";

const IP_ADDRESS = "127.0.0.1";

export const VERIFIED_BRANCH_DEFAULT_PAGE = "main";

export const BRANCH_DEFAULT_PAGES = Object.freeze(
  OFFICIAL_WIKIDOT_BRANCHES.map(({ code, siteUnix }) => ({
    code,
    site: siteUnix,
    default_page: VERIFIED_BRANCH_DEFAULT_PAGE,
  })),
);

export function buildDefaultPagePlan(configs = BRANCH_DEFAULT_PAGES) {
  if (
    !Array.isArray(configs) ||
    configs.length !== OFFICIAL_WIKIDOT_BRANCHES.length
  ) {
    throw new Error(
      `branch default-page plan must contain exactly ${OFFICIAL_WIKIDOT_BRANCHES.length} configurations`,
    );
  }
  const officialSites = new Set(
    OFFICIAL_WIKIDOT_BRANCHES.map((branch) => branch.siteUnix),
  );
  const seen = new Set();
  return configs.map((config) => {
    if (
      !config ||
      typeof config.site !== "string" ||
      !officialSites.has(config.site) ||
      seen.has(config.site) ||
      typeof config.default_page !== "string" ||
      config.default_page.trim() === ""
    ) {
      throw new Error(
        "branch default-page plan contains an invalid or duplicate site",
      );
    }
    seen.add(config.site);
    return {
      code: config.code,
      site: config.site,
      default_page: config.default_page,
    };
  });
}

export async function syncBranchDefaultPages({
  apply = false,
  rpcCallImpl = null,
  configs = BRANCH_DEFAULT_PAGES,
} = {}) {
  const plan = buildDefaultPagePlan(configs);
  if (!apply) return { dry_run: true, updates: plan };
  if (typeof rpcCallImpl !== "function")
    throw new Error("--apply requires an RPC client");
  const results = [];
  for (const update of plan) {
    const response = await rpcCallImpl("site_get", { site: update.site });
    const site = response?.site ?? response;
    if (
      !site ||
      !Number.isInteger(site.site_id) ||
      !Number.isInteger(site.settings_revision) ||
      site.slug !== update.site
    ) {
      throw new Error(`site_get did not resolve site '${update.site}'`);
    }
    if (site.default_page === update.default_page) {
      results.push({
        site: update.site,
        site_id: site.site_id,
        default_page: update.default_page,
        status: "unchanged",
      });
      continue;
    }
    const result = await rpcCallImpl("site_update", {
      site: site.site_id,
      user_id: -1,
      expected_settings_revision: site.settings_revision,
      default_page: update.default_page,
      ip_address: IP_ADDRESS,
    });
    results.push({
      site: update.site,
      site_id: site.site_id,
      default_page: update.default_page,
      status: "updated",
      result: {
        default_page: result?.default_page ?? null,
        settings_revision: result?.settings_revision ?? null,
      },
    });
  }
  return { dry_run: false, updates: results };
}

async function readSessionToken(args) {
  if (args.sessionToken) return args.sessionToken;
  if (!args.sessionFile) return null;
  const parsed = JSON.parse(await fs.readFile(args.sessionFile, "utf8"));
  return typeof parsed.session_token === "string" && parsed.session_token !== ""
    ? parsed.session_token
    : null;
}

export async function main(argv = process.argv.slice(2)) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log(
      "Usage: sync-branch-default-pages.mjs [--dry-run] [--apply] [--rpc-url URL] [--session-token TOKEN] [--session-file FILE]",
    );
    return 0;
  }
  if (!args.apply) {
    console.log(JSON.stringify(await syncBranchDefaultPages()));
    return 0;
  }
  const sessionToken = await readSessionToken(args);
  if (!sessionToken)
    throw new Error(
      "--apply requires --session-token, --session-file, or DEEPWELL_SESSION_TOKEN",
    );
  const rpcCallImpl = createDeepwellRpc({ rpcUrl: args.rpcUrl, sessionToken });
  console.log(
    JSON.stringify(await syncBranchDefaultPages({ apply: true, rpcCallImpl })),
  );
  return 0;
}

await runCliIfMain(import.meta.url, main);
