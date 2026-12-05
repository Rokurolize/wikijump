# Wikidot compatibility maintenance

Routine compatibility regression is offline. `install/local/wikidot-verification/compat-checks.json` owns which compatibility gates a changed path triggers; missing frozen responses fail closed rather than consulting Wikidot, WDFiles, a theme CDN, a font origin, or a developer home directory.

Behavior authority is, in order, provenance-backed live evidence, the specifications and live-observation data, and checked-in fixtures. Local Wikijump output proves implementation only and must not become its own golden file. Learn an unknown Wikidot behavior once, reduce it to a compact fixture, and test that fixture offline thereafter; do not sample away known behavior because test volume is inconvenient.

`install/local/wikidot-verification/scripts/compare-assembled-pages.mjs` compares a configurable assembled-page set from supplied observations. Frozen capture, live read-only verification, and local or Standing output stay distinct provenance, and screenshot hashes plus layout traces are a separate visual verdict from the structural DOM diff.

Use `evidence.md` for external acquisition and browser comparison, `runtime.md` for candidate and standing runtimes, and `execution.md` for long-running work.
