---
name: wikidot-compatibility
description: "Use for Wikidot compatibility work: offline regression, new evidence acquisition, live observations, DOM compatibility, imported IDs, compatibility checks and verification tools, browser comparison, domain documentation placement, and long-running validation or rerenders."
---

# Wikidot compatibility

- **Compatibility maintenance:** Read `docs/agents/compatibility/README.md` for normal regression testing and rules for new evidence acquisition.
- **Live evidence and sandbox changes:** Read `docs/agents/compatibility/evidence.md` before external capture, browser comparison, authenticated tests, test-owned changes, or decisions requiring paid services or external authorization.
- **Execution performance:** Read `docs/agents/compatibility/execution.md` for long-running tasks, expensive tests, or large rerenders.
- **DOM compatibility:** Read `docs/dom-compatibility.md` for expected DOM structure and appearance in browsers.
- **Imported IDs:** Read `docs/compatibility-ids.md` when changing imported identifier ranges.
- **Verification tools:** Read `install/local/wikidot-verification/README.md` before running or modifying compatibility checks, changing rendered constructs, testing candidates, replaying saved responses, or capturing browser output.
- **Compatibility checks:** `install/local/wikidot-verification/compat-checks.json` owns the path-triggered compatibility gates; preflight and targeted CI select them from changed paths.
- **Domain documentation:** Read `docs/agents/domain.md` before creating or reorganizing domain documentation.
