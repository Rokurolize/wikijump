## Summary

<!-- Briefly describe what changed and why. Write each prose paragraph as one unwrapped line. -->

- <change and rationale>

## Context

<!-- Link related issues/PRs (e.g., Fixes #123, Part of #456) and note any FTML boundary deviation or wiki-derived CC BY-SA 3.0 attribution update if applicable. -->

- Related: <issue/PR or N/A>

## Validation

<!-- Record exact commands run and pass/skip counts. Delete lines that do not apply. -->

- Deepwell: `cargo fmt --manifest-path deepwell/Cargo.toml --all --check` / `cargo clippy --manifest-path deepwell/Cargo.toml --workspace --tests --locked --profile ci -- -D warnings` / `cargo test --manifest-path deepwell/Cargo.toml --workspace --lib --locked --profile ci`
- Deepwell integration (if DB/RPC changed): `node install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs`
- Framerail (if frontend changed): `pnpm --dir framerail lint` / `check` / `test:unit` / `build`
- Policy / preflight: `node scripts/check-agent-text.mjs --base origin/develop` / `scripts/preflight.sh`

## Compatibility & Rollout

<!-- For Wikidot compatibility, Theme Lab, or Standing changes: cite live/corpus provenance or Standing verification status, and note any post-merge promotion (`install/standing/promote.py`) or follow-up risk. Remove if not applicable. -->

- <provenance / rollout note or remove if N/A>
