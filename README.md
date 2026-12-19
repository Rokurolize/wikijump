# Wikijump

<p align="center">
  <a href="https://github.com/Rokurolize/wikijump/actions/workflows/pr-checks.yml?query=branch%3Adevelop">
    <img src="https://github.com/Rokurolize/wikijump/actions/workflows/pr-checks.yml/badge.svg?branch=develop"
         alt="Pull request checks status on develop">
  </a>

  <a href="https://github.com/Rokurolize/wikijump/actions/workflows/consolidated-validation.yml?query=branch%3Adevelop">
    <img src="https://github.com/Rokurolize/wikijump/actions/workflows/consolidated-validation.yml/badge.svg?branch=develop"
         alt="Consolidated validation status on develop">
  </a>
</p>

This repository is Rokurolize's fork of [scpwiki/wikijump](https://github.com/scpwiki/wikijump), and it is where Wikijump development happens; the upstream repository is a reference, not a destination for pull requests. The fork develops Wikijump as a Wikidot-compatible emulator: when documentation, tests, or local output disagree with a controlled live observation of Wikidot, the live behavior is canonical.

See [install/local/README.md](install/local/README.md) for running a local instance, the [Wikijump Glossary](docs/glossary.md) for terminology, and [contributing.md](docs/contributing.md) for contributing to the project.

## Architecture and toolchain

The default integration branch on `Rokurolize/wikijump` is `develop`. The repository contains `deepwell/` (`deepwell-core`, `deepwell/shell/`, and `relation-impl-derive`), `framerail/` (SvelteKit frontend), `wws/` (Wikijump Web Services), `locales/` (including `locales/validator`), and `install/` (local and standing deployment tooling).

Pinned toolchains: Rust `stable` (`rust-toolchain.toml`, edition `2024`, MSRV `1.95.0`), Node `26.15.1`, and `pnpm` `12.28.0` (`framerail/package.json`). There is no PHP runtime in this repository; `framerail/src/routes/(app)/ajax-module-connector.php` and `xml-rpc-api.php` are SvelteKit TypeScript route directories emulating Wikidot endpoints. Run `scripts/preflight.sh` (or `scripts/preflight.sh --final` for full validation) from a login shell or environment with `$HOME/.cargo/bin` on `PATH`.

## Documentation and developer tooling

- **Developer documentation portal**: Interactive SvelteKit documentation site at `framerail/src/routes/(native)/[x+2d]/docs/+page.svelte` (backed by `framerail/src/lib/docs/developer-docs.ts`) covering architecture, OpenAPI 3.1.0 RPC schemas, Svelte components, TypeScript TSDoc standards, Rust services, Data Forms Revitalization, and the MediaWiki Wikitext Rosetta Guide (`framerail/src/lib/docs/mediawiki-rosetta.ts`).
- **DEEPWELL backend services**: Site-wide source search (`deepwell/src/services/wikigrep/`), operational-transformation collaborative editing (`deepwell/src/services/collaborative_edit/`), revitalized Data Forms (`deepwell/src/services/data_form/revitalized.rs`), OpenAPI 3.1.0 conversion and JSON Schema verification (`deepwell/src/services/openapi/`), and the one-time offline Wikidot administrative bridge (`deepwell/src/services/import/admin_bridge.rs` and `deepwell/importer/wikidot_admin_bridge.py`).
- **Framerail editor and i18n**: CodeMirror 6 Sheaf editor state persistence (`framerail/src/lib/editor/state.ts`), settings menu (`framerail/src/lib/component/SheafSettingsMenu.svelte`), RTL test locale (`locales/test-locales/sheaf/ar-x-rtl.ftl` and `framerail/src/lib/editor/rtl-locale.ts`), and TSDoc conformance enforcement (`framerail/tsdoc.json` and `pnpm --dir framerail lint:tsdoc`).
- **Core reference guides**: [Glossary](docs/glossary.md), [Contributing](docs/contributing.md), [FTML Boundary](docs/ftml-boundary.md), [DOM Compatibility](docs/dom-compatibility.md), [Limits](docs/limits.md), [Modules](docs/modules.md), [Relations](docs/relations.md), [Site Backup Format](docs/site-backup-format.md), and [Audit Log](docs/audit-log.md).

## License

Wikijump is available under the [GNU Affero General Public License 3.0](https://www.gnu.org/licenses/agpl-3.0.en.html) (AGPL 3.0).

```
Wikijump - FOSS Wiki Software for Writing Communities
Copyright (c) 2019-2026, Wikijump Team

Based on Wikidot - free wiki collaboration software
Copyright (c) 2008, Wikidot Inc.
```

Some directories carry wiki-derived third-party content under CC BY-SA 3.0 (the Theme Lab fonts mostly under OFL 1.1), declared per area in their attribution files; the license texts are in [LICENSES/](LICENSES/).

<!-- Coverage shape demo (cov-w4, 2026-12-19): docs-only change, do not merge. -->
