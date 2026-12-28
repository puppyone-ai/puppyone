# CLI discovery and compatibility

Check which executable the Agent can actually run. In Bash or zsh, use
`type -a puppyone`. In PowerShell, use `Get-Command puppyone -All`.
Use the trusted bundled path supplied by the host when available.
For a standard installation, look under `/Applications/PuppyOne.app/Contents/MacOS/`
or `~/Applications/PuppyOne.app/Contents/MacOS/` on macOS, and
`%LOCALAPPDATA%\Programs\PuppyOne\` on Windows. Use the full path to
`puppyone` or `puppyone.exe` if the GUI Agent has a different PATH.
In a provisioned Linux guest, check `/usr/local/bin/puppyone`. On a Windows
cloud computer, check `%ProgramData%\PuppyOne\bin\puppyone.exe`.
Do not run a project-local executable just because it has the same name.

- **Missing command.** In a personal terminal, ask the user to finish installing
  PuppyOne and open a new terminal. On macOS, launch the installed app once.
  In a managed session, report that the host has not provided the CLI.
- **Older native CLI.** If `puppyone --help` confirms that `skill` is absent,
  use only operations explicitly listed in that help and permitted by the
  session. Do not fall back to a personal account in a managed session.
- **File preview guide.** A guide headed `puppyone-open` describes the npm
  file preview workflow. It cannot establish remote execution support.
  If a trusted bundled CLI is available, check its own guide or help and
  keep using that executable for the remote task.
- **Missing end marker.** Read the complete saved output. If the markers
  still disagree or the guide is incomplete, stop and report the issue.

Do not change PATH, install an update, or sign in on the user's behalf
to resolve a missing capability. Report which capability is unavailable.
