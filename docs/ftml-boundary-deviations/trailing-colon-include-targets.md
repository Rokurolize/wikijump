# Include target compatibility

## Deviation: normalize trailing-colon include targets

- Shim: `normalize_trailing_colon_include_targets` and `strip_trailing_colon_include_target` in `deepwell/src/services/render/include_resolution.rs`, applied at the head of `expand_malformed_include_targets`.
- Reason it lives in Wikijump: include source fetching, cross-site resolution, and missing-include policy are Wikijump-owned per `docs/ftml-boundary.md`. The rewrite normalizes the raw target before the FTML include scan so lookup and missing-include messages use the Wikidot-normalized page name.
- Why FTML is not yet sufficient: the pinned FTML `PageRef::parse_include` normalizer merges all-but-last colons into dashes before stripping leading and trailing colons. A trailing colon therefore steals the category separator and changes the stored slug. Slice 2a adds typed include scanning, revisions, and sections; it does not move malformed-target expansion or missing-include display policy into FTML.
- Pinned implementation: Wikijump's `bb4c1033a68a` pin and FTML commit `647c13619bc4` retain this page-reference normalization behavior, so neither pin makes the Wikijump rewrite redundant.
- Evidence: issue #2354 and the attributed Wikidot corpus source `en/pages/theme:turbo-vision/source.wikidot.txt` record include targets ending in a colon.
- Migration condition: remove this shim when the pinned FTML include parser preserves the category separator for targets ending in one or more colons and missing-include output uses the normalized page name; retain the include and missing-target regression tests.

## Deviation: reject revision-pinned includes in the Wikidot layout

- Shim: `include_target_has_revision` in `deepwell/src/services/render/include_resolution.rs`, applied by `include_scan` while FTML collects include occurrences.
- Reason it lives in Wikijump: FTML's typed include parser recognizes `@rev=N` for the Wikijump layout, while Wikidot treats that syntax as ordinary target text. The scan predicate preserves the layout boundary before source lookup or application.
- Migration condition: remove the predicate when FTML's layout-aware include scan excludes revision directives in the Wikidot layout while preserving them in the Wikijump layout.
