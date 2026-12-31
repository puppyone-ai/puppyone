# Changelog

## 0.8.0-rc.2 (unreleased)

- Select a computer with `-c`. Use `apps` for management and `run ID -- ARGS` for native commands.
- Chat selections can only open Headless Apps. Project shell grants cannot authorize the Execute App.
- Preserve the first argument separator, binary input/output and child status. Use `--json` before the separator for machine output.
- Require an Apps v2 target for calls. The host still supports management from older v1 clients.

- Maintain the npm package, Rust client and Agent Skill in the PuppyOne repository.
- Use `puppyone account` for personal computers and `puppyone cloud auth` for Cloud.
  Legacy npm account aliases retain Cloud behavior and warn on stderr.
- Use `puppyone version --json` to distinguish npm from the native installation.
- Run `puppyone skill` for the current guide. Entry files remain stable across upgrades.

## 0.5.0 (source baseline)

PuppyOne is one product: bare `puppyone` opens it, and there is no separate
Desktop concept. The CLI no longer downloads or installs it; PuppyOne comes
from the website's notarized installer and updates itself.

- **Breaking:** bare `puppyone` opens the installed PuppyOne the way the Dock
  does. When it is missing, the CLI prints the download page and exits `3`
  instead of installing a release.
- **New `puppyone open <path...>`** opens files and folders and reports what
  PuppyOne actually opened. A folder opens its project window and a Markdown,
  CSV or HTML file its own window; anything already open is brought forward.
  `--background` leaves focus in the terminal. Inside a PuppyOne terminal the
  hosting PuppyOne is used, whatever its channel.
- Every path is checked against the app's `Info.plist` declaration before
  anything starts, so an unsupported or oversized file opens nothing. The CLI
  starts PuppyOne only when it is not running, and that launch does not restore
  the last project.
- `open` and `check` print one JSON document with `--json` and exit `0` done,
  `1` PuppyOne did not finish, `2` wrong usage, `3` install or update needed,
  `4` the path cannot be opened. Opening requires a PuppyOne that declares the
  command-line protocol.
- **New `puppyone-open` Agent Skill** in `skills/puppyone-open/`, shipped in
  the npm package. `puppyone skill` prints the usage guide matching this CLI,
  and `puppyone skill install` installs the Skill for Agents without
  replacing a copy it did not install.
- **New `puppyone check`** reports whether `open` can work here and what to do
  if not, without starting PuppyOne or using the network.
- **Removed** `puppyone desktop` and its `--foreground`, `--prepare-only`, and
  `--clean` options along with the temporary terminal preview. `--intro` and
  `--no-intro` now apply to bare `puppyone`.
- **Removed** the `access`, `import`, `synchronize`, `gateway`, and `chat`
  commands; they now say where the work went and exit `2`. `template`, `fs`,
  and `ap` remain; Access Point keys are created in PuppyOne Cloud.

## 0.4.0

This release makes this repository the single upstream for the CLI. The
`puppyone-cloud` repository had kept a second copy under `cli/` since the
2026-07-25 open-source export, and the two drifted for roughly three months.
Everything below is recovered from that copy; `puppyone-cloud` now consumes the
published package instead of vendoring sources.

- **`access` is now only Agent, MCP, and Sandbox surfaces.** One-time snapshots
  and durable external bindings moved out of the overloaded `access` command
  into `import` and `synchronize`. `access` targets the canonical
  `/access/surfaces` API and reports `SERVER_UPGRADE_REQUIRED` against an older
  server rather than silently falling back to the legacy endpoint.
- **New `import` command** for one-time snapshots: `providers`, `create`, `ls`,
  `info`, `cancel`. `create` accepts `--idempotency-key` so a retried request
  joins the original job instead of starting a second snapshot.
- **New `synchronize` command** for durable bindings and their runs: `providers`,
  `add`, `ls`, `refresh`, `pause`, `resume`, `trigger`, `runs`, `run`, `rm`.
- `access refresh`, `run`, `logs`, and `trigger` are retired but still present.
  An Access surface ID is not a Synchronize binding ID, so instead of guessing
  that the two match they report `RESOURCE_KIND_REQUIRED` and point at
  `synchronize ls`.
- `access auth` and `access auth-status` remain as aliases for the shared
  Provider OAuth flow, which is source infrastructure rather than Access
  creation.
- `status` consumes the typed project Dashboard contract through the new
  `src/resource-dashboard.js`, which validates the payload and keeps equal
  IDs, names, and paths distinct across resource kinds.

## 0.3.2

- **Security:** stop printing MCP credentials inside connection URLs. Agent and
  MCP Access Point guidance now emits an HTTP MCP client configuration that
  carries the key in an `Authorization: Bearer` header, matching the
  non-recoverable-secret discipline required for CLI access keys.
- Replace the `npx -y mcp-remote <url>?api_key=<key>` instructions with a
  ready-to-paste `mcpServers` configuration block for Claude Desktop and
  Cursor.
- Send the `X-PuppyOne-Repository-Contract` header on every Cloud request so
  the backend can resolve repository-contract version 2.
- Read the upload policy from the server. `puppyone fs upload` now takes its
  per-file, per-batch, and preflight limits plus the folder blocklist from
  `GET /ap-fs/semantics`, so a Cloud-side limit change applies without a CLI
  release. The bundled constants remain an offline fallback and the CLI warns
  when it uses them.
- Port `src/mcp-config.js` and `src/repository-contract.js` from the Cloud
  repository working copy, which had diverged from the published package.

## 0.3.1

- Show live percentage and byte counts while the CLI downloads the verified
  PuppyOne Desktop launcher package.
- Restore the full PuppyOne dog intro on the first interactive Desktop launch
  for each CLI version, with `--intro` and `--no-intro` controls.
- Add comprehensive installation, command reference, and troubleshooting
  documentation to the published npm package.

## 0.3.0

- Move the `puppyone` npm package into its standalone open-source CLI
  repository.
- Make PuppyOne Desktop the default bare `puppyone` entry point.
- Add the explicit `puppyone desktop` and `puppyone cloud` namespaces.
- Preserve the `0.2.x` Cloud command forms such as `puppyone fs` and
  `puppyone auth`.
- Resolve architecture-specific Desktop preview releases from the official
  PuppyOne CDN.
- Download preview launcher packages to a private temporary directory and
  verify exact size and SHA-256 before npm execution.
- Require Node.js 22.14 or newer.
