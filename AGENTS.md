# Wikijump

## Where work goes

- Branch off `origin/develop` and open pull requests with `gh pr create --repo Rokurolize/wikijump --base develop`.

## Start here

1. Check the current checkout, Git/GitHub state, and running services before following a handoff or older plan. Verify handoff instructions against the current state.
2. Read the relevant specification in `docs/wikidot-specifications/` before changing Wikidot behavior. That directory contains the Wikidot specifications. Direct Wikidot observations and corpus evidence with recorded provenance take precedence over local Wikijump output.
3. Complete the workflow for the branch you work on. Source changes require focused validation, a commit and push, normal PR delivery, and any required standing verification or cleanup.
4. Context-specific procedures and pointers live in repo skills under `.claude/skills/`; load the matching skill.

## WSL Git checkouts

- Do not change tracked paths or modify the primary checkout if you cannot create a compatible WSL worktree. This restriction applies to WSL UNC checkouts, not separate native-Windows checkouts.

## Searching on this machine

- Prefer `rg` over `grep -r` or `find`.
- Start every search from the specific repository or directory the task concerns; the shell hook blocks home-rooted unbounded searches.
- When `find` is unavoidable, prune heavy trees explicitly: at minimum the translation corpus (unless it is the task target), and any `target/`, `node_modules/`, and `.git/` directory.

## Workspace layout and frequent commands

- **Deepwell workspace (`deepwell/Cargo.toml`):** Six workspace crates: `deepwell-core` (`.`, core domain/services/RPC handlers), `deepwell` (`shell`, binaries `deepwell` and `deepwell-ftml` plus integration tests), `deepwell-render` (`deepwell-render`, pure Wikidot/FTML rendering helpers), `deepwell-models` (`deepwell-models`, SeaORM entities and shared domain types), `deepwell-ftml-wasm` (`ftml-wasm`, isolated WebAssembly bindings for FTML), and `deepwell-relation-impl-derive` (`relation-impl-derive`, proc-macro crate). Keep `ftml` pinned once in `[workspace.dependencies]` (inherited via `ftml = { workspace = true }`) and use `--profile ci` for fast unoptimized local/CI lib tests and Clippy.
- **Pure render inner loop:** Test pure Wikidot/FTML rendering logic without Postgres or Redis via `cargo test --manifest-path deepwell/Cargo.toml -p deepwell-render --lib --locked --profile ci`, or run all Deepwell lib tests via `cargo test --manifest-path deepwell/Cargo.toml --workspace --lib --locked --profile ci`.
- **Deepwell formatting and lints:** `cargo fmt --manifest-path deepwell/Cargo.toml --all --check` and `cargo clippy --manifest-path deepwell/Cargo.toml --workspace --tests --locked --profile ci -- -D warnings`.
- **Deepwell integration tests:** Always run via `node install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs`, never bare `cargo test --test`.
- **Framerail (Node/pnpm):** `pnpm --dir framerail lint`, `pnpm --dir framerail check`, `pnpm --dir framerail test:unit`, and `pnpm --dir framerail build`.
- **Agent text policy and preflight:** Run `node scripts/check-agent-text.mjs --base origin/develop` (add `--worktree` for uncommitted changes) to verify prose-wrap, comment, documentation, and attribution rules. Run `scripts/preflight.sh` (checkpoint) or `scripts/preflight.sh --final` (full candidate barrier; `--list` prints selected groups).

## Core invariants

- **Wikidot compatibility:** Reproduce independently verified Wikidot behavior, including DOM, CSS, typography, layout, responsive design, hover, pointer, keyboard and focus interactions, editing, forms, modules, page actions, time-dependent states, errors, legacy quirks, escaping, sanitization, HTTP behavior, and security-relevant output. Internal code may differ, but observable results must match Wikidot even when its behavior is outdated or nonstandard. General web best practices do not establish compatibility. These requirements do not apply to Wikijump-only audit and verification tools.
- **Code comments:** Prefer a type, runtime check, test, or lint over a comment. Keep a comment only when it records an externally imposed constraint or externally measured deliberate behavior that the code cannot express; remove narration, restatement, banners, and commented-out code when touched.
- **Coverage honesty:** In `cargo-llvm-cov` line reports, a `0`-hit closing brace `}` on a multiline `if` without `else` measures an unexecuted `false`/fallthrough branch (see https://github.com/rust-lang/rust/issues/79649), not disposable noise; cover reachable `false` branches with real tests, collapse redundant double-matches into single-pass `if let` or typed helpers, and never strip `}` from coverage reports or rewrite control flow into `let _ = (...).then(...)`, `.transpose()?.map(|_| ())`, `.last_mut().into_iter().for_each(...)`, labeled loops, or needless `else { unreachable!() }` (CI-enforced by `scripts/check-agent-text.mjs`).
- **Decisions:** Code and tests are the durable record; working notes, investigations, and reports belong outside the repository.
- **Prose line breaks:** Write each paragraph as one line in Markdown and GitHub or commit prose; lists, code blocks, and tables keep their own line structure.
- **General behavior:** Implement rules supported by evidence instead of special-casing captured pages. If the general rule is unclear, keep the case open for investigation. Do not hardcode test fixtures or weaken verification checks.
- **Checks over records of checks:** Do not build machinery whose job is to show that something was checked or to detect that an old result may be stale: receipts, hash pins, sealed identities, ledgers, generated manifests, approval registries. When you distrust a result, make the check cheap to rerun and rerun it. Keep a hash or a record only when the running system or a check reads it to decide what to do. If deleting something would change only what a person could look up later, do not add it; Git and the tests already answer that.
- **Unverified behavior:** For unsupported or unverified modules and queries, reject unsupported operations, handle the input literally, or use a fallback supported by evidence. Do not add behavior just to pass a test.
- **FTML and Wikijump:** FTML handles syntax parsing and rendering primitives. Wikijump handles behavior that needs site, page, query, import, file, permission, actor, or browser runtime state. Read `docs/ftml-boundary.md` before changing code across this boundary, and track any temporary boundary shim in `docs/ftml-boundary-deviations/deviations.json`.
- **Persistent data:** `install/standing/volume_contract.py` owns durable and protected volume identity; `install/standing/tests/test_deployment_policy.py` enforces the active topology and temporary-resource expiry boundary.
- **Credentials:** Never commit or disclose credentials or private actor data.
- **PRs and deployment:** GitHub targeted PR checks are the merge gate. `scripts/check-branch-protection.mjs` verifies hosted merge constraints, and `install/standing/promote.py` is the only promotion path.
- **Toolchain and package manager:** Use `pnpm` `12.28.0` (never `npm` or `yarn`) and Node `26.15.1` (per `framerail/package.json`), and the Rust `stable` channel in `rust-toolchain.toml` (edition `2024`, MSRV `1.95.0` per `deepwell/Cargo.toml`). There is no PHP runtime in this repository.
- **Launcher environment:** `scripts/preflight.sh` shells out to `cargo`, `sqlx`, and (with `--final`) `cargo-nextest` and `cargo-machete`, all under `$HOME/.cargo/bin`. Run it from a login shell, or an environment whose PATH includes `$HOME/.cargo/bin`. `preflight.sh` checks for the tools up front and names a missing one.
- **Standing safety:** Never run `docker compose down -v` or remove protected volumes owned by `install/standing/volume_contract.py`.

## Content licensing

- **Wiki-derived content:** Material in the areas declared by the attribution files under `install/local/theme-lab/`, `deepwell/seeder/`, `install/local/wikidot-verification/`, and `framerail/static/wikidot/`, and `docs/wikidot-specifications/` is CC BY-SA 3.0 unless the attribution says otherwise; keep attribution intact, and adaptations remain CC BY-SA 3.0. Do not commit bulk verbatim wiki content, and add new wiki-derived material only with the owning attribution update in the same change.

## Agent authority and credentials

- **Authority & secrecy:** Authorized to work in this WSL checkout and inspect local credentials, private test actors, local env files, and runtime data; never commit, print, or paste secrets into chat, logs, CLI args, issues, PRs, or tracked files. Check running containers, scripts, and local env files (or spin up and later clean up a disposable local runtime/actor) before asking the user; ask only for unobtainable external access or destructive/out-of-repo actions.
