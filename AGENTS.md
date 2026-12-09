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

## Searching on this machine

- Start every search from the specific repository or directory the task concerns; the shell hook blocks home-rooted unbounded searches.
- When `find` is unavoidable, prune heavy trees explicitly: at minimum the translation corpus (unless it is the task target), and any `target/`, `node_modules/`, and `.git/` directory.

## Core invariants

- **Wikidot compatibility:** Reproduce independently verified Wikidot behavior, including DOM, CSS, typography, layout, responsive design, hover, pointer, keyboard and focus interactions, editing, forms, modules, page actions, time-dependent states, errors, legacy quirks, escaping, sanitization, HTTP behavior, and security-relevant output. Internal code may differ, but observable results must match Wikidot even when its behavior is outdated or nonstandard. General web best practices do not establish compatibility. These requirements do not apply to Wikijump-only audit and verification tools.
- **Code comments:** Prefer a type, runtime check, test, or lint over a comment. Keep a comment only when it records an externally imposed constraint or externally measured deliberate behavior that the code cannot express; remove narration, restatement, banners, and commented-out code when touched.
- **Decisions:** Code and tests are the durable record; working notes, investigations, and reports belong outside the repository.
- **Prose line breaks:** Write each paragraph as one line in Markdown and GitHub or commit prose; lists, code blocks, and tables keep their own line structure.
- **General behavior:** Implement rules supported by evidence instead of special-casing captured pages. If the general rule is unclear, keep the case open for investigation. Do not hardcode test fixtures or weaken verification checks.
- **Checks over records of checks:** Do not build machinery whose job is to show that something was checked or to detect that an old result may be stale: receipts, hash pins, sealed identities, ledgers, generated manifests, approval registries. When you distrust a result, make the check cheap to rerun and rerun it. Keep a hash or a record only when the running system or a check reads it to decide what to do. If deleting something would change only what a person could look up later, do not add it; Git and the tests already answer that.
- **Unverified behavior:** For unsupported or unverified modules and queries, reject unsupported operations, handle the input literally, or use a fallback supported by evidence. Do not add behavior just to pass a test.
- **FTML and Wikijump:** FTML handles syntax parsing and rendering primitives. Wikijump handles behavior that needs site, page, query, import, file, permission, actor, or browser runtime state. Read `docs/ftml-boundary.md` before changing code across this boundary.
- **Mirror sites:** `scp-wiki` and `scp-jp` are mirrors. Make local authoring changes in `scpaiueouiuiuiui` unless the task explicitly requires a mirror import or repair. Read `docs/local-authoring-boundary.md` before authoring or membership work.
- **Persistent data:** `install/standing/volume_contract.py` owns durable and protected volume identity; `install/standing/tests/test_deployment_policy.py` enforces the active topology and temporary-resource expiry boundary.
- **Credentials:** Never commit or disclose credentials or private actor data.
- **PRs and deployment:** GitHub targeted PR checks are the merge gate. `scripts/check-branch-protection.mjs` verifies hosted merge constraints, and `install/standing/promote.py` is the only promotion path.
- **Toolchain and package manager:** Use `pnpm` `12.26.0` (never `npm` or `yarn`), Node `26.14.0`, and Rust `nightly` (edition `2024`, MSRV `1.95.0` per `rust-toolchain.toml`). There is no PHP runtime in this repository.
- **Launcher environment:** `scripts/preflight.sh` shells out to `cargo`, `sqlx`, and (with `--final`) `cargo-nextest` and `cargo-machete`, all under `$HOME/.cargo/bin`. Run it from a login shell, or an environment whose PATH includes `$HOME/.cargo/bin`. `preflight.sh` checks for the tools up front and names a missing one.
- **Compatibility checks:** `install/local/wikidot-verification/compat-checks.json` owns the path-triggered compatibility gates; preflight and targeted CI select them from changed paths.
- **Deepwell crate boundary:** After the `deepwell-core` / `deepwell` split, export shared items as `pub` (not `pub(crate)`) when the `deepwell` shell crate or its integration tests consume them.
- **Deepwell integration runner:** Always run Deepwell integration tests via `node install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs`, never bare `cargo test --test`.
- **Deepwell test timeout budget:** Keep each DB-backed `page` integration test well under the 15s default timeout in `deepwell/.config/nextest.toml` across 12 parallel shards in `scripts/preflight.sh --final` (split heavy cases rather than stacking them).
- **Standing safety:** Never run `docker compose down -v` or remove protected volumes owned by `install/standing/volume_contract.py`.

## Content licensing

- **Wiki-derived content:** Material in the areas declared by the attribution files under `install/local/theme-lab/`, `deepwell/seeder/`, `install/local/wikidot-verification/`, and `framerail/static/wikidot/`, and `docs/wikidot-specifications/` is CC BY-SA 3.0 unless the attribution says otherwise; keep attribution intact, and adaptations remain CC BY-SA 3.0. Do not commit bulk verbatim wiki content, and add new wiki-derived material only with the owning attribution update in the same change.

## Agent authority and local development credentials

- The user authorizes the coding agent to work in this WSL checkout and its local development runtimes. The agent may inspect local credentials, private test actors, local-only environment files, and task-owned runtime data as needed. Never commit credentials, display them in chat or logs, put them in issues or PRs, or copy them into tracked source files.
- Before asking the user for a token, password, or access to the local environment, inspect the available repository and machine-local resources. Before reporting a credential or runtime blocker, check running containers and exposed ports, documentation and scripts, the operator environment, local-only environment files, and private task inputs. If existing tools can create an isolated local runtime or test actor, use them instead of stopping.
- Use only environment variables required by the code you run; `scripts/check-environment-truth.mjs` owns the nonstandard Theme Lab variable inventory.
- Identify the active runtime before choosing an endpoint. The persistent local development environment normally serves Deepwell at `http://127.0.0.1:2747/jsonrpc` and Wikijump at `https://scpaiueouiuiuiui.wikijump.dev.localhost:18443` (environment hostnames: `install/local/README.md`). Theme Lab's Deepwell client also defaults to port 2747, while temporary verification stacks provision task-owned endpoints. Check `docker ps`, `docker port`, and the running services before choosing an endpoint.
- A local Deepwell service token may already be available in the operator shell or a local-only environment file. Theme Lab work on this workstation commonly uses `/tmp/opencode/local-dev.env` with `DEEPWELL_RPC_TOKEN`. Verify that the file and runtime are current before sourcing it. If the file is absent, obtain the token from the authorized local runtime or use an existing task-owned setup procedure. Do not print the token. Pass secrets through environment variables or private files, not command arguments or tracked artifacts.
- `scpaiueouiuiuiui` is the editable local authoring site. On this site, unauthenticated page changes through local Framerail may run as the built-in administrator (`user_id = -1`), as documented in `docs/local-authoring-boundary.md`. This does not apply to ordinary authoring on the `scp-wiki` and `scp-jp` mirrors. Read the boundary document before using this behavior.
- Deepwell tools and browser/session tools have different authentication requirements. Deepwell adapters that log in explicitly still need their configured session and actor inputs. Framerail's local authoring actor does not satisfy those requirements. Reuse existing verification and provisioning helpers and their private inputs. Scripts commonly use `DEEPWELL_RPC_TOKEN`, `WIKIDOT_VERIFY_ADMIN_EMAIL`, and `WIKIDOT_VERIFY_ADMIN_PASS`; some helpers provide development defaults. Check the script before asking the user to provide information already available locally.
- If no suitable persistent runtime exists, the agent may create a temporary local runtime, generate its service token, create test actors, pages, files, and revisions, run checks, and remove disposable resources afterward. Follow the standing-data and destructive-operation restrictions in this file. Ask the user only when required external or private access cannot be obtained or provisioned locally, or when approval is required for a destructive or out-of-repository operation.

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
- **Wikidot source corpus:** Before fetching Wikidot page source manually, read `/home/roku/src/Rokurolize/scp-wiki-translation/corpus/README.md`. The shared corpus is at `/home/roku/src/Rokurolize/scp-wiki-translation/corpus`. Page source files use `<branch>/pages/<slug>/source.wikidot.txt`, such as `en/pages/component:betterfootnotes/source.wikidot.txt` and `jp/pages/component:betterfootnotes/source.wikidot.txt`. Store page source in the shared corpus, but do not assume it is current. Check its `current.json` and acquisition records against any newer retained live observations in Theme Lab or another repository. If newer evidence exists, refresh the affected corpus entry before using it. Do not substitute an independently saved snapshot.
- **Wikidot acquisition tools:** The corpus fetcher is in `/home/roku/src/Rokurolize/scp-wiki-translation`, including `scripts/fetch_wikidot.py`, `scripts/corpus_sync.py`, and `scp_wiki_wikidot/`. The direct Ajax client is the local fork at `/home/roku/src/Rokurolize/wikidot.py`. Before bypassing the corpus tools, read `/home/roku/src/Rokurolize/wikidot.py/AGENTS.md`, then `llms.txt` in the same repository. Direct read-only access uses `client.site.get(<site>).page.get(<slug>).source.wiki_text`. Theme Lab's `acquire_wikidot_source.py` can collect evidence but does not replace the shared corpus checks.
- **Runtime identity:** Read `docs/deployment/runtime-drift-policy.md` before promoting candidates, measuring standing, or fixing runtime drift.
- **Cargo build storage:** Read `docs/development/cargo-target-policy.md` before candidate builds or cleaning build targets.
- **Issues and PRs:** `.github/issue-policy.json` owns fork routing, triage-label roles, external-PR triage, batched-read rules, command templates, and wayfinding constraints; the shell hook blocks unscoped or looped `gh` issue/PR operations.
- **Domain documentation:** Read `docs/agents/domain.md` before creating or reorganizing domain documentation.
