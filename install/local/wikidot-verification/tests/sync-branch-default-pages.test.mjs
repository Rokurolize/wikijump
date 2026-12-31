import assert from "node:assert/strict";
import test from "node:test";

import { OFFICIAL_WIKIDOT_BRANCHES } from "../scripts/official-branches.mjs";
import { createDeepwellRpc, parseArgs } from "../scripts/sync-branch-themes.mjs";
import {
  BRANCH_DEFAULT_PAGES,
  VERIFIED_BRANCH_DEFAULT_PAGE,
  buildDefaultPagePlan,
  syncBranchDefaultPages,
} from "../scripts/sync-branch-default-pages.mjs";

test("the plan covers all 17 official branches with their verified home page", () => {
  assert.equal(VERIFIED_BRANCH_DEFAULT_PAGE, "main");
  assert.equal(BRANCH_DEFAULT_PAGES.length, 17);
  assert.deepEqual(
    BRANCH_DEFAULT_PAGES.map((config) => config.site),
    OFFICIAL_WIKIDOT_BRANCHES.map((branch) => branch.siteUnix),
  );
  const plan = buildDefaultPagePlan();
  assert.equal(plan.length, 17);
  assert.equal(new Set(plan.map((item) => item.site)).size, 17);
  assert.ok(plan.some((item) => item.site === "scp-wiki"));
  for (const item of plan) {
    assert.equal(item.default_page, "main");
  }
});

test("buildDefaultPagePlan rejects incomplete, duplicate, or foreign sites", () => {
  assert.throws(() => buildDefaultPagePlan([]), /exactly 17/u);
  assert.throws(
    () => buildDefaultPagePlan([...BRANCH_DEFAULT_PAGES, BRANCH_DEFAULT_PAGES[0]]),
    /exactly 17/u,
  );
  assert.throws(
    () =>
      buildDefaultPagePlan(
        BRANCH_DEFAULT_PAGES.map((config, index) =>
          index === 0 ? { ...config, site: "scpaiueouiuiuiui" } : config,
        ),
      ),
    /invalid or duplicate/u,
  );
  assert.throws(
    () =>
      buildDefaultPagePlan(
        BRANCH_DEFAULT_PAGES.map((config, index) =>
          index === 0 ? { ...config, site: BRANCH_DEFAULT_PAGES[1].site } : config,
        ),
      ),
    /invalid or duplicate/u,
  );
  assert.throws(
    () =>
      buildDefaultPagePlan(
        BRANCH_DEFAULT_PAGES.map((config, index) =>
          index === 0 ? { ...config, default_page: "" } : config,
        ),
      ),
    /invalid or duplicate/u,
  );
});

test("dry-run builds the complete plan without invoking an RPC client", async () => {
  let calls = 0;
  const result = await syncBranchDefaultPages({
    rpcCallImpl: async () => {
      calls += 1;
      return null;
    },
  });
  assert.equal(result.dry_run, true);
  assert.equal(result.updates.length, 17);
  assert.equal(calls, 0);
});

test("apply updates only sites whose default page differs and skips already synced sites", async () => {
  const calls = [];
  const result = await syncBranchDefaultPages({
    apply: true,
    rpcCallImpl: async (method, params) => {
      calls.push({ method, params });
      if (method === "site_get") {
        const slug = params.site;
        return {
          site_id: 100 + calls.length,
          slug,
          default_page: slug === "scp-wiki" ? "main" : "start",
          settings_revision: 9,
        };
      }
      return { default_page: params.default_page, settings_revision: 10 };
    },
  });
  assert.equal(result.dry_run, false);
  assert.equal(result.updates.length, 17);
  assert.equal(calls.filter((call) => call.method === "site_get").length, 17);
  assert.equal(calls.filter((call) => call.method === "site_update").length, 16);
  for (const update of result.updates) {
    assert.equal(update.default_page, "main");
    assert.equal(
      update.status,
      update.site === "scp-wiki" ? "unchanged" : "updated",
    );
  }
  const updates = calls.filter((call) => call.method === "site_update");
  for (const call of updates) {
    assert.equal(call.params.user_id, -1);
    assert.equal(call.params.default_page, "main");
    assert.equal(call.params.expected_settings_revision, 9);
    assert.equal(call.params.ip_address, "127.0.0.1");
    assert.ok(Number.isInteger(call.params.site));
  }
});

test("apply is idempotent when every site already has default_page main", async () => {
  const calls = [];
  const result = await syncBranchDefaultPages({
    apply: true,
    rpcCallImpl: async (method, params) => {
      calls.push(method);
      return {
        site_id: 1,
        slug: params.site,
        default_page: "main",
        settings_revision: 3,
      };
    },
  });
  assert.deepEqual(calls, Array(17).fill("site_get"));
  assert.equal(result.updates.length, 17);
  assert.ok(result.updates.every((update) => update.status === "unchanged"));
});

test("apply fails closed when site lookup is incomplete or the RPC client is missing", async () => {
  await assert.rejects(
    syncBranchDefaultPages({ apply: true, rpcCallImpl: async () => null }),
    /site_get did not resolve/u,
  );
  let call = 0;
  await assert.rejects(
    syncBranchDefaultPages({
      apply: true,
      rpcCallImpl: async () => {
        call += 1;
        return call === 1
          ? { site_id: 7, slug: "scp-wiki", default_page: "start" }
          : null;
      },
    }),
    /site_get did not resolve/u,
  );
  await assert.rejects(
    syncBranchDefaultPages({
      apply: true,
      rpcCallImpl: async () => ({
        site_id: 7,
        slug: "scp-wiki-cn",
        default_page: "start",
        settings_revision: 3,
      }),
    }),
    /site_get did not resolve/u,
  );
  await assert.rejects(
    syncBranchDefaultPages({ apply: true }),
    /requires an RPC client/u,
  );
});

test("CLI defaults to dry-run and requires explicit apply", () => {
  assert.equal(parseArgs([]).apply, false);
  assert.equal(parseArgs(["--dry-run"]).apply, false);
  assert.equal(
    parseArgs([
      "--apply",
      "--rpc-url",
      "https://deepwell.example/jsonrpc",
      "--session-token",
      "token",
    ]).apply,
    true,
  );
  assert.throws(() => parseArgs(["--unknown"]), /unknown option/u);
});

test("the authenticated RPC adapter sends session updates through site_update", async () => {
  const previous = process.env.DEEPWELL_RPC_TOKEN;
  process.env.DEEPWELL_RPC_TOKEN = "a".repeat(64);
  try {
    const requests = [];
    const rpc = createDeepwellRpc({
      rpcUrl: "http://127.0.0.1:2747/jsonrpc",
      sessionToken: "session",
      fetchImpl: async (url, options) => {
        requests.push({ url, options });
        const body = JSON.parse(options.body);
        const result =
          body.method === "site_get"
            ? {
                site_id: 1,
                slug: body.params.site,
                default_page: "start",
                settings_revision: 4,
              }
            : { default_page: "main", settings_revision: 5 };
        return { ok: true, json: async () => ({ result }) };
      },
    });
    const result = await syncBranchDefaultPages({
      apply: true,
      rpcCallImpl: rpc,
    });
    assert.equal(result.updates.length, 17);
    assert.equal(result.updates[0].status, "updated");
    assert.equal(requests.length, 34);
    assert.equal(requests[0].options.headers["X-Deepwell-Session-Token"], "session");
    assert.equal(
      requests[0].options.headers.Authorization,
      `Bearer ${"a".repeat(64)}`,
    );
    assert.equal(JSON.parse(requests[0].options.body).method, "site_get");
    const update = JSON.parse(requests[1].options.body);
    assert.equal(update.method, "site_update");
    assert.deepEqual(update.params, {
      site: 1,
      user_id: -1,
      expected_settings_revision: 4,
      default_page: "main",
      ip_address: "127.0.0.1",
    });
  } finally {
    if (previous === undefined) delete process.env.DEEPWELL_RPC_TOKEN;
    else process.env.DEEPWELL_RPC_TOKEN = previous;
  }
});
