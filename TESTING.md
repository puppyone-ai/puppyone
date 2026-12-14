# PuppyOne Rust Testing Contract

The Rust test layering contract is defined in
[`tests/config/testing-contract.toml`](tests/config/testing-contract.toml) and enforced by
[`tools/check-test-layout.py`](tools/check-test-layout.py) (backed by `tools/source-index`).

## Test Layers

The [workspace manifest](Cargo.toml) defines the current members in `core/`,
`desktop/`, `host/` and `mobile/`. Each test must belong to **exactly one**
canonical layer module segment or feature-gated Cargo test target. Bare `#[ignore]` is forbidden.
Use `cargo metadata --no-deps --format-version 1` for the live inventory.
`tools/verify-native-editor.py` checks the production editor. Historical TS
migration checklists are not a gate; the Rust tests consume reviewed fixtures directly.
The three bindings in `tools/verify-native-oracles.py` exercise `fixtures/test-parity-oracle.json` only; they do not certify whole-product parity or replace workspace tests. The retired TS case inventory and its runner can be inspected at `43b7e55d2:fixtures/test-parity-contracts.json` and `43b7e55d2:tools/verify-test-parity.py`.

The optional legacy Host and managed installer interoperability drills require an explicit `PUPPYONE_PARITY_ROOT` at the commit in `fixtures/test-parity-reference.json`. Release preflight needs neither historical checkout. Keep the Electron → GPUI OTA drill in the release path.

| Layer | Canonical Module / Target | Cargo Feature | Allowed Scope | Forbidden Dependencies (AST-Enforced) | Run Command |
| --- | --- | --- | --- | --- | --- |
| **L1 `unit`** | `unit_tests` (`mod unit_tests` / `*_unit_tests.rs`) | *(default)* | Pure rules, parsers, state machines, and in-memory services with controlled fakes | `#[gpui::test]`, `std::fs`, `tempfile`, `cap_std`, `rusqlite`, `Command`, `portable_pty`, network, native engines, `#[ignore]` | `cargo test --workspace -- unit_tests::` (`cargo nextest run -P unit`) |
| **L2 `component`** | `component_tests` | *(default)* | Single UI controls, individual viewers (Markdown/CSV/Code), and feature panels under headless GPUI (`#[gpui::test]`) with controlled fakes | `std::fs`, `tempfile`, `cap_std`, `rusqlite`, `Command`, `portable_pty`, network, native engines, `#[ignore]` | `cargo test --workspace -- component_tests::` (`cargo nextest run -P component`) |
| **L3 `integration`** | `integration_tests` (or `<core|desktop>/*/tests/integration_*.rs`) | *(default)* | Real local filesystem/`cap-std`, Git CLI, SQLite, loopback HTTP/SSE/SSH, PTY, and full `Shell` window composition | Native OS rendering engines (`Pdfium`, `WebView`), `#[ignore]` | `cargo test --workspace -- integration_tests::` (`cargo nextest run -P integration`) |
| **L4a `e2e_native`** | `e2e_native_tests` (or `<core|desktop>/*/tests/e2e_native_*.rs`) | `native-probes` | Real OS native engines & sandboxes: PDFium, WKWebView/WebView2, macOS Seatbelt, real host PTY, built ViewerPack, Windows NSIS / Linux packages | Bare `#[ignore]` | `cargo test --workspace --features native-probes -- e2e_native_tests::` (`cargo nextest run -P e2e-native --features native-probes`) |
| **L4b `e2e_live`** | `e2e_live_tests` | `live-tests` | Deployed Cloud (`qubits`), dual-computer Host interop, installed external CLIs (Codex/Claude/Cursor/Pi/WorkBuddy), local Docker WebRTC/BYO | Bare `#[ignore]` | `cargo test --workspace --features live-tests -- e2e_live_tests::` |
| **L5 `architecture`** | `tools/check-*.py`, `tools/check-test-layout.py`, `tools/test_*.py` | *(none)* | AST, crate/UI/editor/platform boundaries, asset sync, test layout, tooling and release tests | Mutating worktree or network access | `python3 tools/verify.py --layer architecture` |
| **L6 `performance`** | `perf_bench_tests` / `perf_fuzz_tests` | `perf-bench` (benchmarks) | Core Text frame-cost & scaling benchmarks (`tools/bench-editor.py`), Markdown randomized pipeline fuzzing | Mixing benchmarks into default `cargo test`; overwriting baselines automatically | `python3 tools/bench-editor.py --check` / `cargo test --release --workspace --features perf-bench -- perf_bench_tests::` |

## Canonical Domains

Every test file maps deterministically to one of 15 canonical domains declared in
[`tests/config/testing-contract.toml`](tests/config/testing-contract.toml):

`agent`, `chat`, `cloud`, `computer-mode`, `editor`, `hosts`, `model-connections`,
`platform`, `release`, `settings`, `source-control`, `terminal`, `ui`, `workbench`, `workspace`.

## Key Engineering Rules

1. **Test at the lowest layer that proves the behavior.** Do not spin up `TempDir` or `#[gpui::test]` when a pure `unit_tests` case proves the rule.
2. **Never widen visibility solely for tests.** Keep crate-private white-box tests inside their owning crate under the canonical layer module (`unit_tests`, `component_tests`, `integration_tests`) so `pub(crate)` encapsulation holds and Cargo links only one binary per crate.
3. **Zero bare `#[ignore]`.** Expensive, native-engine, or live-environment tests must use Cargo feature gates (`native-probes`, `live-tests`, `perf-bench`) rather than `#[ignore]`.
4. **Zero orphan test files.** Every dedicated test module under a crate's `src/` must be mounted by an active `mod` declaration; unreachable test files fail `tools/check-test-layout.py`.
5. **Coverage is opt-in.** Default verification and release checks run the workspace tests without instrumentation or percentage thresholds. To measure production coverage separately, install `llvm-tools-preview` and `cargo-llvm-cov` 0.9.1, then run `python3 -B tools/verify-coverage.py`. `tools/source-index` automatically strips `#[cfg(test)]`, `test-support`, `dev-capture`, `native-probes`, `live-tests`, `perf-bench`, and `perf-fuzz` spans before computing line/branch coverage against [`fixtures/coverage-baseline.json`](fixtures/coverage-baseline.json).

## Common Commands

```bash
# Architecture and tooling; formatting and Clippy are separate
python3 tools/verify.py --layer architecture
cargo fmt --all -- --check
python3 tools/verify.py --only clippy

# Full layered verification suite with receipt
python3 tools/verify.py

# Run individual Rust test layers directly
cargo test --locked --workspace -- unit_tests::
cargo test --locked --workspace -- component_tests::
cargo test --locked --workspace -- integration_tests::
cargo test --locked --workspace --features native-probes -- e2e_native_tests:: --test-threads=1

# Replay the agent, cloud events and autosave fixtures with exact named Rust tests
python3 -B tools/verify-native-oracles.py

# Print live layer & domain breakdown
python3 tools/check-test-layout.py --stats
```
