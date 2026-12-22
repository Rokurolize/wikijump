---
name: worktree-and-build
description: "Use when setting up an isolated worktree, sharing sccache or pnpm caches, hydrating Framerail offline, cleaning merged worktrees, or before candidate builds or cleaning Cargo build targets."
---

# Worktree and build storage

- **Fast isolated worktrees & shared caches:** Branch off `origin/develop` with `git worktree add -b <branch> ~/worktrees/<slot> origin/develop` (never copy `target/` across worktrees). Keep canonical in-worktree `deepwell/target/` with `export PATH="$HOME/.cargo/bin:$PATH"` and `RUSTC_WRAPPER=sccache` (host `sccache.service` shares compiled Rust dependencies across worktrees automatically), hydrate Framerail in <1s via `pnpm --dir framerail install --frozen-lockfile --offline` (hard-linking from the shared pnpm store), and clean up merged slots with `git worktree remove ~/worktrees/<slot>`.
- **Cargo build storage:** Read `docs/development/cargo-target-policy.md` before candidate builds or cleaning build targets.
