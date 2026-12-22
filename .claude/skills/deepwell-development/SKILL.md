---
name: deepwell-development
description: "Use when changing Deepwell code or its internal RPC API, crate boundaries, DB-backed page test budgets, or when bumping the pinned FTML revision or editing FTML boundary deviations."
---

# Deepwell development

- **FTML pin bumps and boundary deviations:** Bump the `ftml` pin with `node scripts/bump-ftml-pin.mjs <40-char-sha>|--latest [--check] [--dry-run]`. Validate `docs/ftml-boundary-deviations/deviations.json` and pin-bump tooling with `node --test .github/tests/ftml-boundary-deviations.test.mjs .github/tests/bump-ftml-pin.test.mjs`.
- **Deepwell API:** Read `deepwell/README.md` before changing code across the internal API boundary.
- **Deepwell crate boundaries:** Keep `deepwell-render` zero-DB and zero-async (no `sea-orm`, `tokio`, or network/storage dependencies) and place SeaORM entities and shared domain types in `deepwell-models`. Export shared items as `pub` (not `pub(crate)`) when consumed across workspace crates such as `deepwell` or its integration tests.
- **Deepwell test timeout budget:** Keep each DB-backed `page` integration test well under the 15s default timeout in `deepwell/.config/nextest.toml` across 12 parallel shards in `scripts/preflight.sh --final` (split heavy cases rather than stacking them).
