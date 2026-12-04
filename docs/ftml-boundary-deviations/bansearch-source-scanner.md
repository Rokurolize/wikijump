# Deviation: BanSearch source scanner

- Shim: `expand_ban_search_modules` in `deepwell/src/services/render/runtime_modules/ban_search.rs` and its call from `expand_secondary_runtime_modules` in `deepwell/src/services/render/runtime_modules.rs`.
- Reason it lives in Wikijump: the module is a Wikijump-native transparency control whose placement must interact with Deepwell connector behavior, localization, and generated trusted HTML rather than becoming an FTML rendering primitive.
- Why FTML is not yet sufficient: FTML has no injectable runtime-module owner for a native connector form, and the behavioral contract deliberately keeps all user state and audit mutation outside initial rendering. FTML recognition would add a second parser without owning any behavior.
- Evidence: this is a Wikijump-native module with no live Wikidot contract. Its behavior is specified in `docs/wikidot-specifications/conformance/modules.json` (`module-bansearch`); public regressions are the BanSearch cases in `deepwell/tests/ban_search.rs`.
- FTML backlog decision: accepted as Wikijump-side runtime-module debt under the same source-scanner pattern as the other native site-utility modules. No FTML typed rule should be added unless FTML grows an injectable native module boundary.
- Migration condition: FTML can represent this exact own-line, strict-argument, no-body native form while Deepwell retains ownership of connector behavior and output integration.
- Owner: Wikijump module-runtime maintainers.
- Review trigger: any FTML runtime-module architecture change or module-parser migration.
