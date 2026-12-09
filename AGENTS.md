# Wikijump

## Where work goes

Development happens on this fork, `Rokurolize/wikijump` (base `develop`). Open pull requests against this repository explicitly (`gh pr create --repo Rokurolize/wikijump`). Upstream `scpwiki/wikijump` is reference-only.

## Orientation and completion criteria

Check live Git/GitHub state and running services rather than assuming prior handoffs are still current. Before changing Wikidot behavior, consult `docs/wikidot-specifications/` and `docs/agents/compatibility/README.md` (direct Wikidot observations and provenance-backed corpus evidence take precedence over local Wikijump output); for SCP theme porting or localization, consult `docs/agents/theme-lab.md`.

A source change is complete when focused validation passes, the change is committed and pushed to a branch on this fork, a normal PR is opened against `develop`, and any required standing verification or temporary-resource cleanup is done.

## Machine and checkout rules

- **WSL checkouts:** Avoid modifying tracked paths in the primary checkout if you cannot create a compatible WSL worktree (applies to WSL UNC checkouts, not separate native-Windows checkouts).
- **Scoped searches:** Start every search from the specific repository or directory the task concerns because the shell hook blocks home-rooted unbounded searches. When `find` is unavoidable, prune at minimum the translation corpus (unless targeted), `target/`, `node_modules/`, and `.git/`.

## Core invariants

- **Wikidot compatibility:** Match independently verified Wikidot behavior across DOM, CSS, layout, interactions, forms, modules, page actions, errors, escaping, sanitization, HTTP behavior, and security-relevant output—even when outdated or nonstandard. General web best practices do not establish compatibility. (Does not apply to Wikijump-only audit and verification tools.)
- **General rules over special cases:** Implement evidence-backed rules instead of special-casing captured pages or weakening checks. For unsupported or unverified modules and queries, reject, handle literally, or use an evidence-backed fallback rather than adding ad-hoc behavior just to pass a test.
- **Code comments and decisions:** Prefer types, runtime checks, tests, or lints over comments; keep comments only for externally imposed constraints or measured deliberate behavior that code cannot express, and remove narration or commented-out code when touched. Code and tests are the durable record; keep working notes and reports outside the repository.
- **Checks over records of checks:** Avoid receipts, hash pins, sealed identities, ledgers, or generated manifests whose only job is proving something was checked; make checks cheap to rerun and rerun them. Keep a hash or record only when the running system or a check reads it to decide what to do.
- **Prose line breaks:** Write each paragraph as one unwrapped line in Markdown, GitHub, and commit prose; lists, code blocks, and tables keep their own line structure.
- **FTML vs. Wikijump boundary:** FTML owns syntax parsing and rendering primitives; Wikijump owns site, page, query, import, file, permission, actor, and browser runtime state. Read `docs/ftml-boundary.md` before crossing this boundary.
- **Mirror sites:** `scp-wiki` and `scp-jp` are mirrors; make local authoring changes in `scpaiueouiuiuiui` unless the task specifically targets mirror import or repair (see `docs/local-authoring-boundary.md`).
- **Standing data and deployment:** `install/standing/volume_contract.py` owns protected volumes and `install/standing/tests/test_deployment_policy.py` enforces topology/expiry; never run `docker compose down -v` or remove protected volumes. GitHub targeted PR checks are the merge gate, `scripts/check-branch-protection.mjs` checks hosted constraints, and `install/standing/promote.py` is the sole promotion path.
- **Deepwell builds and tests:** Run `scripts/preflight.sh` with `$HOME/.cargo/bin` on `PATH` (for `cargo` and `sqlx`). After the `deepwell-core` / `deepwell` split, export shared items as `pub` (not `pub(crate)`) when `deepwell` or integration tests consume them. Run Deepwell integration tests via `node install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs` (not bare `cargo test --test`), and keep DB-backed `page` tests well under the 15s `nextest` timeout to avoid Shard 7 promotion blockers.
- **Compatibility gates:** `install/local/wikidot-verification/compat-checks.json` owns path-triggered compatibility gates for preflight and targeted CI.
- **Content licensing:** Wiki-derived material under `install/local/theme-lab/`, `deepwell/seeder/`, `install/local/wikidot-verification/`, and `framerail/static/wikidot/` is CC BY-SA 3.0 unless its attribution states otherwise; keep attribution intact, avoid bulk verbatim wiki dumps, and update attribution in the same change when adding wiki-derived material.

## Local authority and credentials

- **Autonomous local operation:** You are authorized to work in this WSL checkout and its local Docker runtimes, inspect local credentials/env files and private test actors, or spin up and tear down disposable local runtimes as needed (respecting standing-volume protections). Check local containers, ports, scripts, and env files before asking the user for local access; ask only when required external/private access cannot be provisioned locally or an action is destructive or out-of-repository.
- **Secret hygiene:** Never commit credentials or private actor data, print them in chat or logs, include them in issues or PRs, or pass secrets as CLI arguments (use environment variables or private files).
- **Default endpoints and tokens:** Persistent local dev normally serves Deepwell at `http://127.0.0.1:2747/jsonrpc` and Wikijump at `https://scpaiueouiuiuiui.wikijump.dev.localhost:18443` (`install/local/README.md`), while port `12747` is typically temporary verification runtimes—check `docker ps`/`docker port` to confirm. Theme Lab often stores `DEEPWELL_RPC_TOKEN` in `/tmp/opencode/local-dev.env` (verify currency before sourcing). `scripts/check-environment-truth.mjs` owns nonstandard Theme Lab env vars.
- **Actor boundaries:** Unauthenticated local Framerail edits on `scpaiueouiuiuiui` may run as the built-in admin (`user_id = -1`, see `docs/local-authoring-boundary.md`), which does not apply to mirrors or to Deepwell adapters that log in explicitly (`DEEPWELL_RPC_TOKEN`, `WIKIDOT_VERIFY_ADMIN_EMAIL`, `WIKIDOT_VERIFY_ADMIN_PASS`).

## Context pointers

- **Local Docker stack:** `docs/agents/local-stack-notes.md` (compose order, `DEEPWELL_RPC_TOKEN`, Caddy/HTTPS on 18443, host `curl` checks).
- **Compatibility, evidence, runtime, and performance:** `docs/agents/compatibility/README.md`, `evidence.md`, `runtime.md`, and `execution.md`; browser verification of Standing is in `install/standing/README.md` (compare `/-/about` against `origin/develop`).
- **DOM, IDs, Deepwell API, and verification tools:** `docs/dom-compatibility.md`, `docs/compatibility-ids.md`, `deepwell/README.md`, and `install/local/wikidot-verification/README.md`.
- **Theme localization:** `docs/agents/theme-lab.md`.
- **Wikidot source corpus and acquisition:** Read `/home/roku/src/Rokurolize/scp-wiki-translation/corpus/README.md` before fetching Wikidot page source manually (shared corpus at `/home/roku/src/Rokurolize/scp-wiki-translation/corpus`, `<branch>/pages/<slug>/source.wikidot.txt`; check `current.json` against newer live observations). For direct Ajax access via `/home/roku/src/Rokurolize/wikidot.py`, read its `AGENTS.md` and `llms.txt` first.
- **Runtime drift, Cargo targets, issues/PRs, and domain docs:** `docs/deployment/runtime-drift-policy.md`, `docs/development/cargo-target-policy.md`, `.github/issue-policy.json` (fork routing, triage labels, batched `gh` rules), and `docs/agents/domain.md`.
