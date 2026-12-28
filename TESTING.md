# PuppyOne testing contract

Product tests live under `tests/`. In the Rust workspace, Client, Server, Agent, shared, Desktop and Mobile bridge tests follow a single, AST-enforced layering contract defined in
[`tests/config/testing-contract.toml`](tests/config/testing-contract.toml) and enforced by
[`tools/check-test-layout.py`](tools/check-test-layout.py) (backed by `tools/source-index`).

## Historical fixtures

`python3 -B tools/verify-native-oracles.py` checks three exact Rust tests against
`fixtures/test-parity-oracle.json`. `--inventory-only` lists the bindings without
issuing a receipt. These checks do not replace the workspace suites or certify
whole-product parity. `tools/verify-native-editor.py` checks the production editor.

Only explicit historical drills need an external checkout. Server and installer
interoperability use `PUPPYONE_PARITY_ROOT` pinned by `fixtures/test-parity-reference.json`;
asset importers that consume the original product use `PUPPYONE_PRODUCT_ROOT`
pinned by `tools/product-source.json`. These are distinct revisions.

## Finding and running tests

| Directory | Who runs it |
| --- | --- |
| `tests/architecture/python` | Fast gate and local architecture checks |
| `tests/regression/<domain>/<layer>/<crate>` | Impacted crates and desktop dependents on ordinary PRs and narrow pushes; full regression on the frozen candidate |
| `tests/regression/release/{node,python}` | Release tooling and CI policy checks |
| `tests/regression/workbench/unit/{ios,android}` | Xcode and Gradle unit targets |
| `tests/regression/chat/native/ios`, `tests/smoke/chat/{ios,android}` | XCUITest and Compose run on simulators or emulators using sample data |
| `tests/smoke/installation/{macos,windows,linux}` | Actual archive or installer checks on the corresponding OS |
| `tests/performance/<domain>/{bench,fuzz}` | Nightly and manual editor diagnostics. Short deterministic regression inputs stay in normal tests |
| `tests/config` | Layer, quarantine and platform selection data consumed by the runners |

Keep private Rust tests mounted from the original module using a gated `#[path = "..."] mod unit_tests;`
declaration. Use `native` and `live` as directory names for the native and live Rust layers.
Keep Cargo target names stable when moving a manifest's `[[test]]` source.
The source-index utility is an independent workspace with its own parser self-tests.
XcodeGen and the Android source sets point directly at the shared test tree.
A mobile smoke pass verifies sample-mode interactions. Distribution signing, device installation
and live account verification are separate from these checks.

Use `python3 -B tools/ci_plan.py mobile/ios/PuppyOne/Chat.swift` to preview a PR.
Use `python3 -B tools/ci_plan.py --event push --branch qubits --full desktop/app/src/main.rs`
for a desktop candidate. The planner combines both sides of renames. Missing diffs and unknown
source inputs widen the selection. The required Build check rejects unexpected skips. A quick
run never issues a release receipt. See [DEVELOPMENT.md](DEVELOPMENT.md) for promotion and evidence reuse.

For a frozen push the desktop Build requires macOS native, workspace and release checks, Windows
and Linux regression, both Server targets and the lightweight Windows installer checks. Linux packaging
and cross-compiling the phone bridge follow the full release diff. Native iOS and Android checks run
in Mobile acceptance independently. Nightly and manual diagnostics cover frame budgets and long fuzzing.

Automatic Windows installer checks use the real NSIS template with tiny payloads and the already
compiled Rust updater probe. The probe rejects an incorrect digest, publisher and signature. Its
120-second execution budget is telemetry. Only a standalone **Rust cross-platform CI** dispatch with
`signed_product_pair=true` also builds and exercises the two complete test-signed products. The
temporary installers, feed and public certificate have a run-bound digest and cannot enter publication.
Retry a failed smoke job within its original run while the inputs are retained.

Internal and Stable install their own product bytes and verify the application, PuppyOne CLI, PDFium,
registration, launch and Server handshake. Stable also checks a manual upgrade from the previous public
release using its GitHub SHA-256 and tag. A trapped Server, changed workspace or preferences, invalid
installer or incomplete uninstall blocks publication. Unsigned releases require an explicit acknowledgement
and receive no automatic updates. Authenticode mode additionally requires a trusted signed public baseline,
a matching publisher and a successful update through the real Rust updater using the candidate feed.
The two test-signed fixtures cannot qualify an unsigned public baseline.

To time one release, pass only its frozen pushes, related Internal and promotion runs and one
successful Stable run to `python3 -B tools/ci_health.py owner/repo --release-runs ID ID ...`.
Elapsed time spans the first push through Stable, including retries and operator delay. The first
failed job is measured at completion. Start latency includes dependencies and approvals. Compilation
counts cover the per-platform app and SDK component steps, excluding tests and in-job signing builds.

## Test Layers

Every Rust workspace test function must belong to **exactly one**
canonical layer module segment or feature-gated Cargo test target. Bare `#[ignore]` is forbidden.

| Layer | Canonical Module / Target | Cargo Feature | Allowed Scope | Forbidden Dependencies (AST-Enforced) | Run Command |
| --- | --- | --- | --- | --- | --- |
| **L1 `unit`** | `unit_tests` (`mod unit_tests` / `*_unit_tests.rs`) | *(default)* | Pure rules, parsers, state machines, and in-memory services with controlled fakes | `#[gpui::test]`, `std::fs`, `tempfile`, `cap_std`, `rusqlite`, `Command`, `portable_pty`, network, native engines, `#[ignore]` | `cargo test --workspace -- unit_tests::` (`cargo nextest run -P unit`) |
| **L2 `component`** | `component_tests` | *(default)* | Single UI controls, individual viewers (Markdown/CSV/Code), and feature panels under headless GPUI (`#[gpui::test]`) with controlled fakes | `std::fs`, `tempfile`, `cap_std`, `rusqlite`, `Command`, `portable_pty`, network, native engines, `#[ignore]` | `cargo test --workspace -- component_tests::` (`cargo nextest run -P component`) |
| **L3 `integration`** | `integration_tests` (or `[[test]] integration_*`) | *(default)* | Real local filesystem/`cap-std`, Git CLI, SQLite, loopback HTTP/SSE/SSH, PTY, and full `Shell` window composition | Native OS rendering engines (`Pdfium`, `WebView`), `#[ignore]` | `cargo test --workspace -- integration_tests::` (`cargo nextest run -P integration`) |
| **L4a `e2e_native`** | `e2e_native_tests` (or `[[test]] e2e_native_*`) | `native-probes` | Real OS native engines & sandboxes: PDFium, WKWebView/WebView2, macOS Seatbelt, real Server PTY, built ViewerPack, Windows NSIS / Linux packages | Bare `#[ignore]` | `cargo test --workspace --features native-probes -- e2e_native_tests::` (`cargo nextest run -P e2e-native --features native-probes`) |
| **L4b `e2e_live`** | `e2e_live_tests` | `live-tests` | Deployed Cloud (`qubits`), dual-computer Server interop, installed external CLIs (Codex/Claude/Cursor/Pi/WorkBuddy), local Docker WebRTC/BYO | Bare `#[ignore]` | `cargo test --workspace --features live-tests -- e2e_live_tests::` |
| **L5 `architecture`** | `tools/check-*.py`, `tools/check-test-layout.py`, `tests/architecture/python/` | *(none)* | Read-only AST, crate/UI/editor/platform boundaries, vocabulary, asset sync, test layout, dependency tree, `fmt`, `clippy` | Mutating worktree or network access | `python3 tools/verify.py --layer architecture` |
| **L6 `performance`** | `perf_bench_tests` / `perf_fuzz_tests` | `perf-bench` (benchmarks) | Core Text frame-cost & scaling benchmarks (`tools/bench-editor.py`), Markdown randomized pipeline fuzzing | Mixing benchmarks into default `cargo test`; overwriting baselines automatically | `python3 tools/bench-editor.py --check` / `cargo test --release --workspace --features perf-bench -- perf_bench_tests::` |

## Canonical Domains

Every Rust workspace test file maps deterministically to one of 17 canonical domains declared in
[`tests/config/testing-contract.toml`](tests/config/testing-contract.toml):

`agent`, `chat`, `cloud`, `computer-mode`, `computers`, `editor`, `model-connections`,
`platform`, `release`, `screen`, `server`, `settings`, `source-control`, `terminal`, `ui`, `workbench`, `workspace`.

## Key Engineering Rules

1. **Test at the lowest layer that proves the behavior.** Do not spin up `TempDir` or `#[gpui::test]` when a pure `unit_tests` case proves the rule.
2. **Never widen visibility solely for tests.** Keep crate-private white-box tests inside their owning crate under the canonical layer module (`unit_tests`, `component_tests`, `integration_tests`) so `pub(crate)` encapsulation holds and Cargo links only one binary per crate.
3. **Zero bare `#[ignore]`.** Expensive, native-engine, or live-environment tests must use Cargo feature gates (`native-probes`, `live-tests`, `perf-bench`) rather than `#[ignore]`.
4. **Zero orphan test files.** Each Rust test file needs a module path from a crate root or an explicit Cargo test target. Unreachable files fail `tools/check-test-layout.py`.
5. **Coverage is opt-in.** Default verification and release checks run the workspace tests without instrumentation or percentage thresholds. To measure production coverage separately, install `llvm-tools-preview` and `cargo-llvm-cov` 0.9.1, then run `python3 -B tools/verify-coverage.py`. `tools/source-index` automatically strips `#[cfg(test)]`, `test-support`, `dev-capture`, `native-probes`, `live-tests`, `perf-bench`, and `perf-fuzz` spans before computing line/branch coverage against [`fixtures/coverage-baseline.json`](fixtures/coverage-baseline.json).

## Server profiles and the screen engine

`python3 tools/test-server.py --offline` checks the Server dependency graph, runs the
standalone media tests and exercises the supported combinations of modules. Fetch
both lockfiles with `cargo fetch --locked` and `cargo fetch --locked --manifest-path
server/modules/screen/stream/Cargo.toml` before offline verification. The standalone
engine is also pinned by Cloud. Run it directly with `cargo test --locked
--manifest-path server/modules/screen/stream/Cargo.toml`. Its tests live in
`tests/regression/screen/` alongside the Client and Server screen tests.

## Common Commands

```bash
# Architecture, source layout and tooling tests
python3 tools/verify.py --layer architecture

# Full layered verification suite with receipt
python3 tools/verify.py

# Run individual Rust test layers directly
cargo test --locked --workspace -- unit_tests::
cargo test --locked --workspace -- component_tests::
cargo test --locked --workspace -- integration_tests::
cargo test --locked --workspace --features native-probes -- e2e_native_tests:: --test-threads=1

# Independent suites
python3 -B tools/run_python_tests.py architecture
python3 -B tools/run_python_tests.py release
npm run test:release-infra
python3 -B tools/verify.py --layer performance

# Print live layer & domain breakdown
python3 tools/check-test-layout.py --stats
```
