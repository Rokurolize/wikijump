# Cargo target policy

This repository contains three independently locked Rust build roots rather than one repository-wide Cargo workspace: `deepwell`, `wws`, and `locales/validator`. Deepwell is itself a Cargo workspace rooted at `deepwell/Cargo.toml` and owning `deepwell/Cargo.lock`; its validation commands select that workspace (`--workspace` for Cargo test, Clippy, and nextest, and `--all` for cargo fmt). The compile-time `deepwell-relation-impl-derive` path dependency is explicitly excluded from workspace membership so workspace test selection remains exactly equivalent to the legacy package selection; cargo fmt's `--all` still formats local path dependencies, including that crate. The three build roots keep separate lock files and package boundaries, but they share one repository-level Cargo target directory through `.cargo/config.toml`:

```text
wikijump/target/
```

The shared directory is the normal development cache. It prevents the same
dependency graph and compiler output from being duplicated under each package.
The package manifests keep the ordinary `dev` and `test` profiles compact by
using line-table debug information for the package under development and no
debug information for dependencies. Use the explicit `debugging` profile when
full symbols are needed:

```sh
cargo test --manifest-path deepwell/Cargo.toml --workspace --profile debugging
```

The `debugging` profile is for diagnosis, not the default development loop.
`release` remains the production profile; Deepwell keeps link-time
optimisation enabled there. Standing promotion images use Deepwell's `standing`
profile instead: release optimisation without whole-program LTO, with
incremental compilation, so a source change rebuilds in minutes.

## Candidate and rollback builds

Promotion and rehearsal images are built inside Docker by
`install/local/wikidot-verification/scripts/build-promotion-candidate-images.mjs`
(called by `install/standing/promote.py`),
never from a host `target/` directory. Their compiler state lives in BuildKit
cache mounts: the cargo registry and Git caches, and the target directories
`id=deepwell-target` and `id=wws-release-target`. Those caches are content
addressed by the build inputs; an image is identified by its image ID and the
commit, tree, and FTML labels on it, not by a target-directory path. Reclaim
them with `docker builder prune`, never by deleting Docker's storage
directories, and keep the current and rollback standing images (see
`docs/deployment/runtime-drift-policy.md`).

## Barrier target directories

`scripts/preflight.sh` runs its check groups in two waves for `--final` (or any `--jobs` other than 1). The Deepwell lint group runs in wave 1 and the Deepwell test group in wave 2, so the two never overlap: both use the canonical target directory, and the test build reuses the lint build's artifacts. The WWS and locales groups run beside the Deepwell tests in wave 2, and Cargo locks a target directory for the whole build, so those two build in their own `target/preflight/wws` and `target/preflight/locales` (under `PREFLIGHT_TARGET_ROOT`, default `target/preflight`). Every preflight target lives inside the checkout, so removing a worktree reclaims its preflight build state with it; an out-of-tree `PREFLIGHT_TARGET_ROOT` override records its owning checkout in a `.repo-root` file at the root, so a reaper can tell a live root from an orphaned one. When groups run side by side, preflight divides `CARGO_BUILD_JOBS` (or the online core count when it is unset) across the selected Rust groups so their aggregate compiler width stays at the caller budget instead of multiplying it. Preflight exports `CARGO_INCREMENTAL=0` unless the caller sets it: a one-shot verification build never reuses incremental state, incremental output is the largest part of a target directory, and sccache does not cache incremental invocations. Before running, preflight refuses to start when the volume holding the checkout has less than `PREFLIGHT_MIN_FREE_GIB` GiB free (default 60). Any change to this target layout updates this section in the same PR.

## Safe cleanup

Before cleanup, verify that no `cargo`, `rustc`, candidate builder, or lease is
using the target. Inspect the effect first:

```sh
cargo clean --dry-run --manifest-path deepwell/Cargo.toml --profile dev
cargo clean --dry-run --manifest-path deepwell/Cargo.toml --release
```

Apply cleanup only to the canonical target or to an explicitly identified,
expired candidate target. Do not use a broad filesystem deletion to reclaim
space, and do not delete a runtime volume as part of this procedure.

This policy follows Cargo's documented target-directory, profile, build-cache,
and `cargo clean` controls:

- <https://doc.rust-lang.org/cargo/reference/workspaces.html>
- <https://doc.rust-lang.org/cargo/reference/config.html>
- <https://doc.rust-lang.org/cargo/reference/profiles.html>
- <https://doc.rust-lang.org/cargo/reference/build-cache.html>
- <https://doc.rust-lang.org/cargo/commands/cargo-clean.html>
- <https://doc.rust-lang.org/cargo/guide/build-performance.html>
