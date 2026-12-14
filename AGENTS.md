# Wikijump

## Where work goes

Development happens on this fork, `Rokurolize/wikijump`, with `develop` as the default integration branch. Branch off `origin/develop` and open pull requests targeting `--base develop` (`gh pr create --repo Rokurolize/wikijump --base develop`). The upstream `scpwiki/wikijump` serves as a reference; pull requests and pushes go to the fork.

## Start here

1. Check the current checkout, Git/GitHub state, and running services before following a handoff or older plan. Verify handoff instructions against the current state.
2. For Wikidot compatibility work, read `docs/agents/compatibility/README.md`.
3. For SCP theme localization or porting, read `docs/agents/theme-lab.md` before fetching source material, creating a Theme Lab package, adapting a theme for SCP-JP, or updating an existing port. Follow its separate procedures for new ports, accepted-port maintenance, and site-baseline migration.
4. Read the relevant specification in `docs/wikidot-specifications/` before changing Wikidot behavior. That directory contains the Wikidot specifications. Direct Wikidot observations and corpus evidence with recorded provenance take precedence over local Wikijump output.
5. Complete the workflow for the branch you work on. Source changes require focused validation, a commit and push, normal PR delivery, and any required standing verification or cleanup.

## WSL Git checkouts

- Do not change tracked paths or modify the primary checkout if you cannot create a compatible WSL worktree. This restriction applies to WSL UNC checkouts, not separate native-Windows checkouts.
- **Fast isolated worktrees & shared caches:** Branch off `origin/develop` with `git worktree add -b <branch> ~/worktrees/<slot> origin/develop` (never copy `target/` across worktrees). Keep canonical in-worktree `deepwell/target/` with `export PATH="$HOME/.cargo/bin:$PATH"` and `RUSTC_WRAPPER=sccache` (host `sccache.service` shares compiled Rust dependencies across worktrees automatically), hydrate Framerail in <1s via `pnpm --dir framerail install --frozen-lockfile --offline` (hard-linking from the shared pnpm store), and clean up merged slots with `git worktree remove ~/worktrees/<slot>`.

## Searching on this machine

- Prefer `rg` over `grep -r` or `find`.
- Start every search from the specific repository or directory the task concerns; the shell hook blocks home-rooted unbounded searches.
- When `find` is unavoidable, prune heavy trees explicitly: at minimum the translation corpus (unless it is the task target), and any `target/`, `node_modules/`, and `.git/` directory.

## Workspace layout and frequent commands

- **Deepwell workspace (`deepwell/Cargo.toml`):** Six workspace crates: `deepwell-core` (`.`, core domain/services/RPC handlers), `deepwell` (`shell`, binaries `deepwell` and `deepwell-ftml` plus integration tests), `deepwell-render` (`deepwell-render`, pure Wikidot/FTML rendering helpers), `deepwell-models` (`deepwell-models`, SeaORM entities and shared domain types), `deepwell-ftml-wasm` (`ftml-wasm`, isolated WebAssembly bindings for FTML), and `deepwell-relation-impl-derive` (`relation-impl-derive`, proc-macro crate). Keep `ftml` pinned once in `[workspace.dependencies]` (inherited via `ftml = { workspace = true }`) and use `--profile ci` for fast unoptimized local/CI lib tests and Clippy.
- **Pure render inner loop:** Test pure Wikidot/FTML rendering logic without Postgres or Redis via `cargo test --manifest-path deepwell/Cargo.toml -p deepwell-render --lib --locked --profile ci`, or run all Deepwell lib tests via `cargo test --manifest-path deepwell/Cargo.toml --workspace --lib --locked --profile ci`.
- **Deepwell formatting and lints:** `cargo fmt --manifest-path deepwell/Cargo.toml --all --check` and `cargo clippy --manifest-path deepwell/Cargo.toml --workspace --tests --locked --profile ci -- -D warnings`.
- **Deepwell integration tests:** Always run via `node install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs`, never bare `cargo test --test`.
- **FTML pin bumps and boundary deviations:** Bump the `ftml` pin with `node scripts/bump-ftml-pin.mjs <40-char-sha>|--latest [--check] [--dry-run]`. Validate `docs/ftml-boundary-deviations/deviations.json` and pin-bump tooling with `node --test .github/tests/ftml-boundary-deviations.test.mjs .github/tests/bump-ftml-pin.test.mjs`.
- **Framerail (Node/pnpm):** `pnpm --dir framerail lint`, `pnpm --dir framerail check`, `pnpm --dir framerail test:unit`, and `pnpm --dir framerail build`.
- **Agent text policy and preflight:** Run `node scripts/check-agent-text.mjs --base origin/develop` (add `--worktree` for uncommitted changes) to verify prose-wrap, comment, documentation, and attribution rules. Run `scripts/preflight.sh` (checkpoint) or `scripts/preflight.sh --final` (full candidate barrier; `--list` prints selected groups).

## Core invariants

- **Wikidot compatibility:** Reproduce independently verified Wikidot behavior, including DOM, CSS, typography, layout, responsive design, hover, pointer, keyboard and focus interactions, editing, forms, modules, page actions, time-dependent states, errors, legacy quirks, escaping, sanitization, HTTP behavior, and security-relevant output. Internal code may differ, but observable results must match Wikidot even when its behavior is outdated or nonstandard. General web best practices do not establish compatibility. These requirements do not apply to Wikijump-only audit and verification tools.
- **Code comments:** Prefer a type, runtime check, test, or lint over a comment. Keep a comment only when it records an externally imposed constraint or externally measured deliberate behavior that the code cannot express; remove narration, restatement, banners, and commented-out code when touched.
- **Decisions:** Code and tests are the durable record; working notes, investigations, and reports belong outside the repository.
- **Prose line breaks:** Write each paragraph as one line in Markdown and GitHub or commit prose; lists, code blocks, and tables keep their own line structure.
- **General behavior:** Implement rules supported by evidence instead of special-casing captured pages. If the general rule is unclear, keep the case open for investigation. Do not hardcode test fixtures or weaken verification checks.
- **Checks over records of checks:** Do not build machinery whose job is to show that something was checked or to detect that an old result may be stale: receipts, hash pins, sealed identities, ledgers, generated manifests, approval registries. When you distrust a result, make the check cheap to rerun and rerun it. Keep a hash or a record only when the running system or a check reads it to decide what to do. If deleting something would change only what a person could look up later, do not add it; Git and the tests already answer that.
- **Unverified behavior:** For unsupported or unverified modules and queries, reject unsupported operations, handle the input literally, or use a fallback supported by evidence. Do not add behavior just to pass a test.
- **FTML and Wikijump:** FTML handles syntax parsing and rendering primitives. Wikijump handles behavior that needs site, page, query, import, file, permission, actor, or browser runtime state. Read `docs/ftml-boundary.md` before changing code across this boundary, and track any temporary boundary shim in `docs/ftml-boundary-deviations/deviations.json`.
- **Mirror sites:** `scp-wiki`, `scp-jp`, and other official Wikidot branch sites are mirrors. Make local authoring changes in `scpaiueouiuiuiui` unless the task explicitly requires a mirror import or repair. Read `docs/local-authoring-boundary.md` before authoring or membership work.
- **Persistent data:** `install/standing/volume_contract.py` owns durable and protected volume identity; `install/standing/tests/test_deployment_policy.py` enforces the active topology and temporary-resource expiry boundary.
- **Credentials:** Never commit or disclose credentials or private actor data.
- **PRs and deployment:** GitHub targeted PR checks are the merge gate. `scripts/check-branch-protection.mjs` verifies hosted merge constraints, and `install/standing/promote.py` is the only promotion path.
- **Toolchain and package manager:** Use `pnpm` `12.28.0` (never `npm` or `yarn`) and Node `26.15.0` (per `framerail/package.json`), and the floating Rust `nightly` channel in `rust-toolchain.toml` (never pin a dated nightly; edition `2024`, MSRV `1.95.0` per `deepwell/Cargo.toml`). There is no PHP runtime in this repository.
- **Launcher environment:** `scripts/preflight.sh` shells out to `cargo`, `sqlx`, and (with `--final`) `cargo-nextest` and `cargo-machete`, all under `$HOME/.cargo/bin`. Run it from a login shell, or an environment whose PATH includes `$HOME/.cargo/bin`. `preflight.sh` checks for the tools up front and names a missing one.
- **Compatibility checks:** `install/local/wikidot-verification/compat-checks.json` owns the path-triggered compatibility gates; preflight and targeted CI select them from changed paths.
- **Deepwell crate boundaries:** Keep `deepwell-render` zero-DB and zero-async (no `sea-orm`, `tokio`, or network/storage dependencies) and place SeaORM entities and shared domain types in `deepwell-models`. Export shared items as `pub` (not `pub(crate)`) when consumed across workspace crates such as `deepwell` or its integration tests.
- **Deepwell test timeout budget:** Keep each DB-backed `page` integration test well under the 15s default timeout in `deepwell/.config/nextest.toml` across 12 parallel shards in `scripts/preflight.sh --final` (split heavy cases rather than stacking them).
- **Standing safety:** Never run `docker compose down -v` or remove protected volumes owned by `install/standing/volume_contract.py`.

## Content licensing

- **Wiki-derived content:** Material in the areas declared by the attribution files under `install/local/theme-lab/`, `deepwell/seeder/`, `install/local/wikidot-verification/`, and `framerail/static/wikidot/`, and `docs/wikidot-specifications/` is CC BY-SA 3.0 unless the attribution says otherwise; keep attribution intact, and adaptations remain CC BY-SA 3.0. Do not commit bulk verbatim wiki content, and add new wiki-derived material only with the owning attribution update in the same change.

## Agent authority and local development credentials

- **Authority & secrecy:** Authorized to work in this WSL checkout and inspect local credentials, private test actors, local env files, and runtime data; never commit, print, or paste secrets into chat, logs, CLI args, issues, PRs, or tracked files. Check running containers, scripts, and local env files (or spin up and later clean up a disposable local runtime/actor) before asking the user; ask only for unobtainable external access or destructive/out-of-repo actions.
- **Active endpoints & env vars:** Check `docker ps` and `docker port` before choosing an endpoint; persistent local dev serves Deepwell at `http://127.0.0.1:2747/jsonrpc` (also Theme Lab's default) and Wikijump at `https://scpaiueouiuiuiui.wikijump.dev.localhost:18443` (hostnames: `install/local/README.md`), while temporary stacks use task-owned endpoints. Pass only required env vars (`scripts/check-environment-truth.mjs` owns nonstandard Theme Lab variables).
- **Tokens & auth boundaries:** Local Deepwell tokens live in the shell or `/tmp/opencode/local-dev.env` (`DEEPWELL_RPC_TOKEN`—verify currency before sourcing, never print). On editable `scpaiueouiuiuiui`, local Framerail unauthenticated edits may run as built-in admin (`user_id = -1`; see `docs/local-authoring-boundary.md`—never applies to `scp-wiki`/`scp-jp` mirrors). Explicit Deepwell/browser auth scripts still require their configured inputs (`DEEPWELL_RPC_TOKEN`, `WIKIDOT_VERIFY_ADMIN_EMAIL`, `WIKIDOT_VERIFY_ADMIN_PASS`, or script defaults); reuse existing verification helpers.

## Context pointers

- **Local Docker stack (deploy.py):** Read `docs/agents/local-stack-notes.md` when debugging or scripting compose startup order, `DEEPWELL_RPC_TOKEN`, Deepwell `ping`, Caddy/HTTPS on port 18443, or host-based `curl` checks. It points at existing install and development docs; it does not replace them.
- **Compatibility maintenance:** Read `docs/agents/compatibility/README.md` for normal regression testing and rules for new evidence acquisition.
- **Live evidence and sandbox changes:** Read `docs/agents/compatibility/evidence.md` before external capture, browser comparison, authenticated tests, test-owned changes, or decisions requiring paid services or external authorization.
- **Candidate and standing:** Read `docs/agents/compatibility/runtime.md` before candidate tests, promotion, rerendering saved pages, standing comparisons, or runtime repair.
- **Browser verification of Standing:** Follow the checklist in `install/standing/README.md` ("Browser verification of Standing"): compare the revision Standing serves on `/-/about` against `origin/develop` before trusting any browser result about Standing.
- **Execution performance:** Read `docs/agents/compatibility/execution.md` for long-running tasks, expensive tests, or large rerenders.
- **DOM compatibility:** Read `docs/dom-compatibility.md` for expected DOM structure and appearance in browsers.
- **Imported IDs:** Read `docs/compatibility-ids.md` when changing imported identifier ranges.
- **Deepwell API:** Read `deepwell/README.md` before changing code across the internal API boundary.
- **Verification tools:** Read `install/local/wikidot-verification/README.md` before running or modifying compatibility checks, changing rendered constructs, testing candidates, replaying saved responses, or capturing browser output.
- **Theme localization:** Read `docs/agents/theme-lab.md` when porting a foreign theme to SCP-JP, updating an accepted port, comparing Theme Lab references and candidates, or testing site-theme migration.
- **Wikidot source corpus:** Before fetching Wikidot page source manually, read `$SCP_WIKIDOT_CORPUS_ROOT/README.md` (default `/home/roku/data/scp-corpus`, with legacy compatibility symlink at `/home/roku/src/Rokurolize/scp-wiki-translation/corpus`). Page source files use `<branch>/pages/<slug>/source.wikidot.txt`, such as `en/pages/component:betterfootnotes/source.wikidot.txt` and `jp/pages/component:betterfootnotes/source.wikidot.txt`. Store page source in the shared corpus, but do not assume it is current. Check its `current.json` and acquisition records against any newer retained live observations in Theme Lab or another repository. If newer evidence exists, refresh the affected corpus entry before using it. Do not substitute an independently saved snapshot.
- **Wikidot acquisition tools:** The corpus ingest and query tools are in `/home/roku/src/Rokurolize/scp-wiki-translation`, including `scripts/fetch_wikidot.py`, `scripts/ingest_wikijump_export.py`, and `scp_wiki_wikidot/`. The direct Ajax client is the local fork at `/home/roku/src/Rokurolize/wikidot.py`. Before bypassing the corpus tools, read `/home/roku/src/Rokurolize/wikidot.py/AGENTS.md`, then `llms.txt` in the same repository. Direct read-only access uses `client.site.get(<site>).page.get(<slug>).source.wiki_text`. Theme Lab's `acquire_wikidot_source.py` can collect evidence but does not replace the shared corpus checks.
- **Runtime identity:** Read `docs/deployment/runtime-drift-policy.md` before promoting candidates, measuring standing, or fixing runtime drift.
- **Cargo build storage:** Read `docs/development/cargo-target-policy.md` before candidate builds or cleaning build targets.
- **Issues and PRs:** `.github/issue-policy.json` owns fork routing, triage-label roles, external-PR triage, batched-read rules, command templates, and wayfinding constraints; the shell hook blocks unscoped or looped `gh` issue/PR operations.
- **Domain documentation:** Read `docs/agents/domain.md` before creating or reorganizing domain documentation.
