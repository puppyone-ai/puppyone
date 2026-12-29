# Showing files in PuppyOne

PuppyOne is the editor the user works in. `puppyone open` shows a file or
folder in it without leaving the terminal: Markdown rendered, CSV as a table,
HTML as a live page, each in a small window of its own, and a folder as a
project. The window follows the file, so after you edit it again the user sees
the new version without another command.

There is no setup step: run `puppyone open` directly. It checks everything
before it starts anything, and when PuppyOne cannot be used it exits `3` with a
`hint`, opening nothing. Then tell the user that hint once, in your own words,
stop using the preview command for the rest of the conversation, and show the content
another way. Do not download, install, or update PuppyOne yourself; see
the installation help in this guide.

If the user asks why PuppyOne does not open, run `puppyone check`. It reports
what is installed and what to fix, and never opens or starts anything.

## When to open

Open when the user asks to see, open, preview, or review something, and when a
document you produced for them to read is ready: a report, a rewritten README,
a generated table, a page you built.

- Open once. The window updates itself when the file changes; do not open the
  same file again after each edit.
- Open what the user will read, not every file you touch. Source code, logs,
  and configuration stay in the conversation: quote the lines that matter.
- Open related files in one command rather than one after another.

## Foreground or background

- The user asked to see it: `puppyone open <path>` brings PuppyOne forward.
- You show it on your own initiative, or the user is still working in the
  terminal: `puppyone open --background <path>` shows the window without
  taking focus.

When unsure, use `--background`.

## Commands

```bash
puppyone open report.html
puppyone open --background docs/plan.md data/results.csv
puppyone open .
puppyone open --json notes.md
puppyone open -- -draft.md
```

- Paths are relative to the current directory. Quote paths that contain
  spaces, and put `--` before a path that starts with `-`.
- Up to 32 paths per command. Every path is checked first: if one cannot be
  opened, nothing opens.
- A folder opens as a project. Markdown (`.md`, `.markdown`, `.mdx` and
  similar), CSV, and HTML (`.html`, `.htm`) files open in their own window, up
  to 1 MB. Anything already open is brought forward instead of opened twice.
- `--json` prints exactly one JSON document on stdout. Use it when you act on
  the result.

## Results

The exit code says who has to act:

| Exit | Meaning | What to do |
| --- | --- | --- |
| `0` | Done | If the user did not ask for it, say in one line what is now open |
| `1` | PuppyOne did not finish | Try once more; if it fails again, tell the user and show the content another way |
| `2` | The command line is wrong | Fix the command |
| `3` | PuppyOne or the CLI must be installed or updated | Tell the user the `hint` once and stop using file preview in this conversation |
| `4` | That path cannot be opened | Do not retry; show the content another way |

With `--json`:

```json
{
  "success": true,
  "app": { "name": "PuppyOne", "version": "0.4.1", "channel": "stable" },
  "results": [
    { "path": "/Users/example/report.html", "status": "opened", "kind": "file", "window": "file" }
  ]
}
```

`status` is `opened`, `focused` when it was already open, or `rejected` with an
`error`. On failure `success` is `false` and `error.code` names the reason, for
example `UNSUPPORTED_TYPE`, `FILE_TOO_LARGE`, `PATH_NOT_FOUND`,
`APP_NOT_INSTALLED`, `APP_UPDATE_REQUIRED`, `CLI_UPDATE_REQUIRED`,
`PLATFORM_UNSUPPORTED`, or `APP_TIMEOUT`.

## Where it works

- In a macOS terminal it reaches the installed PuppyOne.
- In a PuppyOne terminal it reaches the PuppyOne hosting that terminal, on any
  platform.
- Elsewhere it exits `3` with `PLATFORM_UNSUPPORTED`.
- The command talks to a local app. If your sandbox blocks it, ask to run it
  with that permission instead of working around it.

## Do not

- Do not show Markdown, CSV, HTML, or a folder with `open`, `xdg-open`,
  `start`, an editor command, or a web browser, unless `puppyone open` has
  exited `3` in this conversation or `4` for that path.
- Do not download, install, or update PuppyOne, and never remove quarantine
  attributes or change Gatekeeper settings.
- Do not keep opening files the user did not ask about. One open per
  deliverable is enough.

## Preview setup

For preview failures, run `puppyone check`. Show the relevant installation hint from its output. Other computer commands have separate requirements.
