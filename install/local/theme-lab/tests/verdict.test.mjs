import assert from "node:assert/strict";
import test from "node:test";

import {
  buildVerdict,
  expandVerdict,
  issuesFromSelectorDiagnosis,
  issuesFromPreview,
  issuesFromTorture,
  issuesFromViewports,
  nextActions,
  styleChangesFromComputed,
} from "../src/verdict.mjs";

test("selector diagnosis maps to ranked issues", () => {
  const issues = issuesFromSelectorDiagnosis({
    missing: [{selector: "#a", reference: 1, candidate: 0}],
    collapsed: [{selector: "#b", reference: 4, candidate: 1}],
    expanded: [{selector: "#c", reference: 1, candidate: 5}],
  });
  assert.deepEqual(
    issues.map((issue) => issue.kind),
    ["missing_selector", "collapsed_selector", "expanded_selector"],
  );
  assert.equal(issues[0].severity, "error");
  assert.equal(issues[2].severity, "warn");
});

test("torture and viewport issues map", () => {
  const rating = issuesFromTorture({issues: [{severity: "error", kind: "new_viewport_overflow", component: "rating", viewport: "mobile", before_px: 0, after_px: 4.3, element_rect: {right: 394.3}, computed: {overflowX: "visible"}}]})[0];
  assert.equal(rating.element_rect.right, 394.3);
  assert.equal(rating.computed.overflowX, "visible");
  assert.equal(
    issuesFromTorture({issues: [{severity: "error", kind: "became_invisible", component: "table", viewport: "mobile"}]})[0]
      .kind,
    "became_invisible",
  );
  assert.equal(issuesFromViewports({mobile: {document_overflow_px: 83}})[0].kind, "viewport_overflow");
  assert.equal(issuesFromViewports({mobile: {document_overflow_px: 2}})[0].severity, "error");
  // Sub-pixel full-bleed rounding (a 1px document overflow or a fractional
  // viewport escape) is tolerated; real overflow still fails.
  assert.equal(issuesFromViewports({mobile: {document_overflow_px: 1}}).length, 0);
  assert.equal(issuesFromViewports({mobile: {viewport_escape_px: 0.5}}).length, 0);
  assert.equal(issuesFromViewports({mobile: {document_overflow_px: 0}}).length, 0);
  const overflow = issuesFromViewports({mobile: {document_overflow_px: 83, overflow_sources: [{selector: ".hero", overflow_px: 83}]}})[0];
  assert.equal(overflow.overflow_sources[0].selector, ".hero");
  assert.equal(nextActions([overflow])[0].overflow_sources[0].selector, ".hero");
  assert.equal(issuesFromViewports({mobile: {viewport_escape_px: 9}}, {mobile: {viewport_escape_px: 9}}).length, 0);
  assert.equal(issuesFromViewports({mobile: {viewport_escape_px: 10}}, {mobile: {viewport_escape_px: 9}}).length, 0);
  const worsened = issuesFromViewports({mobile: {viewport_escape_px: 11}}, {mobile: {viewport_escape_px: 9}})[0];
  assert.equal(worsened.kind, "viewport_overflow");
  assert.equal(worsened.baseline_overflow_px, 9);
});

test("unresolved Wikidot includes become actionable preview errors", () => {
  const preview = {
    unresolved_includes: [
      {page: "component:theme-squares", message: 'Included page "component:theme-squares" does not exist (create it now)'},
    ],
  };
  const issues = issuesFromPreview(preview);
  assert.deepEqual(issues, [{
    severity: "error",
    kind: "unresolved_include",
    include: "component:theme-squares",
    evidence: 'Included page "component:theme-squares" does not exist (create it now)',
  }]);
  const verdict = buildVerdict({preview});
  assert.equal(verdict.port_decision.verdict, "fail");
  assert.deepEqual(verdict.next_actions, [{
    kind: "resolve_candidate_include",
    include: "component:theme-squares",
    evidence: {preview_error: issues[0].evidence},
  }]);
});

test("site-not-found includes become actionable preview errors", () => {
  const preview = {
    unresolved_includes: [
      {site: "missing-theme-site", message: "Site missing-theme-site cannot be found."},
    ],
  };
  const issues = issuesFromPreview(preview);
  assert.deepEqual(issues, [{
    severity: "error",
    kind: "unresolved_include",
    include: "missing-theme-site",
    evidence: "Site missing-theme-site cannot be found.",
  }]);
  const verdict = buildVerdict({preview});
  assert.equal(verdict.port_decision.verdict, "fail");
});

test("style changes are truncated", () => {
  const rows = Array.from({length: 5}, (_, index) => ({anchor: `a${index}`, property: "width"}));
  assert.equal(styleChangesFromComputed({top: rows}, 2).length, 2);
});

test("next actions carry selector, overflow, asset, and inactive media evidence", () => {
  const actions = nextActions(
    [
      {kind: "missing_selector", selector: ".foreign-rate", reference: 1, candidate: 0, suggested_candidate: {selector: ".page-rate-widget-box", confidence: 0.9}},
      {kind: "new_component_overflow", component: "tabview", viewport: "mobile", before_px: 0, after_px: 43},
      {kind: "candidate_asset_missing", asset: "logo.png"},
    ],
    [
      {anchor: "#header h1 a", property: "font-family", reference: "serif", candidate: "sans-serif", cascade: {winner: {selector: "#header h1 a", value: "sans-serif"}}},
      {anchor: "#main-content", property: "width", reference: "900px", candidate: "600px", cascade: {winner: {selector: "#main-content", value: "600px"}, media_inactive: [{media: "(min-width: 900px)", selector: "#main-content"}]}},
    ],
  );
  assert.deepEqual(actions.map((action) => action.kind), ["rewrite_selector", "reduce_overflow", "provide_asset", "inspect_inactive_media"]);
  assert.equal(actions[0].evidence.reference_count, 1);
  assert.equal(actions[1].evidence.after_px, 43);
  assert.equal(actions[3].evidence.winner.selector, "#main-content");
  assert.equal(actions[3].evidence.media_inactive[0].media, "(min-width: 900px)");
});

test("inactive-media leads on a local-only surface stay in target acceptance", () => {
  const verdict = buildVerdict({
    reference: {
      diagnosis: {missing: [], collapsed: [], expanded: [], missing_count: 0},
      computed_styles: {top: [{
        anchor: "#main-content",
        property: "margin-left",
        reference: "184px",
        candidate: "17rem",
        cascade: {
          winner: {selector: "#main-content", value: "17rem"},
          media_inactive: [{condition: "(max-width: 767px)", selector: "#main-content", value: "5%"}],
        },
      }]},
    },
    viewports: {desktop: {document_overflow_px: 0}, laptop: {document_overflow_px: 0}, tablet: {document_overflow_px: 0}, mobile: {document_overflow_px: 0}},
  });
  assert.equal(verdict.next_actions.length, 0);
  assert.equal(verdict.port_decision.verdict, "pass");
  assert.equal(verdict.resolved_actions, undefined);
  assert.equal(verdict.parity_gate.status, "non_authoritative_target_findings_present");
  assert.equal(verdict.parity_gate.quarantined_count, 1);
  assert.equal(verdict.parity_gate.required_uncertified_count, 0);
  assert.equal(verdict.target_acceptance.status, "warn");
});

test("buildVerdict separates parity conclusions from local target acceptance", () => {
  const fail = buildVerdict({
    reference: {diagnosis: {missing: [{selector: "#a", reference: 1, candidate: 0}], missing_count: 1}},
  });
  assert.equal(fail.port_decision.verdict, "inconclusive");
  assert.equal(fail.issue_count, 1);
  assert.equal(fail.target_acceptance.status, "fail");

  const warn = buildVerdict({
    reference: {diagnosis: {missing: [], collapsed: [], expanded: [], missing_count: 0}, computed_styles: {top: [{anchor: "a", property: "width"}]}},
  });
  assert.equal(warn.port_decision.verdict, "pass");
  assert.equal(warn.style_changes.length, 0);
  assert.equal(warn.target_acceptance.status, "warn");

  const pass = buildVerdict({reference: {diagnosis: {missing: [], collapsed: [], expanded: [], missing_count: 0}}});
  assert.equal(pass.port_decision.verdict, "pass");

  const tortureChange = buildVerdict({torture: {verdict: "pass", changed_component_count: 3, issues: []}});
  assert.equal(tortureChange.port_decision.verdict, "inconclusive");
  assert.equal(tortureChange.top_issues[0].parity_review.surface_ids[0], "unclassified-runtime-surface");
  assert.equal(tortureChange.target_acceptance.status, "warn");
});

test("buildVerdict surfaces torture and reference summaries", () => {
  const verdict = buildVerdict({
    reference: {url: "https://ref/", reference_selector_count: 10, diagnosis: {missing: [], collapsed: [], expanded: [], missing_count: 0, collapsed_count: 0, expanded_count: 0}},
    torture: {verdict: "fail", issue_count: 2, changed_component_count: 1, issues: []},
  });
  assert.equal(verdict.reference.reference_selector_count, 10);
  assert.equal(verdict.torture.verdict, "fail");
});

test("compact verdict retains each viewport's overflow status", () => {
  const verdict = buildVerdict({viewports: {
    desktop: {document_overflow_px: 0},
    laptop: {document_overflow_px: 1},
    tablet: {document_overflow_px: 2},
    mobile: {viewport_escape_px: 0.5},
  }});
  assert.deepEqual(verdict.viewport_status, {
    desktop: {status: "pass", document_overflow_px: 0, decision_authority: "SCP_JP_TARGET_ACCEPTANCE_ONLY"},
    laptop: {status: "pass", document_overflow_px: 1, decision_authority: "SCP_JP_TARGET_ACCEPTANCE_ONLY"},
    tablet: {status: "fail", document_overflow_px: 2, decision_authority: "SCP_JP_TARGET_ACCEPTANCE_ONLY"},
    mobile: {status: "pass", document_overflow_px: 0, viewport_escape_px: 0.5, decision_authority: "SCP_JP_TARGET_ACCEPTANCE_ONLY"},
  });
});

test("viewport acceptance fails only for overflow introduced beyond the target baseline", () => {
  const inherited = buildVerdict({
    viewports: {mobile: {viewport_escape_px: 9}},
    baselineViewports: {mobile: {viewport_escape_px: 9}},
  });
  assert.equal(inherited.viewport_status.mobile.status, "pass");
  assert.equal(inherited.viewport_status.mobile.baseline_viewport_escape_px, 9);
  assert.equal(inherited.target_acceptance.status, "pass");

  const worsened = buildVerdict({
    viewports: {mobile: {viewport_escape_px: 12}},
    baselineViewports: {mobile: {viewport_escape_px: 9}},
  });
  assert.equal(worsened.viewport_status.mobile.status, "fail");
  assert.equal(worsened.target_acceptance.status, "fail");
  assert.equal(worsened.top_issues.find(issue => issue.kind === "viewport_overflow")?.baseline_overflow_px, 9);
});

test("full-bleed sub-pixel overflow is tolerated without hiding real overflow", () => {
  // Paperstack's mobile <hr> divider uses `margin: 2.5em -1.25rem` to bleed
  // edge to edge. At a 390px viewport that full-bleed box lands a fraction of
  // a pixel past each edge, which `collectViewportOverflow` reports as a 1px
  // document overflow plus 0.5px sources. It is a rounding artifact of the
  // faithful upstream rule, not a defect, so it must not fail the viewport or
  // the local target acceptance; real 2px+ overflow still must.
  const rounding = buildVerdict({viewports: {mobile: {
    document_overflow_px: 1,
    viewport_escape_px: 0.5,
    overflow_sources: [{selector: "#page-content > hr", overflow_px: 0.5}],
  }}});
  assert.equal(rounding.issue_count, 0);
  assert.equal(rounding.viewport_status.mobile.status, "pass");
  assert.equal(rounding.port_decision.verdict, "pass");
  assert.equal(rounding.target_acceptance.status, "pass");

  const realOverflow = buildVerdict({viewports: {mobile: {document_overflow_px: 2}}});
  assert.equal(realOverflow.viewport_status.mobile.status, "fail");
  assert.equal(realOverflow.target_acceptance.status, "fail");
  assert.ok(realOverflow.top_issues.some((issue) => issue.kind === "viewport_overflow"));
});

test("interaction failures on uncertified runtime surfaces remain quarantined", () => {
  const verdict = buildVerdict({interactionDiagnostics: {
    tabs: {status: "pass", activated_index: 1, restored_index: 0},
    collapsible: {status: "fail", initial: "folded", after_click: "folded"},
  }});
  assert.equal(verdict.port_decision.verdict, "pass");
  assert.deepEqual(verdict.next_actions, []);
  assert.equal(verdict.target_acceptance.status, "fail");
  assert.equal(verdict.parity_gate.quarantined_count, 1);
  assert.equal(verdict.parity_gate.required_uncertified_count, 0);
  assert.equal(verdict.top_issues[0].parity_review.surface_ids[0], "content.collapsible");
});

test("surface-contract findings on uncertified runtime surfaces do not produce port actions", () => {
  const verdict = buildVerdict({extraIssues: [
    {
      severity: "warn",
      kind: "baseline_responsive_behavior_flattened",
      surface: "shell.header",
      selector: "#header",
      property: "background-size",
      baseline: {desktop: "100px auto", mobile: "calc(5% + 48px) auto"},
      theme: {desktop: "100px 100px", mobile: "100px 100px"},
    },
    {
      severity: "error",
      kind: "surface_viewport_overflow",
      surface: "nav.mobile-top",
      state: "submenu-expanded",
      viewport: "mobile",
      before_px: 0,
      after_px: 13,
      overflow_sources: [{selector: "ul", overflow_px: 13}],
    },
  ]});
  assert.equal(verdict.port_decision.verdict, "pass");
  assert.deepEqual(verdict.next_actions, []);
  assert.equal(verdict.target_acceptance.status, "fail");
  assert.equal(verdict.parity_gate.quarantined_count, 2);
  assert.equal(verdict.parity_gate.required_uncertified_count, 0);
});

test("certified scopes retain actionable surface findings", () => {
  const verdict = buildVerdict({extraIssues: [{
    severity: "error",
    kind: "surface_fixture_missing",
    surface: "page.history.table-dom",
    state: "table-dom",
    viewport: "desktop",
    selector: "tr#revision-row-1",
  }]});
  assert.deepEqual(verdict.next_actions, [{
    kind: "cover_theme_surface",
    surface: "page.history.table-dom",
    state: "table-dom",
    viewport: "desktop",
    selector: "tr#revision-row-1",
  }]);
  assert.equal(verdict.parity_gate.quarantined_count, 0);
});

test("broken candidate page images fail with an asset-backed repair action", () => {
  const verdict = buildVerdict({imageDiagnostics: {
    status: "fail",
    image_count: 2,
    broken: [{src: "https://local.test/logo.png", alt: "SCP logo", selector: "img.logo", natural_width: 0, natural_height: 0}],
  }});
  assert.equal(verdict.port_decision.verdict, "fail");
  assert.deepEqual(verdict.next_actions, [{
    kind: "localize_image",
    asset: "https://local.test/logo.png",
    selector: "img.logo",
    evidence: {alt: "SCP logo", natural_width: 0, natural_height: 0},
  }]);
  assert.equal(verdict.image_diagnostics.broken.length, 1);
});

test("expandVerdict restores full detail", () => {
  const compact = buildVerdict({});
  const expanded = expandVerdict(compact, {issues: [{kind: "x"}], selector_rows: [{selector: "a"}], viewports: {mobile: {overflow_sources: [{selector: ".x"}]}}, surface_contract: {schema: "theme_lab_surface_contract.v1"}});
  assert.equal(expanded.top_issues.length, 1);
  assert.deepEqual(expanded.selector_rows, [{selector: "a"}]);
  assert.equal(expanded.viewport_diagnostics.mobile.overflow_sources[0].selector, ".x");
  assert.equal(expanded.surface_contract_full.schema, "theme_lab_surface_contract.v1");
});


test("overall acceptance combines both dimensions and fails closed", async () => {
  const {overallAcceptance} = await import("../src/verdict.mjs");
  assert.equal(overallAcceptance("pass", "fail"), "fail");
  assert.equal(overallAcceptance("inconclusive", "pass"), "inconclusive");
  assert.equal(overallAcceptance("pass", "pass"), "pass");
  assert.equal(overallAcceptance("warn", "pass"), "warn");
  assert.equal(overallAcceptance("pass", undefined), "inconclusive");
  const localFailure = buildVerdict({interactionDiagnostics: {
    collapsible: {status: "fail", initial: "folded", after_click: "folded"},
  }});
  assert.equal(localFailure.port_decision.verdict, "pass");
  assert.equal(localFailure.target_acceptance.status, "fail");
  assert.equal(localFailure.verdict, "fail");
  assert.equal(localFailure.overall_acceptance.status, "fail");
  assert.equal(buildVerdict().overall_acceptance.status, "pass");
});

test('concrete torture changes retain their surface identity while unknown summaries stay fail closed',()=>{
 const known=buildVerdict({torture:{issues:[],changed_component_count:1,changes:[{component:'table',viewport:'mobile',property:'rect.width',before:120,after:130}]}});
 assert.equal(known.port_decision.verdict,'pass');
 assert.equal(known.target_acceptance.status,'warn');
 assert.equal(known.target_acceptance.findings[0].surface,'content.table');
 assert.equal(known.target_acceptance.findings[0].parity_review.port_conclusion_eligible,false);
 for(const changes of [[],[{component:'unknown'}]])assert.equal(buildVerdict({torture:{issues:[],changed_component_count:1,changes}}).verdict,'inconclusive');
});
