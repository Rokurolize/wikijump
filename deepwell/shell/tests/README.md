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

Run the full integration suite through the task-owned runner, which provisions PostgreSQL, Valkey, and S3-compatible object-storage stacks, prepares and restores a keyed seed capture (unless `WIKIJUMP_DEEPWELL_SEED_CAPTURE=off`), and executes sharded `cargo-nextest` partitions with `--test-threads 1`:

```sh
node install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs
```

The tests deliberately share the seeded database inside each stack and exercise row-locking paths, so running stateful integration cases concurrently against the same database can deadlock otherwise. Set `WIKIJUMP_DEEPWELL_TEST_SHARDS` to control parallel shard count (defaulting to `12` in `scripts/preflight.sh` and `3` in GitHub Actions); pass `cargo-test` filters before `--` and harness arguments after `--`.

If you are running manually against an already provisioned local stack instead of the task-owned runner, run serially with an 8 MiB test-thread stack (`RUST_MIN_STACK=8388608 cargo test --workspace -- --test-threads 1`), because some renderer compatibility regressions exceed Rust's default test-thread stack in debug builds.

### Known contention timeouts

Three tests pass in isolation but hit the default 15-second per-test nextest cap while many task-owned stacks run side by side. They are not known functional failures and must not be marked `#[ignore]` merely for being slow under shard contention; `deepwell/.config/nextest.toml` grants them explicit per-test timeouts (`120s` or `180s`), and you should rerun any timed-out test unloaded before treating its result as a verdict.

- `listpages_perpage_renders_wikidot_pager_controls` (`shell/tests/page.rs`): `120s` override in `deepwell/.config/nextest.toml`.
- `foreign_source::namespaced_foreign_snapshots_resolve_the_fogwalker_chain` (`shell/tests/page/foreign_source.rs`): `120s` override in `deepwell/.config/nextest.toml`.
- `text_block_rerender_race::older_rerender_does_not_overwrite_newer_blocks` (`shell/tests/integration_c/text_block_rerender_race.rs`): `180s` override in `deepwell/.config/nextest.toml`.

GitHub Actions executes this integration suite in `.github/workflows/consolidated-validation.yml` (nightly and manual dispatch, 3 shards) and `.github/workflows/codecov.yml` (`deepwell-integration-coverage`, 3 shards on pushes to `develop`, dispatch, and `codecov.yml` changes). Targeted checks in `.github/workflows/pr-checks.yml` remain the pull-request merge signal.

### Quickstart Examples

If you're testing stateless methods (e.g. string translation, Caddyfile generation), then see [`tests/integration_b/locale.rs`](./integration_b/locale.rs).

If you're testing stateful methods (e.g. user creation, content filters), then see [`tests/page.rs`](./page.rs).

The suite builds as four test binaries: `page` and the `integration_a`, `integration_b`, and `integration_c` harnesses, each including its case files from a same-named subdirectory as modules rather than as standalone binaries. To add a case file, place it in one of those subdirectories (or `page/` for the `page` binary) and declare it with a `#[path = "..."] mod name;` entry in the harness, without its own `mod common;` declaration.

### Internals

Integration tests work by constructing a local `TestRunner` instance, which contains the `ServerState`, and starts a database transaction to contain all of the test's database changes. This instance can expose its `ServerContext` via the `.context()` method. This corresponds with the wrapping each JSONRPC method receives.

This database transaction is automatically rolled back when the test ends, regardless of whether or not the test itself passed. It uses the built-in configuration specified by `Config::integration_testing()`.

You can initialize this environment by running `TestRunner::setup().await` at the start of your integration test. This is found in the `common` module, which also has a series of useful helper functions and macros. It also contains `common::IP_ADDRESS` as a dummy value to pass in for JSONRPC requests which require the caller's IP address.

Ordinary fixture users that need to authenticate must be created through `common::create_verified_user`, or passed to `common::verify_fixture_user_email` after a registration endpoint under test creates them. These helpers use `UserService::update`'s production verification path, including live-email ownership and pending-claim displacement. Tests for verification, recovery, uniqueness, or authentication rejection that intentionally need an unverified account should continue to create that account directly and must not use the fixture helper.
