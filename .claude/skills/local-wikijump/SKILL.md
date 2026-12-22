---
name: local-wikijump
description: "Use for the local Wikijump Docker stack: compose startup and Caddy/HTTPS debugging, local endpoints and environment variables, Deepwell tokens or local auth helpers, or authoring and membership on local sites (scpaiueouiuiuiui versus scp-wiki/scp-jp mirrors)."
---

# Local Wikijump

- **Local Docker stack (deploy.py):** Read `docs/agents/local-stack-notes.md` when debugging or scripting compose startup order, `DEEPWELL_RPC_TOKEN`, Deepwell `ping`, Caddy/HTTPS on port 18443, or host-based `curl` checks. It points at existing install and development docs; it does not replace them.
- **Active endpoints & env vars:** Check `docker ps` and `docker port` before choosing an endpoint; persistent local dev serves Deepwell at `http://127.0.0.1:2747/jsonrpc` (also Theme Lab's default) and Wikijump at `https://scpaiueouiuiuiui.wikijump.dev.localhost:18443` (hostnames: `install/local/README.md`), while temporary stacks use task-owned endpoints. Pass only required env vars (`scripts/check-environment-truth.mjs` owns nonstandard Theme Lab variables).
- **Tokens & auth boundaries:** Local Deepwell tokens may live in the shell or `/tmp/opencode/local-dev.env` (`DEEPWELL_RPC_TOKEN`—verify currency before sourcing, never print). On editable `scpaiueouiuiuiui`, local Framerail unauthenticated edits may run as built-in admin (`user_id = -1`; see `docs/local-authoring-boundary.md`—never applies to `scp-wiki`/`scp-jp` mirrors). Explicit Deepwell/browser auth scripts still require their configured inputs (`DEEPWELL_RPC_TOKEN`, `WIKIDOT_VERIFY_ADMIN_EMAIL`, `WIKIDOT_VERIFY_ADMIN_PASS`, or script defaults); reuse existing verification helpers.
- **Mirror sites:** `scp-wiki`, `scp-jp`, and other official Wikidot branch sites are mirrors. Make local authoring changes in `scpaiueouiuiuiui` unless the task explicitly requires a mirror import or repair. Read `docs/local-authoring-boundary.md` before authoring or membership work.
