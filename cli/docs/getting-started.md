# Getting Started with PuppyOne CLI

This guide starts with a machine that does not yet have PuppyOne CLI installed.

## Requirements

- Node.js 22.14 or newer;
- npm, included with Node.js;
- PuppyOne, installed from `https://www.puppyone.ai/download`, to open it and
  its files from the CLI;
- macOS to open PuppyOne from an ordinary terminal; inside a PuppyOne terminal
  any platform works;
- macOS, Linux, or Windows for PuppyOne Cloud commands.

Check the local runtime:

```bash
node --version
npm --version
```

If `node --version` is lower than `v22.14.0`, update Node before installing the
CLI.

## Install globally

```bash
npm install --global puppyone
```

Do not use `sudo`. The installation adds one executable named `puppyone`. It
does not download, install, or launch PuppyOne and does not run a package
`postinstall` script.

Verify the command:

```bash
puppyone --version
puppyone --help
```

For a new build, `puppyone version --json` also reports which distribution
answered. If both are installed, check `type -a puppyone` on macOS or Linux
and `Get-Command puppyone -All` in PowerShell.

## Open PuppyOne

Install PuppyOne from `https://www.puppyone.ai/download`. The installer is
signed and notarized, and PuppyOne keeps itself up to date with its own
updater. The CLI never downloads or installs it.

Check that the CLI can reach it:

```bash
puppyone check
```

`Ready` means `puppyone open` will work. Otherwise `check` says what to do. It
never starts PuppyOne and never uses the network.

Open PuppyOne:

```bash
puppyone
```

The intro plays once per CLI version in an interactive terminal. Replay or skip
it explicitly with:

```bash
puppyone --intro
puppyone --no-intro
```

## Open files and folders

```bash
puppyone open report.md
puppyone open ~/project/notes
puppyone open --background data.csv
```

A folder opens its project window, and a Markdown, CSV or HTML file its own
window. Something already open is brought forward instead of opened twice.
`--background` shows the window without taking focus from the terminal.

Agents and scripts can rely on this command: it never downloads, installs, or
plays the intro; `--json` prints one JSON document; and the exit code says what
to do next, as listed in the [Command Reference](command-reference.md#output-and-exit-codes).

## Let Agents use PuppyOne

Run `puppyone skill install` to install the `puppyone` entry. Start a new Agent
session so it picks up the Skill. Run `puppyone skill` to see the instructions
for this CLI and the available native computer operations.

## Run without global installation

`npx` downloads and invokes the current package without keeping a global
`puppyone` command:

```bash
npx --yes puppyone@latest
```

Examples:

```bash
npx --yes puppyone@latest --version
npx --yes puppyone@latest cloud auth login
```

Check the current public npm version without changing your global installation.

```bash
npx --yes puppyone@latest --version
```

## Start a Cloud session

Log in using the interactive target flow:

```bash
puppyone cloud auth login
puppyone cloud auth whoami
```

List and select Cloud resources:

```bash
puppyone cloud org ls
puppyone cloud org use <id-or-name>
puppyone cloud project ls
puppyone cloud project use <id-or-name>
puppyone cloud status
```

To use scoped filesystem commands, save an Access Point profile. The command
prompts for the access key by default:

```bash
puppyone cloud ap login root --api-url https://api.puppyone.com
puppyone cloud ap current
puppyone cloud fs ls /
```

For scripts, pass the access key over standard input instead of placing it in
shell history:

```bash
printf '%s' "$PUPPYONE_ACCESS_KEY" |
  puppyone cloud ap login root \
    --api-url https://api.puppyone.com \
    --access-key-stdin
```

Cloud global options go before the command group:

```bash
puppyone cloud --json fs stat notes/readme.md
puppyone cloud --project <id> status
```

## Manage Cloud targets

```bash
puppyone cloud auth targets
puppyone cloud auth targets switch <url>
puppyone cloud auth targets remove <url>
```

Removing a saved target also removes its locally saved credentials. It does
not delete the remote PuppyOne deployment.

## Upgrade from `0.2.x`

```bash
npm install --global puppyone@latest
```

The routing change in `0.3.0` is:

- bare `puppyone` opens PuppyOne;
- `puppyone cloud ...` is the preferred Cloud namespace;
- existing explicit Cloud groups such as `puppyone auth ...` and
  `puppyone fs ...` remain compatible.

Update scripts to use `puppyone cloud ...` when an explicit product boundary is
more important than legacy compatibility.

## Remove or reinstall the CLI

Remove the global command:

```bash
npm uninstall --global puppyone
```

Reinstall the current release:

```bash
npm install --global puppyone@latest
```

Removing the npm package does not delete the PuppyOne application, your
projects, Cloud credentials, or application settings.

## Troubleshooting

### `puppyone: command not found`

Confirm the package is globally installed:

```bash
npm list --global --depth=0 puppyone
npm prefix --global
```

The global prefix's `bin` directory must be on `PATH`. As an immediate
alternative, use:

```bash
npx --yes puppyone@latest --help
```

### Unsupported Node version

Run `node --version` and update to 22.14 or newer. npm enforces the package's
Node engine requirement.

### Opening PuppyOne is unsupported on this platform

Opening PuppyOne from an ordinary terminal is macOS-only; inside a PuppyOne
terminal it works everywhere. Cloud commands still work:

```bash
puppyone cloud --help
```

### npm installation did not open PuppyOne

That is expected. Installation has no launch side effect, and PuppyOne itself
comes from the website. Run:

```bash
puppyone check
```

### `puppyone open` exits with code 3

PuppyOne must be installed or updated, or the CLI updated. The `Hint:` line
names the step; `puppyone check` shows the whole picture. Update PuppyOne
with PuppyOne > Check for Updates…, or download it again from the website.

### `puppyone open` exits with code 4

That path cannot be opened, for example a file type PuppyOne does not open.
Nothing was opened.

### Find command-specific help

```bash
puppyone --help
puppyone open --help
puppyone check --help
puppyone cloud --help
puppyone cloud fs --help
puppyone cloud fs grep --help
```

See [Command Reference](command-reference.md) for the full command index.
