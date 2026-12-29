# Set up npm file preview

Read this file only when `puppyone` is not found, when `puppyone skill` reports
an unknown command, or when `puppyone check` or `puppyone open` exits with
code 3. For day-to-day use, run `puppyone skill` and follow its output.

The npm file preview route needs the npm command and the PuppyOne app.
For the bundled computer commands, use [CLI discovery](setup.md).

## The CLI

Check what is installed:

```bash
command -v puppyone && puppyone --version
```

If `puppyone skill` reports an unknown
command, the CLI is older than this Skill.

Installing or updating changes the user's global npm packages, so ask the user
first. Then run:

```bash
npm install --global puppyone@latest
```

- It needs Node.js 22.14 or newer. Check with `node --version`.
- Never use `sudo`.
- If `puppyone` is still not found, npm's global `bin` directory is not on
  `PATH`. `npm prefix --global` shows where it is.

Without a global install, every command also works through `npx`, more slowly:

```bash
npx --yes puppyone@latest skill
```

## The app

Never download, install, or update PuppyOne yourself, and never remove
quarantine attributes or weaken Gatekeeper. The CLI never installs it either:
PuppyOne comes from the website's notarized installer and updates itself.

When a command exits with code 3, its `error.code` says what the user has to
do. Tell them once:

| `error.code` | Tell the user |
| --- | --- |
| `APP_NOT_INSTALLED` | Install PuppyOne from https://www.puppyone.ai/download |
| `APP_UPDATE_REQUIRED` | Update PuppyOne with PuppyOne > Check for Updates…, or download the latest version from https://www.puppyone.ai/download |
| `CLI_UPDATE_REQUIRED` | Update the CLI, as above |
| `PLATFORM_UNSUPPORTED` | Opening PuppyOne from this terminal is not available on this platform; inside a PuppyOne terminal it works |

When the user says they are done, run `puppyone check` again and continue only
when it ends with `Ready`.
