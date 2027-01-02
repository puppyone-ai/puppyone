# PuppyOne CLI

The public npm-distributed command-line entry point for PuppyOne and
PuppyOne Cloud.

The npm package, native terminal client and Agent Skill are maintained in
[`puppyone/cli`](https://github.com/puppyone-ai/puppyone/tree/main/cli).
This checkout describes a release candidate. Check `puppyone version --json`
for the installed distribution and version.

## Personal computers

Use explicit account commands so the same script works in both distributions.
The desktop application includes the native client and requires no Node.js.
The npm distribution bundles the same client for macOS and Linux on x64 and
arm64, and Windows on x64. The release tarball carries all five builds.
It does not fetch executables at install time. Managed sessions keep using
the host's client. Local private Chat discovers the signed-in directory
without an @mention. Pins restrict the list to selected aliases. Discovery
does not authorize an App. The target owner reviews `approval_required` in
Settings → Computers. No denied or uncertain operation is retried.

Run `type -a puppyone` or `where.exe puppyone` to check
which distribution your shell resolves first.

```sh
puppyone account login
puppyone account whoami --json
puppyone ls --json
puppyone -c CNM inspect --json
puppyone -c CNM apps ls --available --json
puppyone -c Mac apps skill files
puppyone -c Mac run files -- ls /Shared
puppyone account logout
```

Use `puppyone cloud auth login`, `puppyone cloud auth whoami` and
`puppyone cloud auth logout` for Cloud. The npm router preserves the legacy
Cloud aliases `login`, `logout` and `whoami` with a warning on stderr.
The native application retains the personal meaning of those old aliases.
Use the explicit forms above in new scripts. Cloud commands and file preview
are provided by the npm distribution.

## First-time installation

### 1. Check the prerequisite

Install Node.js 22.14 or newer. Node includes npm.

```bash
node --version
npm --version
```

Opening PuppyOne from the CLI requires PuppyOne itself, installed from
`https://www.puppyone.ai/download`, and macOS (inside a PuppyOne terminal any
platform works). PuppyOne Cloud commands remain cross-platform.

### 2. Install the CLI

```bash
npm install --global puppyone
```

Do not use `sudo`. Installing the npm package only installs the `puppyone`
command; it does not download, install, or open PuppyOne and it has no
`postinstall` script.

### 3. Verify the installation

```bash
puppyone --version
puppyone --help
```

The npm command prints its installed package version.

### 4. Open PuppyOne

```bash
puppyone check
puppyone
```

`puppyone check` reports whether the CLI can reach PuppyOne and what to do if
not. Bare `puppyone` opens PuppyOne the way the Dock does. The CLI never
downloads or installs PuppyOne: install it from the website, and it keeps
itself up to date.

Cloud login is not required to open PuppyOne.

### Open files and folders

```bash
puppyone open report.md
puppyone open ~/project/notes
puppyone open --background data.csv
```

A folder opens its project window, a Markdown, CSV or HTML file its own
window, and anything already open is brought forward. `puppyone open` never
downloads, installs, or plays the intro, so it is safe for agents and scripts:
`--json` prints one JSON document, and the exit code is `0` done, `1` PuppyOne
did not finish, `2` wrong usage, `3` install or update needed, `4` that path
cannot be opened.

### Use PuppyOne from an Agent

The `puppyone` Skill lets Claude Code and Codex discover the current CLI
guide. To install it for this user, run `puppyone skill install`. Restart the
Agent session so that it can discover the new entry.

The entry lives in [skills/puppyone](skills/puppyone/SKILL.md). The guide
includes native computer commands when a compatible bundled CLI is available.
The npm CLI also describes local file preview. Reading the guide requires no
sign-in and does not grant device access. Installations preserve customized
entries by default.

### Run once without a global installation

Use `npx` when you do not want a persistent global command:

```bash
npx --yes puppyone@latest
```

Arguments follow the package name:

```bash
npx --yes puppyone@latest --help
npx --yes puppyone@latest cloud auth login
```

### First Cloud session

The preferred Cloud namespace is explicit:

```bash
puppyone cloud auth login
puppyone cloud auth whoami
puppyone cloud org ls
puppyone cloud project ls
```

Then select the organization and project, and save an Access Point profile
using an access key created in PuppyOne Cloud:

```bash
puppyone cloud ap login root --api-url https://api.puppyone.com
puppyone cloud fs ls /
```

### Upgrade or remove the CLI

```bash
npm install --global puppyone@latest
npm uninstall --global puppyone
```

Removing the npm package removes its copy of the command. It does not remove the
PuppyOne application, your projects, credentials, or application settings.

See [Getting Started](docs/getting-started.md) for the complete first-run and
troubleshooting guide.

## Command index

### Root routing

| Command | Behavior |
| --- | --- |
| `puppyone` | Open PuppyOne |
| `puppyone open [path...]` | Open files and folders in PuppyOne |
| `puppyone check` | Report whether `puppyone open` can work here |
| `puppyone skill` | Print the usage guide the Agent Skill follows |
| `puppyone skill install` | Install the `puppyone` Agent Skill |
| `puppyone cloud ...` | Preferred namespace for PuppyOne Cloud |
| `puppyone <cloud-group> ...` | Compatible `0.2.x` Cloud form |
| `puppyone --help` | Show root help with no other side effects |
| `puppyone --version` | Show the CLI version with no other side effects |

### Opening options

| Command | Behavior |
| --- | --- |
| `puppyone --intro` | Replay the full PuppyOne intro animation |
| `puppyone --no-intro` | Skip the intro animation for this launch |

The full PuppyOne dog animation plays once per CLI version in an interactive
terminal. Later launches stay fast; use `--intro` whenever you want to replay
it.

### Cloud global options

Place Cloud global options before the Cloud command:

```bash
puppyone cloud --json fs ls /
puppyone cloud --api-url http://localhost:9090 auth login
```

| Option | Purpose |
| --- | --- |
| `-u, --api-url <url>` | Override the PuppyOne API URL |
| `-k, --api-key <key>` | Override the API key or token |
| `--json` | Return structured output for agents and scripts |
| `-v, --verbose` | Enable verbose output |
| `-p, --project <id>` | Override the active Project |
| `-o, --org <id>` | Override the active Organization |

### Cloud command groups

| Group | Subcommands |
| --- | --- |
| `auth` | `login`, `logout`, `whoami`, `targets`, `targets switch`, `targets remove` |
| `org` | `ls`, `create`, `use`, `current`, `info`, `members`, `invite`, `rm`, `update`, `remove-member`, `set-role`, `leave` |
| `project` / `p` | `ls`, `create`, `use`, `current`, `info`, `update`, `rm` |
| `template` / `tmpl` | `ls` / `list`, `show`, `use` |
| `config` | `show`, `set`, `path`, `reset` |
| `ap` | `login`, `use`, `list`, `current`, `logout`, `clear`, plus filesystem compatibility commands |
| `fs` | `ls`, `tree`, `find`, `grep`, `cat`, `head`, `tail`, `stat`, `write`, `mkdir`, `touch`, `upload`, `download`, `cp`, `mv`, `rmdir`, `rm`, `semantics` |
| `hosts` | `ls`, `ssh-config`, `ssh`, `certificate`, `tunnel`: folders on your own computers over SSH |
| `status` | Show the active Project dashboard |

Use nested help for options and arguments:

```bash
puppyone cloud --help
puppyone cloud auth --help
puppyone cloud template use --help
puppyone cloud fs grep --help
```

The complete current command tree, compatibility rules, examples, and
side-effect boundaries are in
[Command Reference](docs/command-reference.md).

### `0.2.x` compatibility

Existing explicit Cloud groups remain valid:

```bash
puppyone auth login
puppyone fs ls /
puppyone project ls
```

When upgrading from `0.2.x`, the important routing change is that bare
`puppyone` now opens PuppyOne. New documentation and automation should prefer
the explicit `puppyone cloud ...` namespace.

## How the CLI reaches PuppyOne

The CLI never downloads or installs PuppyOne. It uses the PuppyOne hosting the
current terminal when there is one, and otherwise `PuppyOne.app` with the
bundle identifier `ai.puppyone.desktop` in `/Applications` or
`~/Applications`.

The app's `Info.plist` declares what it opens. The CLI checks each path against
that declaration, then sends the request over a socket that only the current
user can reach, starting PuppyOne first when it is not running. PuppyOne
answers with what it actually opened. The CLI does not remove quarantine
attributes or disable Gatekeeper.

## Development

Run the following commands in the repository’s `cli/` directory.

```bash
npm ci
npm test
node bin/puppyone.js --help
```

Run the native client checks from the repository root. The test build uses
`test-support` for the isolated computer directory and in-process SSH fixtures.
The shipping binary needs only `headless-cli`.

```bash
cargo test --locked -p po-client --features headless-cli,test-support --bin puppyone-headless-cli
cargo test --locked -p po-client --lib server_access::execute::cli::
cargo test --locked -p puppyone-server --test integration_apps --test integration_modules
cargo build --locked -p po-client --features headless-cli --bin puppyone-headless-cli
```

Run the live Cloud integration suite in `cli/` with a running PuppyOne backend.

```bash
npm run test:integration
```

## Source layout

- `native/` contains the Rust terminal client built for Desktop, npm and cloud computers.
- `src/app/` handles file preview, native command routing and guide composition.
- `skills/puppyone/` supplies the same entry to the Rust client and npm.
- `src/cloud/` and `src/commands/` implement the Cloud API client.

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

## Security

Please use GitHub's private vulnerability reporting flow described in
[SECURITY.md](SECURITY.md). Do not publish unpatched vulnerability details in
a public issue.

## Releases

The npm package is published manually by a maintainer with npm two-factor
authentication. GitHub Actions runs checks but never publishes the package.
The release procedure is maintained in [PuppyOne CLI documentation](https://github.com/puppyone-ai/puppy-docs/tree/main/puppyone/puppyone-cli).
