# Long-running work

## Waiting

Wait on long builds, validation, promotion, and browser campaigns under a watchdog cap. When the cap expires, dump the current stage, elapsed time, and waited-on process state before stopping anything.

## Batching

Use bounded batches within the known database pool for thousands of homogeneous render or import items. Retry a small tail individually; once a failure mode is known, separate heavy pages and retry them at low concurrency.

## Validation cadence

Develop with focused tests and validate the coherent batch once. Keep `RUSTFLAGS` stable to avoid full rebuilds. Run warnings-as-errors Clippy once per batch before pushing.

On WSL, check the user memory guard before treating a `rustc` or test SIGTERM as a product/test failure. `wsl-memory-guard.service` (`~/.config/systemd/user/wsl-memory-guard.sh`) does not cap processes by RSS; when `MemAvailable` stays below max(4 GiB, total/6) for three samples, or drops below max(2 GiB, total/12), it terminates the user's largest process. Parallel heavy Rust work across worktrees (compiles, test shards, image builds) is what triggers it, so keep concurrent heavy jobs within the VM's memory and serialize them across worktrees. Keep the guard enabled.

If an integration test fails from a missing environment or a shared-fixture race, reproduce it alone on a clean baseline before editing source.
