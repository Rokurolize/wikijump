# Deviation: BrokenRedirects source scanner

- Shim: `BROKEN_REDIRECTS_MODULE_REGEX` and `RenderService::expand_broken_redirects_modules` in `deepwell/src/services/render/link_modules.rs`.
- Reason it lives in Wikijump: `BrokenRedirects` needs the current site, redirect connection graph, viewer membership, and source/target page permissions. Those inputs are Wikijump runtime state, not deterministic syntax data available to FTML.
- Why FTML is not yet sufficient: the pinned FTML module catalog has no typed `BrokenRedirects` rule, and FTML's generic unknown-module path cannot preserve a closer-free application-provided module for Deepwell runtime expansion.
- Evidence: this is a Wikijump-native module with no live Wikidot contract. Its behavior is specified in `docs/wikidot-specifications/conformance/modules.json` (`module-brokenredirects`); public regressions are the BrokenRedirects cases in `deepwell/tests/page/page_modules.rs`.
- FTML backlog decision: keep the bounded Deepwell scanner as application-side runtime debt. It must not parse a body, claim literal-owned source, or exceed the documented 10,000-row scan bound.
- Migration condition: FTML exposes a typed or caller-registered delayed module boundary that preserves the exact closer-free source span and literal ownership while leaving all site, permission, and connection-graph evaluation in Wikijump.
- Owner: Rokurolize.
- Review trigger: every FTML pin bump that changes module parsing or adds caller-registered runtime modules.
