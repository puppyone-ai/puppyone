# Archived Electron Desktop Tests

The Electron desktop application is no longer maintained. Its test suite (`tests/` and
`vitest.config.ts`) has been archived here for historical reference and removed from CI/CD.

- **Active Desktop test suite (Rust / GPUI):** see [`puppy-one-rust/TESTING.md`](../../puppy-one-rust/TESTING.md)
  and [`puppy-one-rust/tests/config/testing-contract.toml`](../../puppy-one-rust/tests/config/testing-contract.toml).
- **Shared release-infrastructure tests (Node `node:test`, zero Electron/Vitest dependency):**
  moved to [`scripts/release-support/tests/`](../../scripts/release-support/tests/) and run via
  `npm run test:release-infra`.
