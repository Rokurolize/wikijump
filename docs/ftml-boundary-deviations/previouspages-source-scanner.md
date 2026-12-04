# Deviation: PreviousPages source scanner

- Shim: `SITE_UTILITY_MODULE_REGEX` and `expand_site_utility_modules` in `deepwell/src/services/render/site_utility_modules.rs`.
- Reason it lives in Wikijump: `PreviousPages` needs the current site and location, durable move-history rows, viewer membership, live-page permissions, and deleted-page permissions. Those inputs are Wikijump runtime state, not deterministic syntax data available to FTML.
- Why FTML is not yet sufficient: the pinned FTML module catalog has no typed `PreviousPages` rule, and FTML's generic unknown-module path cannot preserve a closer-free application-provided module for Deepwell runtime expansion.
- Evidence: this is a Wikijump-native module with no live Wikidot contract. Its behavior is specified in `docs/wikidot-specifications/conformance/modules.json` (`module-previouspages`); public regressions are the PreviousPages cases in `deepwell/tests/page/page_move.rs`.
- FTML backlog decision: keep the bounded Deepwell scanner as application-side runtime debt. It must not parse a body, claim literal-owned source, or exceed the documented 500-row scan bound.
- Migration condition: FTML exposes a typed or caller-registered delayed module boundary that preserves the exact closer-free source span and literal ownership while leaving all site, permission, and move-history evaluation in Wikijump.
- Owner: Rokurolize.
- Review trigger: every FTML pin bump that changes module parsing or adds caller-registered runtime modules.
