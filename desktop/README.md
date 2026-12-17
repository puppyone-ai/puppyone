# PuppyOne Desktop

The shipping desktop app is Rust and GPUI. Run these commands from the repository root:

```sh
cargo run --locked
cargo run --locked -- --workspace /path/to/project --file README.md
python3 -B tools/verify.py --layer architecture
```

`--file` is relative to `--workspace`. Use a disposable project for manual editing tests.

| Directory | Responsibility |
| --- | --- |
| `app/` | Desktop entry point, windows, feature UI and platform integration |
| `file-bench/` | Documents, editing engines, format routing, viewers and WebView hosts |
| `ui/` | Shared GPUI components and presentation primitives |
| `ui-templates/`, `puppyone-ui/` | Style templates and authoring interfaces |
| `../core/` | Shared non-UI contracts, services and application state |

HTML, Office, whiteboard, app previews and rendering services still ship web content.
Edit `web-ui/` and the bundle entries in `tools/`, not the outputs in `assets/web/`.
Run `npm ci`, `npm run build:web-bundles` and `npm run check:web-bundles` when changing them.

- [Desktop architecture](https://github.com/puppyone-ai/puppy-docs/tree/main/puppyone/architecture-new/desktop): windows, machine connections, sessions and editing.
- [Rust contracts and records](https://github.com/puppyone-ai/puppy-docs/tree/main/puppyone/puppy-one-rust): design decisions and historical evidence.
- [Tests](../TESTING.md) · [Development and releases](../DEVELOPMENT.md) · [Third-party material](../THIRD_PARTY.md)
