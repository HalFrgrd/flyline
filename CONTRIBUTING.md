# Contributing

> [!IMPORTANT]
> On macOS you must first install a more recent version of Bash: `brew install bash`.
> Flyline can run on the old bash version that ships with macOS, but the build that comes with macOS doesn't support custom builtins.

## Building & Loading Locally

```bash
cargo build

# Load in a Bash session
enable -f target/debug/libflyline.so flyline

# Unload and restore readline
enable -d flyline
```

## Formatting & Code Quality

```bash
# Format the workspace
cargo xtask format

# Run CI checks locally (fmt --check, clippy, doc; add --test to include unit tests)
cargo xtask check --test
```

## Testing

### Unit Tests

```bash
cargo test --lib
```

Avoid running plain `cargo test` locally. It runs Docker based multi-version Bash integration tests that take a long time.

### End-to-End PTY Tests (`evp`)

E2E tests live in [crates/flyline-e2e/src/tests.rs](crates/flyline-e2e/src/tests.rs) and drive real Bash PTYs using [evp](https://github.com/HalFrgrd/evp) (`libghostty-vt`).

```bash
# Run all E2E tests (finds `evp` via --evp, $EVP_BIN, ../evp, or PATH)
cargo xtask e2e

# List or filter tests
cargo xtask e2e --list
cargo xtask e2e resize tab_completion

# Save .tape, .json, .raw, .stats, and .gif replays for any failing test
cargo xtask e2e --save-failures target/e2e-failures

# Run Docker Bash version integration tests (e.g. 5_3, 4_4_18, or all)
cargo xtask e2e --docker 5_3
```

## Pull Requests

- Run `cargo xtask format`, `cargo xtask check --test`, and `cargo xtask e2e` before opening a PR.
- If you are proposing a new feature, include a short demo recorded with [evp](https://github.com/HalFrgrd/evp).
- Keep your PR description concise and write it yourself. AI written PR descriptions will not be read.
