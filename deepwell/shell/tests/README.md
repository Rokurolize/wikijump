## DEEPWELL Integration Testing

Here, we use [Rust's integration testing](https://doc.rust-lang.org/rust-by-example/testing/integration_testing.html) to check the behavior of `deepwell` as a whole. This means that these tests lack access to its internal functions and **should call its JSONRPC API to affect change and verify outputs**. However, using "service" structs for immutable operations as part of test state assertions is acceptable.

To give a simple example, we can test that basic page operations work through a test that calls the following:
1. `page_get` (assert page doesn't exist)
2. `page_create`
3. `page_get` (assert page does exist)
4. `page_edit`
5. `page_get` (assert page has new content)
6. `page_delete`
7. `page_get` (assert page doesn't exist)

### Requirements

Integration testing runs real deepwell processing code when it receives requests, and so needs a local database, Redis/Valkey instance, and S3-compatible object store. All changes to the database are reverted, but reverting changes to the remaining two are not yet implemented. The code assumes that database migrations and seeding have already been run.

Run the full integration suite with one Rust test thread and an 8 MiB test-thread
stack:

```sh
RUST_MIN_STACK=8388608 cargo test --workspace -- --test-threads 1
```

The tests deliberately share the seeded database and exercise row-locking paths,
so running stateful integration cases concurrently can deadlock otherwise. Some
renderer compatibility regressions also exceed Rust's default test-thread stack
in debug builds. The repository preflight uses the same command.

If you are running Wikijump locally, all three backing services are provided for
you. Use the serial command above rather than an unconstrained `cargo test`.
More specifically, the suite needs the local database, cache, and files
services plus completed migrations and seeding.

### Known contention timeouts

Three tests pass in isolation but have hit the committed 15-second per-test nextest cap while many task-owned stacks run side by side. They are not known functional failures and must not be marked `#[ignore]` merely for being slow under shard contention; rerun a timed-out test unloaded before treating its result as a verdict.

- `listpages_perpage_renders_wikidot_pager_controls` (`shell/tests/page.rs`): isolated passes 6.93 s and 5.77 s; timed out in shard 2 of 12-way runs.
- `foreign_source::namespaced_foreign_snapshots_resolve_the_fogwalker_chain` (`shell/tests/page/foreign_source.rs`): isolated pass 4.21 s; timed out in shard 10 of a 12-way run.
- `text_block_rerender_race::older_rerender_does_not_overwrite_newer_blocks` (`shell/tests/integration_c/text_block_rerender_race.rs`): isolated pass 7.10 s and a post-merge unloaded recheck pass of 9.47 s; timed out in shard 8 of a 12-way run and shard 2 of a 6-way run.

The campaign record `/home/roku/.local/state/wikijump/muse-bhl/wj-parity-20261116/OC-SUITE-FIX.md` carries the full evidence, including `LANE/nofailfast3.log` and `LANE/final-rerun.log` (12-way reruns with zero `FAIL` lines and only contention `TIMEOUT`s), `LANE/final-6shards.log` (6 shards, 3038 tests passed, zero `FAIL` and zero `TIMEOUT`), `LANE/final-rebased-6shards.log` and `LANE/timeout-recheck.log` (the unloaded 9.47 s pass).

GitHub Actions intentionally does not execute this integration suite. The
maintained WSL preflight is the validation authority and runs the same
network-guarded serial command before merge.

### Quickstart Examples

If you're testing stateless methods (e.g. string translation, Caddyfile generation), then see [`tests/integration_b/locale.rs`](./integration_b/locale.rs).

If you're testing stateful methods (e.g. user creation, content filters), then see [`tests/page.rs`](./page.rs).

The suite builds as four test binaries: `page` and the `integration_a`, `integration_b`, and `integration_c` harnesses, each including its case files from a same-named subdirectory as modules rather than as standalone binaries. To add a case file, place it in one of those subdirectories (or `page/` for the `page` binary) and declare it with a `#[path = "..."] mod name;` entry in the harness, without its own `mod common;` declaration.

### Internals

Integration tests work by constructing a local `TestRunner` instance, which contains the `ServerState`, and starts a database transaction to contain all of the test's database changes. This instance can expose its `ServerContext` via the `.context()` method. This corresponds with the wrapping each JSONRPC method receives.

This database transaction is automatically rolled back when the test ends, regardless of whether or not the test itself passed. It uses the built-in configuration specified by `Config::integration_testing()`.

You can initialize this environment by running `TestRunner::setup().await` at the start of your integration test. This is found in the `common` module, which also has a series of useful helper functions and macros. It also contains `common::IP_ADDRESS` as a dummy value to pass in for JSONRPC requests which require the caller's IP address.

Ordinary fixture users that need to authenticate must be created through `common::create_verified_user`, or passed to `common::verify_fixture_user_email` after a registration endpoint under test creates them. These helpers use `UserService::update`'s production verification path, including live-email ownership and pending-claim displacement. Tests for verification, recovery, uniqueness, or authentication rejection that intentionally need an unverified account should continue to create that account directly and must not use the fixture helper.
