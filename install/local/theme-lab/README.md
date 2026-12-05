# theme-lab

Agent-facing iteration harness for porting foreign SCP-branch themes/CSS to SCP-JP. The objective is edit-to-actionable-verdict latency and information per trial, not Wikijump startup time.

`src/theme-package.mjs` is the canonical package resolver. `tests/theme-port-corpus-contract.test.mjs` is the corpus-level completion contract for representative fixtures, maintenance source sets, foreign-port acceptance evidence, assets, and publication ordering. `scripts/run-tests.mjs` owns the test execution contract; package manifests, preview fixtures, surface contracts, acceptance results, and publication JSON are the machine-readable records.

For a new foreign port, use the package schema and existing foreign package as the executable template: acquire frozen source and assets with provenance, build the representative JP fixture, run offline acceptance with the surface contract, bind the result in machine artifacts, and keep publication separate from local acceptance. Do not infer behavior from historical prose when code, schemas, fixtures, or test expectations disagree with it.

## Measured performance (local dev `scpaiueouiuiuiui`, site 6000003)

| metric | observed |
| --- | ---: |
| CSS edit → selector + computed-style probe | **~11 ms** median |
| wikitext edit → preview DOM (`--syntax-only`) | **~16 ms** median |
| 300-selector diagnostic | **~87 ms** median |
| 11-component × 4-viewport torture corpus | **~123 ms** median |
| 4-viewport layout probe | **~32 ms** |
| desktop screenshot | **~51 ms** median |
| legacy core check before surface-contract phase | **~170 ms** median warm |
| surface-contract phase, representative accepted themes | **~4.2–7.6 s** |
| full FR acceptance with surface contract + 8 visual screenshots | **~7.2 s** |

The EN34 campaign's heavy full acceptance check is profiled separately from the edit loop. After one warm preview, `check --iteration` updates the persistent candidate stylesheet and returns a local reference/cascade verdict. The campaign measured 102 changed-CSS checks across 34 themes; `ports/warm-edit-verdict-benchmark.json` carries the exact median, maximum, and per-theme timings. The surface-contract phase is final-acceptance cost rather than hot-loop cost.

## Not built

A standalone resident FTML renderer that does not require a live Deepwell, database, Redis, and S3. The current preview reuses Deepwell's `wikidot_page_preview`, which is ~10–25 ms, so this is only worth doing if the stack dependency becomes an agent-session obstacle.
