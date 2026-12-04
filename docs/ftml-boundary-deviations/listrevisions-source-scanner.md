# Deviation: ListRevisions source scanner

- Shim: `expand_list_revisions_modules` in `deepwell/src/services/render/list_revisions.rs`, invoked from the runtime-module expansion chain in `deepwell/src/services/render/runtime_modules.rs`.
- Reason it lives in Wikijump: `ListRevisions` needs the current site, revision storage, current page visibility, viewer identity, and URL pagination state. Those inputs are Wikijump runtime state, not deterministic syntax data available to FTML.
- Why FTML is not yet sufficient: the pinned FTML module catalog has no typed `ListRevisions` rule, and FTML's generic unknown-module path cannot preserve the exact invocation and body span for a caller-executed query module.
- Evidence: this is a Wikijump-native module with no live Wikidot contract. Its behavior is specified in `docs/wikidot-specifications/conformance/modules.json` (`module-listrevisions`); public regressions are the ListRevisions cases in `deepwell/tests/page/page_modules.rs`.
- FTML backlog decision: keep the bounded Deepwell scanner as application-side runtime debt. It must not exceed the documented 5,000-candidate scan bound, execute nested ListRevisions invocations, or claim literal-owned source.
- Migration condition: FTML exposes a typed or caller-registered delayed module boundary that preserves the exact source span, body, literal ownership, and malformed-invocation behavior while leaving all revision query and permission evaluation in Wikijump.
- Owner: Rokurolize.
- Review trigger: every FTML pin bump that changes module parsing or adds caller-registered runtime modules.
