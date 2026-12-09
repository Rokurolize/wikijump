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

Pinned toolchains: Rust `nightly` (`rust-toolchain.toml`, edition `2024`, MSRV `1.95.0`), Node `26.14.0`, and `pnpm` `12.26.0` (`framerail/package.json`). There is no PHP runtime in this repository; `framerail/src/routes/(app)/ajax-module-connector.php` and `xml-rpc-api.php` are SvelteKit TypeScript route directories emulating Wikidot endpoints. Run `scripts/preflight.sh` (or `scripts/preflight.sh --final` for full validation) from a login shell or environment with `$HOME/.cargo/bin` on `PATH`.

## License

Wikijump is available under the [GNU Affero General Public License 3.0](https://www.gnu.org/licenses/agpl-3.0.en.html) (AGPL 3.0).

```
Wikijump - FOSS Wiki Software for Writing Communities
Copyright (c) 2019-2026, Wikijump Team

Based on Wikidot - free wiki collaboration software
Copyright (c) 2008, Wikidot Inc.
```

Some directories carry wiki-derived third-party content under CC BY-SA 3.0 (the Theme Lab fonts mostly under OFL 1.1), declared per area in their attribution files; the license texts are in [LICENSES/](LICENSES/).
