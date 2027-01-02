# Local Wikidot verification tools

These tools import frozen Wikidot corpus data, inspect local runtimes, capture browser output, and compare local behavior with provenance-backed Wikidot evidence. Expected behavior comes from frozen corpus data, reviewed policy, or checked-in fixtures, never from current local output.

## Routine compatibility regression is offline

Routine regression consumes repository-owned frozen observations and does not reacquire Wikidot, WDFiles, theme CDNs, fonts, or other public resources. `install/local/wikidot-verification/compat-checks.json` owns which compatibility gates a changed path triggers in preflight and targeted CI.

- `pnpm --dir install/local/wikidot-verification offline` runs the hermetic contract/unit suite and checked-in syntax differential.
- `pnpm --dir install/local/wikidot-verification offline:products` runs the product-owned WWS, Framerail, and Deepwell regression suites with external networking denied.
- `pnpm --dir install/local/wikidot-verification offline:portable` runs both layers and is the fresh-checkout compatibility gate.
- `pnpm --dir install/local/wikidot-verification offline:browser` runs the sealed SCP-9506 browser oracle against local standing.
- `pnpm --dir install/local/wikidot-verification offline:all` runs the portable gate plus the browser oracle.

Live-reference capture, authenticated probes, and sandbox mutations are discovery tools only. They are never prerequisites for ordinary regression. After reviewed acquisition, reduce the observation to a checked-in fixture and test it offline thereafter.

## Deepwell test stacks seed once

`scripts/run-deepwell-integration-validation.mjs` runs Deepwell tests against task-owned PostgreSQL, Valkey, and MinIO containers. A keyed seed capture is prepared once and restored into each stack when valid; capture failure or invalid restore falls back to ordinary seeding with a loud log. Capture identity covers migrations, seeder inputs, locales, Deepwell configuration, the binary, and service image IDs. `WIKIJUMP_DEEPWELL_SEED_CAPTURE=off` forces fresh seeding, `WIKIJUMP_DEEPWELL_SEED_CAPTURE=<dir>` uses one prepared capture, and `WIKIJUMP_DEEPWELL_SEED_CAPTURE_ROOT=<dir>` chooses the cache root.

## Syntax differential runner

The syntax differential freezes anonymous live Wikidot previews once, then streams the same context-free syntax cases through the exact FTML revision pinned by Deepwell. The starter matrix is `fixtures/syntax-differential/preview-cases.jsonl`; routine regression is `pnpm --dir install/local/wikidot-verification offline:syntax`. New references are captured with the repository-pinned Python environment and `scripts/capture_wikidot_preview_references.py`; the lower-level `run-syntax-differential.mjs` remains available for explicitly chosen diagnostic renderers.

The verdict compares parsed DOM tree, DOM signature, and visible text, retaining raw fragments and renderer/evidence identity for diagnosis. `syntax-dispositions` is the reviewed exception checker. It accepts only the policy's named boundary categories keyed by case ID and source hash; unknown mismatches, changed sources, runner errors, missing cases, resolved exceptions, and runtime-tier entries fail closed. `wikijump-runtime` cases are not syntax exceptions; exercise them through the saved-page runtime lane.

Related offline maintenance tools report and repair mirrored-source drift, import mirrored site icons, and verify corpus import integrity. Use `report-mirror-include-drift.mjs` read-only before repair; repair by applying a manifest with `--create-mode db --replace-existing`, rerendering dependents, and rerunning the report. `import-mirror-site-icons.mjs` refreshes source-declared site icons through the identity-bound evidence cache. `verify-corpus-import-integrity.mjs` rehashes manifest sources and checks current revision source, provenance, import state, and selected rendered-body presence without printing imported wikitext. Corpus attachments use descriptor-bearing direct staging; RPC attachment creation is rejected for that path.

## Wikijump identifier leaks

Imported content must carry Wikidot DOM names rather than Wikijump `wj-` identifiers. `pnpm --dir install/local/wikidot-verification wikijump-identifier-leaks -- --site scp-wiki --rpc-url http://127.0.0.1:2747/jsonrpc` renders the construct battery through loopback Deepwell anonymous preview and fails on `wj-` classes, tags, ids, `data-wj-` attributes, or render errors. The RPC URL must be loopback.

## Owner-ledger capture export timestamps

Owner-ledger capture records keep two distinct times: `html_captured_at` is the original per-page HTML capture time from the owner ledger (`page_html.captured_at`), and `source_observed_at` is the successful owner source observation time (`page_entities.observed_at`). The capture record also carries `observed_at` and `received_at` as source observation time for compatibility; it never substitutes HTML capture time, acquisition-run clocks, or server watermarks for source observation time.

The exporter resolves source observation time as `capture.source_observed_at`, then `capture.observed_at`, then `capture.received_at`, then the export run start, and uses it for snapshot `observed_at`, observation `observed_at`, index `last_observed_at` and `last_status_confirmed_at`, and response envelope `received_at`. HTML provenance stays truthful and explicit: snapshots keep `html_capture_method` and include `html_captured_at` when the capture supplies it, without inferring a later per-page HTML fetch. Ordinary transports that do not supply `html_captured_at` keep their existing snapshot bytes.

Per-run observation provenance (`run_id`, `observed_at`, and top-level `html_captured_at`) is excluded from the immutable snapshot content binding, so existing snapshots are never rewritten and repeat exports do not conflict. Consumers that compare snapshots immutably, including the translation corpus ingest snapshot binding, must exclude the same fields; otherwise a new export snapshot carrying `html_captured_at` conflicts with a pre-existing snapshot that lacks it.

Terminal `tombstone` lifecycle events may carry optional `prior_binding_valid_to`, the closed old slug binding's `valid_to` for a same-slug replacement. The owner-ledger reader emits it only when a closed binding for the same entity and slug and a same-slug replacement binding owned by another entity prove the old binding identity; rename events reject it, and event merging keeps the proven value while rejecting conflicts. The translation verifier compares the replacement's source observation against `prior_binding_valid_to` and rejects same-slug replacement unless the observation is strictly later.

## Corpus-pinned compatibility rules

`pnpm --dir install/local/wikidot-verification corpus-pinned-literals` checks whether source-matching string literals are page-content pins rather than generalized Wikidot behavior. Long matches rare in the supplied corpus lanes are findings; shorter matches are notices because markup vocabulary can be rare without being page-specific. `--strict` turns findings into failures. `fixtures/corpus-pinned-literals/allowlist.json` accepts only forms genuinely constituting Wikidot behavior and requires at least two live observations per entry. A clean report is not proof that conjunctions or other non-literal rules generalize.

## Python environment

Authenticated Wikidot helpers use this component's private `.venv`, created or refreshed by `install/local/wikidot-verification/scripts/setup-python-env.sh`. The environment is hash-locked, bootstraps locked pip/certifi first, fetches only the pinned `Rokurolize/wikidot.py` commit, verifies `HEAD`, and never imports from a mutable host checkout. Credentials remain environment-only inputs.

## Read-only browser capture

`scripts/capture-browser-rendering.mjs` uses the fixed host-wide capture lock and durable request-gate state. External evidence is cache-first, acquisition is single-flight and sealed before reuse, exact local origins are exempt only in their canonical standing form, service workers and WebSockets are blocked, and missing or malformed durable state blocks later capture until reviewed. `--source-only` performs anonymous source inspection without the local context.

Capture states must be stable and non-mutating: search fill, focus, hover, scroll, safe hash targets, and explicitly listed navigation/tab/collapsible/credit controls only. Excluded source request prefixes are recorded evidence boundaries, not a way to hide required platform markup or first-party behavior.

## Assembled-page comparison

`scripts/compare-assembled-pages.mjs` compares assembled Wikidot and Wikijump pages from a configurable page set. The shipped set `fixtures/assembled-pages/scp-wiki-representative.json` covers the scp-wiki front page (`/` and `/main`), the article `scp-173`, the series hub `scp-series`, and the image-block component `component:image-block`. Structural checks compare normalized DOM structure, titles, page-option actions, module output, image and file URLs, and key text. Visual checks compare supplied screenshot hashes and layout traces at 390, 768, and 1280 pixels and stay in their own verdict, separate from the structural verdict. Reference observations use provenance `frozen_capture` with an evidence id, or `live_readonly` with `read_only: true`. Subject observations use provenance `local` or `standing` and carry the runtime origin.

The structural normalizer records the noise classes it rewrites: CSP nonces, CSRF and session fields, timestamps, and declared sync-lag rows, plus the hostname, request-id, cache-buster, module-id, page-id, and hex-id channels shared with render comparison. A `heading_text` region masks the immediately following list container (`ul`, `ol`, `table`, or a list-pages box) or the immediately following run of row elements, and it keeps the heading. `element_id` and `class_token` regions keep the container shell and drop its interior. Revision numbers, rating counts, and other text outside those regions stay in the comparison. The front-page set declares `Newest Pages` and `Hot Pages` as sync-lag headings because those rows move with import lag. The command reads the page set and the observation batch from disk and writes `verdict.json`. A `live_readonly` observation comes from a separate explicit read-only capture.

```
node install/local/wikidot-verification/scripts/compare-assembled-pages.mjs --page-set install/local/wikidot-verification/fixtures/assembled-pages/scp-wiki-representative.json --observations batch.json --output-dir DIR
```

## Standing browser parity

`scripts/run-standing-browser-parity.mjs` is the standing-promotion browser check. `install/standing/promote.py` owns its candidate and standing invocations; both compare the maintained production-theme canaries with retained live evidence and replay public resources without external requests. The reference is recaptured with `--mode live-reference` only when the canary contract or live pages change. Candidate mode never targets port 443; standing mode intentionally uses the canonical port-443 authorities because origin and port affect CSP and resource semantics. Results are written as `standing-browser-parity.json`.

## Bounded corpus page discussion import

`capture-corpus-discussion-identities.py` is an explicit anonymous discovery tool, not CI acquisition. `build-corpus-discussion-manifest.mjs` is offline and binds complete corpus membership, immutable post payloads, retained source inventory, and hashes in `wikijump.corpus_discussion_import_manifest.v1`. Apply the manifest only through the existing trusted Deepwell service and platform-staff actor.

The bounded import preserves source category/thread/post IDs and reply links, appends changed post revisions, journals provenance, is idempotent for identical snapshots, and fails closed for older or conflicting observations, foreign IDs, local revisions, ambiguous containers, unobserved removals, and unobserved restores. Public identity observations populate `known_user` and descriptive metadata without creating login accounts, roles, sessions, registration dates, or full profiles. Source edits create revisions without fabricating missing history. Renderer epoch 17 marks the persisted rendering change; candidates still require source-owned rerender/finalizer completion, and standing still requires normal promotion and fresh browser proof.
