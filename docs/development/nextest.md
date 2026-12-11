# Cargo Nextest in Deepwell

Deepwell uses `cargo-nextest` for isolated per-test process execution and per-test timeout enforcement configured in `deepwell/.config/nextest.toml`.

## Profiles

- `default`: Enforces a 15s slow-timeout with explicit overrides for heavy boundary integration fixtures.
- `preflight`: Disables `fail-fast` for full preflight runs (`scripts/preflight.sh --final`).
- `ci`: Enables pass/flaky status reporting with `fail-fast = false`.
- `low-mem`: Caps `test-threads = 2` to stay within memory limits on constrained hosts.

## Usage

```bash
cargo nextest run --manifest-path deepwell/Cargo.toml -p deepwell-core --lib --profile low-mem
```
