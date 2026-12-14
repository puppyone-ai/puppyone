# Contributing

Thanks for considering contributing to puppyone desktop.

The branch model, merge rules, CI/CD and the full contributor flow are in
[`DEVELOPMENT.md`](../DEVELOPMENT.md). It overrides this
file where they conflict. In short: branch from `qubits`, open your pull
request into `qubits`, never into `main`.

## Setup

```bash
git clone https://github.com/puppyone-ai/puppyone.git
cd puppyone
git checkout qubits
cargo run            # builds and opens the desktop app (desktop/app)
```

## Checks

Run these before opening a pull request:

```bash
python3 tools/verify.py --layer architecture     # architecture, test layout and tooling tests
cargo test --locked --workspace -- unit_tests::  # also component_tests:: and integration_tests::
python3 tools/verify.py                          # full local suite; CI splits acceptance into sections
```

See [`TESTING.md`](../TESTING.md) for the test layers and what each may use.

## Pull Requests

- Fork the repo and branch from `qubits`. Name the branch as listed in
  `DEVELOPMENT.md`, for example `fix/482-save-drops-text` or `feat/csv-sort`.
- Open the pull request into `qubits`.
- Open an issue first for large changes.
- Keep changes focused: one pull request, one purpose.
- Use conventional commit subjects such as `fix(editor): ...`.
- Include a concise description and test plan.
- CI does not run automatically on a first-time contributor's pull request. A
  maintainer approves the run after a quick review.
- Do not commit generated release artifacts, real secrets, certificates,
  provisioning profiles, or `.env` files.

## Code Style

- Follow the existing Rust and GPUI patterns. `tools/verify.py` enforces the
  crate, UI and editor boundaries.
- Prefer small, reviewable changes.

## License

By submitting a contribution, you agree that your contribution is licensed to
the project and its users under the Apache License 2.0, including the patent
grant described in Section 3 of the license.

No separate Contributor License Agreement is required at this time. Section 5
of the Apache 2.0 license governs inbound contributions.
