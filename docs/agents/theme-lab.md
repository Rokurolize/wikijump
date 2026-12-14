# Theme Lab agent routing

Theme Lab is the repository-owned development harness for adapting foreign SCP branch themes to the SCP-JP/Wikijump compatibility surface. `install/local/theme-lab/README.md` is the orientation note; package manifests, preview fixtures, surface contracts, acceptance results, maintenance manifests, and publication JSON are the authoritative records. `install/local/theme-lab/tests/theme-port-corpus-contract.test.mjs` is the corpus-level completion contract.

Before treating a Wikijump DOM, CSS, or interaction difference as a foreign-theme requirement, check `install/local/theme-lab/fixtures/runtime-surface-parity.json`. A local candidate comparison proves only the local runtime. Use a surface as a parity-based port requirement only within a `PARITY_CERTIFIED` registry scope; retain other findings as local target-acceptance evidence until current or frozen source-side evidence supports them. Synthetic Theme Lab states do not certify Wikidot behavior.

## Route the request before editing

### New foreign-branch theme → SCP-JP

Use `install/local/theme-lab/ports/quand-le-soleil-se-couche/` as the executable package template and `install/local/theme-lab/src/theme-package.mjs` as the package-shape authority. Acquire frozen source and dependency evidence with provenance, build a representative JP fixture, run offline Theme Lab acceptance with the derived or package-owned surface contract, bind assets and verdicts in package artifacts, and keep publication separate from local acceptance. Read `docs/agents/compatibility/evidence.md` before live Wikidot/WDFiles/font acquisition and `docs/local-authoring-boundary.md` before provisioning or mutating local authoring pages.

Full acceptance derives an SCP-JP surface contract from candidate CSS. If the theme touches a known runtime surface, exercise the real JP fixture/state rather than inferring coverage from a normal article screenshot. Add a package `surface-contract.json` for source-specific active selectors; a reviewed exception is valid only for a concrete evidence-backed intentional difference and carries its rationale in that file.

### Refresh an already accepted port

Do not restart as if no provenance exists. For an SCP-EN campaign package, inspect `manifest.json` and `maintenance/manifest.json`; keep upstream bytes, JP localization, and runtime compatibility overrides distinct. Use `ports/scripts/theme-port-maintenance.mjs audit` for current provenance and its `plan` command before rebasing refreshed upstream input. For a standalone `theme_lab_foreign_port.v1` package, reacquire upstream into a staging file, compare frozen source and dependency identities, deliberately rebase JP adaptations, then rebuild and rerun full offline acceptance. Do not feed a foreign-port package to the EN maintenance generator.

### Site-baseline migration

Changing SCP-JP's base theme is not a normal single-theme port. Use the scenario contracts under `install/local/theme-lab/sigma10-migration/current-campaign`; do not infer a migration procedure from one package.

## Authority rules

- A foreign theme's Wikidot source, not its rendered HTML, is the source authority. Before live acquisition, check the shared corpus at `$SCP_WIKIDOT_CORPUS_ROOT` (default `/home/roku/data/scp-corpus`) and its freshness metadata; refresh stale or absent slugs through that repository's acquisition owner rather than creating unowned snapshots. Raw source SHA-256 alone is not an ordering signal across acquisition transports.
- Rendered foreign pages are browser/reference evidence. Acquire them once through Theme Lab and use local replay for iteration.
- An existing SCP-JP port is evidence to inspect, not automatically the correctness authority. A port on another branch is cross-branch compatibility evidence; identify structural compatibility, language/site identity, and branch-specific policy before copying anything.
- Local Wikijump output proves the candidate implementation. Wikidot remains the authority for Wikidot-compatible runtime behavior.

## Completion boundary

A port is complete only when the machine corpus contract passes: package source/dependency provenance, representative JP fixture, offline full acceptance, required viewport/torture/interaction evidence, asset/font proof, surface contract, theme-specific selectors, warning dispositions, and publication separation are all bound in package artifacts. Keep public Wikidot sites read-only unless the user explicitly authorizes publication.
