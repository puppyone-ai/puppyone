# PuppyOne CLI Command Reference

| Field | Value |
| --- | --- |
| Package | `puppyone` |
| Version | Run `puppyone version --json` |
| Status | Implemented command surface |
| Node.js | 22.14 or newer |

This document indexes commands implemented by this checkout. Runtime
`--help` output is the final authority for command-specific options.

## Command grammar

```text
puppyone [--intro | --no-intro]
puppyone open [--background] [--json] [--] [path...]
puppyone check [--json]
puppyone skill [install [--dir <path>] [--force] [--json]]
puppyone cloud [cloud global options] <group> [subcommand options]
puppyone [cloud global options] <group> [subcommand options]
```

The final form preserves supported legacy Cloud groups.

## Root router

| Command | Result |
| --- | --- |
| `puppyone` | Open PuppyOne |
| `puppyone open <path...>` | Open files and folders in PuppyOne |
| `puppyone check` | Report whether `puppyone open` can work here |
| `puppyone skill` | Print the Agent usage guide for this CLI version |
| `puppyone skill install` | Install the `puppyone` Agent Skill |
| `puppyone cloud ...` | Run the preferred namespaced Cloud CLI |
| `puppyone <cloud-group> ...` | Run a legacy-compatible Cloud command |
| `puppyone --help` | Print root help with no other side effects |
| `puppyone version --json` | Report the CLI version, distribution, build, OS and architecture |
| `puppyone account login`, `account whoami [--json]`, `account logout` | Personal computer account |
| `puppyone ls --json` | List personal computers or the current managed selection |
| `puppyone -c NAME inspect --json` | Inspect one target |
| `puppyone -c NAME apps ls [--available] [--enabled] [--updates] [--type system\|app]` | List visible Apps |
| `puppyone -c NAME apps search QUERY` | Search the approved catalog |
| `puppyone -c NAME apps inspect ID` | Check version, health, enabled and callable |
| `puppyone -c NAME apps install\|update\|repair\|uninstall\|enable\|disable ID` | Request one authorized change |
| `puppyone -c NAME apps skill ID` or `apps describe ID [OPERATION]` | Read version-specific guidance or operations |
| `puppyone -c NAME run [-it] [-d] [-w DIR] [-e KEY=VALUE] ID [-- ARG...]` | Preserve native arguments, streams and exit status |
| `puppyone -c NAME apps status\|cancel RUN_ID` | Check or cancel a background job before its lease expires |
| `puppyone --version` | Print the CLI version with no other side effects |
| `puppyone help open`, `puppyone help check` | Print command help |
| `puppyone help cloud` | Print Cloud help |

Use `-i` to forward stdin and `-t` for an App-owned PTY. `-d` needs a separate
grant and returns a run ID. Chat cannot detach. Place `--json` or `--timeout 30s`
before the first `--`. Use `-c local` for the authenticated local Server.
The legacy project form `--folder` never grants the Execute App. Stop after
a lost or ambiguous outcome and check state before repeating any change.

Unknown root commands are handed to the Cloud parser. A failed local command
never falls through to Cloud.

The CLI never downloads, installs, or updates PuppyOne. Install it from
`https://www.puppyone.ai/download`; it updates itself.

## Output and exit codes

`puppyone`, `open`, and `check` print results on stdout and errors on stderr
as `Error:` and `Hint:` lines. With `--json`, they print exactly one JSON
document on stdout for success and failure alike:
`success`, `error.code`, `error.message`, `hint`.

| Exit code | Meaning | `error.code` |
| --- | --- | --- |
| `0` | Done | — |
| `1` | PuppyOne did not finish the request | `LAUNCH_FAILED`, `APP_TIMEOUT`, `APP_ERROR` |
| `2` | Wrong usage | `USAGE`, `COMMAND_REMOVED` |
| `3` | Install, update, or start something | `APP_NOT_INSTALLED`, `APP_UPDATE_REQUIRED`, `CLI_UPDATE_REQUIRED`, `PLATFORM_UNSUPPORTED` |
| `4` | A path cannot be opened | `PATH_NOT_FOUND`, `NOT_A_FILE_OR_FOLDER`, `UNSUPPORTED_TYPE`, `FILE_TOO_LARGE`, `OPEN_FAILED` |

## Opening PuppyOne

| Form | Result |
| --- | --- |
| `puppyone` | Open the installed PuppyOne the way the Dock does |
| `puppyone --intro` | Replay the full PuppyOne intro animation |
| `puppyone --no-intro` | Skip the intro animation for this launch |

When PuppyOne is not installed, `puppyone` prints the download page and exits
`3`. In an interactive terminal, the dog intro plays once per CLI version.

## Open files and folders

```text
Usage: puppyone open [options] [--] [path...]
```

| Option | Meaning |
| --- | --- |
| `-b, --background` | Show the window without bringing PuppyOne forward |
| `--json` | Print one JSON document |
| `--` | Treat every later argument as a path |

| Path | Window |
| --- | --- |
| Folder | Its project window |
| Markdown, CSV or HTML file | Its own file window |
| Anything already open | The existing window is brought forward; a file is read again |

The rule depends only on the path. Inside a PuppyOne terminal, the PuppyOne
hosting the terminal is used, whatever its channel.

Relative paths resolve against the current directory. Every path is checked
against the app's own declaration first: if one cannot be opened, nothing
opens and PuppyOne is not started. Without a path, `puppyone open` opens
PuppyOne like bare `puppyone`, without the intro.

```text
$ puppyone open notes.md
Opened notes.md in PuppyOne

$ puppyone open notes.md
notes.md is already open in PuppyOne

$ puppyone open main.py
Error: PuppyOne can't open main.py.
Hint: It opens Markdown, CSV and HTML files, and folders.
```

```json
{
  "success": true,
  "app": { "name": "PuppyOne", "version": "0.4.1", "channel": "stable" },
  "results": [
    { "path": "/Users/example/notes.md", "status": "opened", "kind": "file", "window": "file" }
  ]
}
```

`status` is `opened`, `focused`, or `rejected` with an `error`. When some paths
are rejected, `success` is `false`, `error` names the first, and the exit code
is `4`.

## Diagnostics

```text
Usage: puppyone check [--json]
```

`check` reports the CLI, the PuppyOne it found, whether it is running, and
what it opens. It never starts PuppyOne and never uses the network. It exits
`0` when ready and `3` when something must be installed or updated; with
`--json`, `ready` is the answer and `problems` lists what to do.

## Agent Skill

```text
Usage: puppyone skill [install [options]]
```

The `puppyone` Skill reads `puppyone skill`. The npm guide wraps file preview
and, when available, the matching native guide for computer commands.
The outer markers are `[puppyone:skill] puppyone usage guide v<version>` and
`[puppyone:skill] end of guide v<version>`. A separate label identifies the
native version. A missing or mismatched native end marker stops composition.

| Command | Result |
| --- | --- |
| `puppyone skill` | Print the guide; exit `0` |
| `puppyone skill install` | Install into `~/.agents/skills`, and `~/.claude/skills` when `~/.claude` exists |
| `puppyone skill install --dir <path>` | Install into that skills directory instead |
| `puppyone skill install --force` | Also replace a copy this CLI did not install |

Each target is reported as `installed`, `unchanged`, `updated`, `replaced`, or `skipped`. A
copy this CLI did not install is skipped unless `--force` is given; replacing a
link never touches what it pointed to.

## Removed commands

`desktop`, `access`, `import`, `synchronize`, `gateway`, and `chat` exit `2`
with `COMMAND_REMOVED` and say where the work went, at the root and under
`cloud`.

## Cloud global options

```text
Usage: puppyone cloud [options] [command]
```

| Option | Meaning |
| --- | --- |
| `-V, --version` | Print the Cloud CLI version |
| `-u, --api-url <url>` | Override the configured API URL |
| `-k, --api-key <key>` | Override the API key or token |
| `--json` | Emit structured JSON output |
| `-v, --verbose` | Emit verbose diagnostic output |
| `-p, --project <id>` | Override the active Project |
| `-o, --org <id>` | Override the active Organization |
| `-h, --help` | Print Cloud help |

Place these options before the command group:

```bash
puppyone cloud --json fs ls /
puppyone cloud --project <id> status
```

## Authentication

```text
puppyone cloud auth login [options]
puppyone cloud auth logout
puppyone cloud auth whoami
puppyone cloud auth targets
puppyone cloud auth targets switch <url>
puppyone cloud auth targets remove <url>
```

`login` supports `--email`, `--password`, `--api-url`, and `--api-key`.
Interactive login is preferred over placing a password or token in shell
history.

For npm scripts the old root aliases `login`, `logout` and `whoami` still
address Cloud. A deprecation notice goes to stderr. The native application
retains its original personal aliases. Use explicit `cloud auth` or `account`
commands to avoid ambiguity when PATH changes.

## Organizations

| Command | Purpose |
| --- | --- |
| `org ls` | List organizations |
| `org create <name>` | Create an organization |
| `org use <id-or-name>` | Select the active organization |
| `org current` | Show the active organization |
| `org info [id]` | Show organization details |
| `org members [id]` | List members |
| `org invite <email> [id]` | Invite a member |
| `org update [id]` | Update organization name |
| `org remove-member <user-id> [org-id]` | Remove a member |
| `org set-role <user-id> <role> [org-id]` | Change a member role |
| `org leave [org-id]` | Leave an organization |
| `org rm <id>` | Delete an organization as owner |

## Projects

`project` has the short alias `p`.

| Command | Purpose |
| --- | --- |
| `project ls` | List Projects in the active organization |
| `project create <name>` | Create a Project |
| `project use <id-or-name>` | Select the active Project |
| `project current` | Show the active Project |
| `project info [id]` | Show Project details |
| `project update [id]` | Update Project name or description |
| `project rm <id>` | Delete a Project |

## Templates

`template` has the short alias `tmpl`.

| Command | Purpose |
| --- | --- |
| `template ls` / `template list` | List Registry templates |
| `template show <id>` | Show a release and its file inventory |
| `template use <id>` | Create an independent Project from a template |

## Configuration

| Command | Purpose |
| --- | --- |
| `config show` | Show current CLI configuration |
| `config set <key> <value>` | Set a configuration value |
| `config path` | Show configuration file and directory paths |
| `config reset` | Reset defaults and clear all locally saved targets |

## Active Access Point profiles

```text
puppyone cloud ap login [options] <profile>
puppyone cloud ap use <profile>
puppyone cloud ap list
puppyone cloud ap current
puppyone cloud ap logout <profile>
puppyone cloud ap clear
```

Profile options:

| Option | Meaning |
| --- | --- |
| `-u, --api-url <url>` | API URL for the Access Point |
| `--access-key <key>` | Access key in an argument; discouraged |
| `--access-key-stdin` | Read the access key from standard input |
| `--name <name>` | Save a local display label |

`ap` also exposes the filesystem subcommands for compatibility. Prefer the
dedicated `fs` group for filesystem work.

## Filesystem

All remote paths are relative to the active Access Point Scope.

| Command | Purpose |
| --- | --- |
| `fs ls [paths...]` | List directory contents |
| `fs tree [path]` | Display a directory tree |
| `fs find [args...]` | Find paths |
| `fs grep [pattern] [paths...]` | Search text files |
| `fs cat <paths...>` | Read files |
| `fs head <paths...>` | Read the first part of files |
| `fs tail <paths...>` | Read the last part of files |
| `fs stat [path]` | Show path metadata |
| `fs write <path>` | Write stdin or supplied content to a file |
| `fs mkdir <paths...>` | Create directories |
| `fs touch <paths...>` | Create empty files |
| `fs upload <paths...>` | Upload local files |
| `fs download <paths...>` | Download remote files |
| `fs cp <paths...>` | Copy remote files or directories |
| `fs mv <paths...>` | Move or rename remote paths |
| `fs rmdir <paths...>` | Remove empty directories |
| `fs rm <paths...>` | Remove files or directories according to options |
| `fs semantics` | Show Unix-compatibility notes and resource limits |

Filesystem profile overrides:

| Option | Meaning |
| --- | --- |
| `--access-key <key>` | Override the active Access Point key |
| `-u, --api-url <url>` | Override the Access Point API URL |
| `--profile <name>` | Override the active profile |
| `--actor <user>` | Set acting identity for a user-bound access key |

Examples:

```bash
puppyone cloud fs semantics
puppyone cloud fs ls -la
puppyone cloud fs tree -L 2
puppyone cloud fs cat notes/readme.md
printf 'hello\n' | puppyone cloud fs write notes/hello.md --type markdown
puppyone cloud --json fs stat notes/hello.md
```

Default output is Unix-like. Mutations are silent on success unless structured
metadata is requested with the Cloud-global `--json` option.

## Your computers over SSH

Folders you share from your own computers (with the PuppyOne Desktop App),
reached with standard OpenSSH. The SSH session ends on the computer that
shares the folder: PuppyOne Cloud relays the bytes and issues a five-minute
certificate for your key, and that computer checks the certificate, its own
consent for the folder, and runs everything in the folder sandbox. Running
commands needs "Terminal" allowed for that folder on that computer.

| Command | Purpose |
| --- | --- |
| `hosts ls` | List your computers and the folders they share, with their ssh names |
| `hosts ssh-config` | Write `~/.puppyone/ssh/config`; add `Include ~/.puppyone/ssh/config` to `~/.ssh/config` |
| `hosts ssh <name> [command...]` | Open a shell in the folder, or run one command there (`puppyone hosts ssh po-mac-notes -- git status`) |
| `hosts certificate <name>` | Renew the certificate for that folder's computer; ssh runs this itself through the config |
| `hosts tunnel <folder-id>` | The `ProxyCommand` the config uses: connects stdin and stdout to the folder's tunnel |

The config pins each computer's registered key (no trust on first use) and
turns off agent, X11 and port forwarding.

## Project status

```bash
puppyone cloud status
```

This displays the active Project dashboard.

## Compatibility forms

Every explicit `0.2.x` Cloud group can omit `cloud`:

```bash
puppyone auth whoami
puppyone project ls
puppyone fs ls /
puppyone --json fs stat notes/readme.md
```

Prefer `puppyone cloud ...` in new documentation and automation. Bare
`puppyone` opens PuppyOne.

## Help discovery

```bash
puppyone --help
puppyone open --help
puppyone check --help
puppyone skill --help
puppyone cloud --help
puppyone cloud <group> --help
puppyone cloud <group> <subcommand> --help
```
