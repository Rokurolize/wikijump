import assert from "node:assert/strict";
import test from "node:test";

import {
  BRANCH_THEME_CONFIGS,
  SCP_PL_CUSTOM_CSS,
  buildThemePlan,
  canonicalizeThemeUrl,
  createDeepwellRpc,
  parseArgs,
  syncBranchThemes,
} from "../scripts/sync-branch-themes.mjs";

const OFFICIAL_CODES = [
  "cn",
  "cs",
  "de",
  "en",
  "es",
  "fr",
  "id",
  "int",
  "it",
  "jp",
  "ko",
  "pl",
  "pt-br",
  "th",
  "ua",
  "vn",
  "zh-tr",
];

test("the branch manifest covers every official branch with canonical theme settings", () => {
  assert.deepEqual(
    BRANCH_THEME_CONFIGS.map((config) => config.code),
    OFFICIAL_CODES,
  );
  const plan = buildThemePlan();
  assert.equal(plan.length, 17);
  assert.equal(new Set(plan.map((item) => item.site)).size, 17);
  for (const item of plan) {
    assert.equal(item.category, "_default");
    if (item.site === "scp-pl") {
      assert.deepEqual(item.theme, { type: "custom", css: SCP_PL_CUSTOM_CSS });
      assert.equal(item.theme.css.match(/@import url\(/gu)?.length, 2);
    } else {
      assert.equal(item.theme.type, "external");
      assert.equal(item.theme.url.startsWith("https://"), true);
      assert.equal(item.theme.url.includes(".wikidot.com"), false);
    }
  }
});

test("redirected Wikidot theme URLs canonicalize to their final WDFiles URLs", () => {
  const cases = [
    [
      "https://lafundacionscp.wikidot.com/component:theme/code/1",
      "https://lafundacionscp.wdfiles.com/local--code/component%3Atheme/1",
    ],
    [
      "https://scp-id.wikidot.com/local--code/theme:site/1",
      "https://scp-id.wdfiles.com/local--code/theme%3Asite/1",
    ],
    [
      "/local--code/theme:site/1",
      "https://scp-id.wdfiles.com/local--code/theme%3Asite/1",
    ],
    [
      "https://scpko.wikidot.com/component:theme/code/1",
      "https://scpko.wdfiles.com/local--code/component%3Atheme/1",
    ],
    [
      "https://scp-th.wikidot.com/component:theme/code/1",
      "https://scp-th.wdfiles.com/local--code/component%3Atheme/1",
    ],
    [
      "https://scp-ukrainian.wikidot.com/component:theme/code/1",
      "https://scp-ukrainian.wdfiles.com/local--code/component%3Atheme/1",
    ],
    [
      "https://scp-cs.wdfiles.com/local--code/component:theme/1",
      "https://scp-cs.wdfiles.com/local--code/component%3Atheme/1",
    ],
  ];
  for (const [source, expected] of cases) {
    const site = expected.match(/^https:\/\/([^.]+)/u)[1];
    assert.equal(canonicalizeThemeUrl(source, site), expected, source);
  }
  assert.throws(
    () =>
      canonicalizeThemeUrl(
        "https://unknown.wikidot.com/component:theme/code/1",
        "unknown",
      ),
    /retained Wikidot redirect/u,
  );
  assert.throws(
    () => canonicalizeThemeUrl("http://scp-cs.wdfiles.com/theme.css", "scp-cs"),
    /unsupported/u,
  );
});

test("dry-run builds the complete plan without invoking an RPC client", async () => {
  let calls = 0;
  const result = await syncBranchThemes({
    rpcCallImpl: async () => {
      calls += 1;
      return null;
    },
  });
  assert.equal(result.dry_run, true);
  assert.equal(result.updates.length, 17);
  assert.equal(calls, 0);
});

test("apply updates only each branch _default category with its current revision", async () => {
  const calls = [];
  const result = await syncBranchThemes({
    apply: true,
    rpcCallImpl: async (method, params) => {
      calls.push({ method, params });
      if (method === "site_get") return { site_id: 100 + calls.length };
      if (method === "category_get") return { settings_revision: 9 };
      return { updated: true };
    },
  });
  assert.equal(result.dry_run, false);
  assert.equal(result.updates.length, 17);
  assert.equal(calls.length, 51);
  const plan = buildThemePlan();
  for (let index = 0; index < calls.length; index += 3) {
    assert.equal(calls[index].method, "site_get");
    assert.equal(calls[index + 1].method, "category_get");
    assert.equal(calls[index + 2].method, "category_update");
    assert.equal(calls[index + 1].params.category, "_default");
    assert.equal(calls[index + 2].params.category, "_default");
    assert.equal(calls[index + 2].params.expected_settings_revision, 9);
    assert.equal(calls[index + 2].params.user_id, -1);
    assert.deepEqual(calls[index + 2].params.theme, plan[index / 3].theme);
  }
});

test("apply fails closed when site or category lookup is incomplete", async () => {
  await assert.rejects(
    syncBranchThemes({
      apply: true,
      configs: BRANCH_THEME_CONFIGS,
      rpcCallImpl: async () => null,
    }),
    /site_get did not resolve/u,
  );
  let call = 0;
  await assert.rejects(
    syncBranchThemes({
      apply: true,
      rpcCallImpl: async () => {
        call += 1;
        return call === 1 ? { site_id: 7 } : null;
      },
    }),
    /category_get did not resolve/u,
  );
  await assert.rejects(
    syncBranchThemes({ apply: true }),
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

test("the RPC adapter is tested with an in-memory response and never reaches the network", async () => {
  const previous = process.env.DEEPWELL_RPC_TOKEN;
  process.env.DEEPWELL_RPC_TOKEN = "a".repeat(64);
  try {
    const requests = [];
    const rpc = createDeepwellRpc({
      rpcUrl: "http://127.0.0.1:2747/jsonrpc",
      sessionToken: "session",
      fetchImpl: async (url, options) => {
        requests.push({ url, options });
        return { ok: true, json: async () => ({ result: { accepted: true } }) };
      },
    });
    assert.deepEqual(await rpc("site_get", { site: "scp-wiki" }), {
      accepted: true,
    });
    assert.equal(requests.length, 1);
    assert.equal(
      requests[0].options.headers["X-Deepwell-Session-Token"],
      "session",
    );
    assert.equal(JSON.parse(requests[0].options.body).method, "site_get");
    await assert.rejects(
      createDeepwellRpc({
        rpcUrl: "http://public.example/jsonrpc",
        sessionToken: "session",
      })("site_get", {}),
      /HTTPS for non-loopback/u,
    );
    const failed = createDeepwellRpc({
      rpcUrl: "http://127.0.0.1:2747/jsonrpc",
      fetchImpl: async () => ({
        ok: false,
        status: 503,
        json: async () => ({}),
      }),
    });
    await assert.rejects(failed("site_get", {}), /RPC HTTP 503/u);
    const errored = createDeepwellRpc({
      rpcUrl: "http://127.0.0.1:2747/jsonrpc",
      fetchImpl: async () => ({
        ok: true,
        json: async () => ({ error: { message: "nope" } }),
      }),
    });
    await assert.rejects(errored("site_get", {}), /nope/u);
  } finally {
    if (previous === undefined) delete process.env.DEEPWELL_RPC_TOKEN;
    else process.env.DEEPWELL_RPC_TOKEN = previous;
  }
});
