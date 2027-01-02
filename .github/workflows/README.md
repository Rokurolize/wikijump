# What each workflow is for

Every workflow here costs wall-clock time on a pull request, so each one needs a reason to exist and a trigger narrow enough that it only runs when it can actually say something. This file records both. `scripts/preflight.sh` owns the corresponding local checkpoint and final barrier.

## Pull-request validation

Pull requests are checked by `pr-checks.yml`: fast, path-scoped targeted checks plus the cheap agent-text policy that applies to every diff. It maps each changed path to the targeted checks for the area it touches (Deepwell workspace formatting, the plain `deepwell` `--bins` check without test dev-dependencies, library tests, the fast mock-DB `page_endpoints` shell integration target, and workspace Clippy for `deepwell/**`, WWS formatting, tests, and Clippy for `wws/**`, Framerail lint and unit tests in separate parallel `framerail-lint` and `framerail-unit` jobs for `framerail/**`, the verification package suite for `install/local/wikidot-verification/**`, the standing tooling tests for `install/standing/**`, the local install tooling tests for `install/local` env/deploy inputs, the workflow policy tests for `.github/**`, `scripts/**`, `docs/wikidot-specifications/**`, `install/local/formal/**`, and `deepwell/Cargo.toml`, formatting, Clippy, and the locale validator for `locales/**`, the formal model checks in the separate `formal` job selected by `install/local/formal/checks.json`, and the checkpoint compatibility gates selected by `install/local/wikidot-verification/compat-checks.json`) and runs only those. A change inside a formal model also runs that model's mutation proof. That targeted evidence is the merge signal; development runs the same targeted checks locally first and never waits on the full suite. PR checks run path-scoped Clippy matching `preflight.sh --final` alongside the fast mock-DB `page_endpoints` shell integration target, while full Postgres integration shards, dependency hygiene (`cargo machete`), and cross-repo `ftml` pin-boundary Clippy remain at release boundaries (final preflight, Standing promotion, and `ftml-pin-bump-validation.yml` for the exact pinned ftml boundary).

If a pushed pull-request head has no GitHub Actions check suite after normal event ingestion, use `node scripts/retrigger-pr-checks.mjs --repo Rokurolize/wikijump --pr <number>` from a checkout. The helper waits for a bounded interval, closes and reopens the pull request at most once for that exact head, never cancels runs, and escalates instead of looping if the retrigger also stalls; the PR-numbered concurrency group in `pr-checks.yml` owns cleanup of superseded and duplicate same-head runs.

The full preflight barrier is informational only.
`consolidated-validation.yml` runs `scripts/preflight.sh --final` nightly on
`develop` and on manual dispatch. Nothing gates a merge on it. On the nightly run it passes `deepwell,wws,framerail,locales,workflow,verification,formal` (omitting `theme_lab` and `compat`); on dispatch it runs the diff-selected groups or the groups named in the dispatch input. External actions in every workflow stay pinned to full commit SHAs.

`scripts/preflight.sh` remains available as a local checkpoint and is
what the informational workflow drives. It classifies working-tree and
branch changes against the selected base and runs only the path-relevant
checks. Pushes do not invoke local
validation implicitly; automatic Git hooks were removed because they can
accidentally mix unrelated uncommitted work into branch delivery.

The final form adds dependency hygiene, every selected Clippy pass, the full test suites, the validator, the Framerail production build, and the selected final-mode compatibility gates. This is release-tier coverage: it is required by Standing promotion and is the place where Clippy blocks. The Deepwell suite runs as workspace-selected nextest partitions side by side, each on its own task-owned stack (`WIKIJUMP_DEEPWELL_TEST_SHARDS`; a hosted runner takes fewer stacks at once than the local box).

`full-ci.yaml` is retained only as a manual policy notice and never runs Playwright in GitHub Actions. Full browser parity validation stays local in WSL; `codecov.yml` runs only the behavioral `playwright.browser-support.config.ts` Chromium suite in GitHub Actions.

## Post-merge and deployment

`docker-build-*.yaml` build the container images per service and environment. The `.dev` and `.prod` workflows delegate to `docker-build-template.yaml` so the build logic exists once, with `.prod` PR builds gated on non-draft PRs carrying the `release-certification` label. The `.local` workflows build directly: most run `docker build -f install/local/<service>/Dockerfile .` from the repository root, while `docker-build-silo.local.yaml` and `docker-build-valkey.local.yaml` build from `install/local/<service>/`, and `docker-build-postgres.local.yaml` also runs `scripts/test-postgres-volume-upgrade.sh`. `docker-push-silo.yaml` publishes the Silo-compatible object-storage image (tagged `:minio`) and triggers on `install/local/silo/*` and `.github/workflows/docker-push-silo.yaml`.

`komodo-deploy.dev.yaml` and `komodo-deploy.prod.yaml` deploy on pushes to `develop` and `prod` respectively when `github.repository == 'scpwiki/wikijump'` (they are no-ops on forks).

## Coverage, caches, and language-specific workflows

`codecov.yml` measures and uploads coverage for `framerail`, `deepwell-render`, `deepwell-core`, `deepwell-core-unit`, `deepwell-shell-unit`, `deepwell-models-unit`, `wws`, and (on `develop` pushes, manual dispatch, and `codecov.yml` changes) the 3-shard `deepwell-integration-coverage` suite, plus the behavioral-only `framerail-browser-behavioral` Playwright Chromium job.

`coverage-classifier.yml` classifies changed paths against coverage ownership on pull requests, `develop` pushes, manual dispatch, and a weekly schedule.

`pr-check-compile-cache.yml` warms the Deepwell `target/ci` (including plain `deepwell` `--bins` metadata without test dev-dependencies) and `target/llvm-cov-target/ci` dependency caches and the Framerail ESLint cache on pushes to `develop` and manual dispatch.

`ftml-pin-bump-validation.yml` runs release-tier Clippy and boundary checks for the exact pinned `ftml` revision.

`importer.yaml` runs Python `ruff format`, `ruff check`, and `mypy` checks against `deepwell/importer/*.py`.

## Narrowly scoped

`wikidot-verification.yaml` is retained only as a manual policy notice. It runs
no verifier tests and performs no acquisition in GitHub Actions. Verification,
candidate cases, standing parity, and retained-evidence replay all run locally
in WSL so the identity-bound persistent response cache can be reused across
every retry. A cache hit is expected to perform zero external requests.

## Keeping triggers honest

A guard that reads a file must run when that file changes. The workflow policy
tests assert about `framerail/package.json` and `framerail/playwright.config.ts`
while living under `.github/`, so `classify-changes.mjs` carries an explicit
`WORKFLOW_POLICY_SUBJECTS` list to select the `workflow` group for them. Without
it the guard was unable to fire on the change that broke it, and the violation
surfaced on an unrelated pull request days later. If you add an assertion about
a new file outside `.github/`, add it to that list.
