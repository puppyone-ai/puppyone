<div align="center">
  <img src="assets/brand/puppy-lite.svg" alt="puppyone" width="88" height="88" />

  <h1>puppyone</h1>

  <p>One control panel for all your agents and devices.</p>

  <p>
    <a href="https://www.puppyone.ai/api/downloads/desktop/latest/mac-arm64"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/download-macos-dark.svg"><img src="assets/readme/download-macos-light.svg" alt="Download for macOS (Apple silicon)" width="196" height="44"></picture></a>
    <a href="https://www.puppyone.ai/api/downloads/desktop/latest/windows-x64"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/download-windows-dark.svg"><img src="assets/readme/download-windows-light.svg" alt="Download for Windows (x64)" width="196" height="44"></picture></a>
    <a href="https://www.puppyone.ai/download"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/download-linux-dark.svg"><img src="assets/readme/download-linux-light.svg" alt="Download for Linux (x64 · AppImage / .deb)" width="196" height="44"></picture></a>
  </p>

  <p>
    <a href="https://www.puppyone.ai"><img src="https://img.shields.io/badge/Website-puppyone.ai-39BC66?style=flat-square" alt="Website" /></a>
    <a href="https://www.puppyone.ai/doc"><img src="https://img.shields.io/badge/Docs-Read-D7F3FF?style=flat-square&logo=readthedocs&logoColor=black" alt="Documentation" /></a>
    <a href="https://discord.gg/zwJ9Y3Uvpd"><img src="https://img.shields.io/badge/Discord-Join-5865F2?style=flat-square&logo=discord&logoColor=white" alt="Discord" /></a>
    <a href="https://x.com/puppyone_ai"><img src="https://img.shields.io/badge/X-(Twitter)-000000?style=flat-square&logo=x&logoColor=white" alt="X" /></a>
  </p>
</div>

puppyone started with a very simple question:

You use Codex on your Mac and Claude Code on your Windows PC. How can Codex read a file Claude Code just created on the other computer? And when you’re out, how can you manage both agents from your phone?

So we built puppyone.

This repository contains the desktop, web, and mobile apps, the CLI, and the service that runs agents on each computer. [puppyone Cloud](https://github.com/puppyone-ai/puppyone-cloud) connects your devices, checks permissions, and manages cloud computers for teams.

<picture>
  <source media="(max-width: 759px) and (prefers-color-scheme: dark)" srcset="assets/readme/agent-panel-mobile-dark.png">
  <source media="(max-width: 759px)" srcset="assets/readme/agent-panel-mobile-light.png">
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/agent-panel-dark.png">
  <img src="assets/readme/agent-panel-light.png" alt="puppyone shows an agent saving invoices from an iPhone and entering them on the accounting PC, alongside live previews of connected devices." width="100%">
</picture>

## Get started

1. **[Download and install puppyone](https://www.puppyone.ai/download) on your first computer.** Sign in to your puppyone account, choose an agent you use, and start a task.

2. **[Install puppyone](https://www.puppyone.ai/download) on your second computer, too.** Sign in with **the same account**. You can now manage agents on both computers from either one. Try continuing the chat you just started.

3. **Pick up the conversation on your phone.** Use the mobile app or [open puppyone in your browser](https://try.puppyone.ai). Sign in with the same account to check progress and reply to agents on either computer.

> The task keeps running on the original computer. Leave it awake, online, and running puppyone.
>
> Want an agent to read files on another computer? On the computer with the files, review the shared folders in **Settings → Computers → Files and Agents**. Automatic setup may share your home folder. Agents run as your user and may access files outside their working folder.

**Linux sign-in** requires a Secret Service provider in your desktop session for both the AppImage and the `.deb`. Open puppyone as your regular desktop user. If prompted, unlock GNOME Keyring or KWallet and try signing in again. You can skip sign-in and work locally.

Working with a team? On the Team plan, invite a teammate to a cloud computer and set a chat to **Team visible** so they can take over. As long as the cloud computer stays on, the task can continue when you close your laptop.

Want to self-host? [Deploy puppyone Cloud](https://github.com/puppyone-ai/puppyone-cloud#self-host).

The [puppyone CLI](cli/README.md) lets you and your agents work from the terminal. The source, npm package, and skill are in `cli/`.

## Does it work with my agent?

You can use Claude Code, Codex, OpenCode, and other agents in puppyone. The agents available on each computer depend on what you’ve installed and signed in to there.

| View | What you can do |
| --- | --- |
| Agents | Check progress by computer, reply to a chat, and approve or decline an action. |
| Screens | View a remote screen. Choose **View only** or **View and control** on the computer you’re connecting to. |
| Files | Browse shared folders by computer. Use **Copy to…** to send a result to another computer. |

File access, remote commands, and screen control have separate permissions. On the hosted service, remote screen access requires a paid seat and the appropriate system permissions.

The table below shows how agents can access your files. Some agents connect to a folder from their own app without running in the control panel.

| Agent | puppyone Local | puppyone Cloud |
| --- | --- | --- |
| <img src="assets/readme/agents/chatgpt.png" alt="" height="24" align="absmiddle"> ChatGPT Web | / | ✅ In app |
| <img src="assets/readme/agents/claude.png" alt="" height="24" align="absmiddle"> Claude | ✅ In app & in puppyone | ✅ In app |
| <img src="assets/readme/agents/chatgpt.png" alt="" height="24" align="absmiddle"> Codex | ✅ In app & in puppyone | ✅ In app |
| <img src="assets/readme/agents/cursor.png" alt="" height="24" align="absmiddle"> Cursor | ✅ In app & in puppyone | ✅ In app |
| <img src="assets/readme/agents/grok.png" alt="" height="24" align="absmiddle"> Grok Bot | / | ✅ In app |
| <img src="assets/readme/agents/hermes.png" alt="" height="24" align="absmiddle"> Hermes | ✅ In app & in puppyone | ✅ In app |
| <img src="assets/readme/agents/manus.png" alt="" height="24" align="absmiddle"> Manus | / | ✅ In app |
| <img src="assets/readme/agents/muse.png" alt="" height="24" align="absmiddle"> Muse | / | ✅ In app |
| <img src="assets/readme/agents/opencode.png" alt="" height="24" align="absmiddle"> OpenCode | ✅ In app & in puppyone | ✅ In app |
| <img src="assets/readme/agents/pi.png" alt="" height="24" align="absmiddle"> Pi | ✅ In app & in puppyone | ✅ In app |
| <img src="assets/readme/agents/viktor.png" alt="" height="24" align="absmiddle"> Viktor | / | ✅ In app |
| <img src="assets/readme/agents/workbuddy.png" alt="" height="24" align="absmiddle"> WorkBuddy | ✅ In app & in puppyone | ✅ In app |
| <img src="assets/readme/agents/puppyone.png" alt="" height="24" align="absmiddle"> Built-in agent | ✅ In puppyone | ✅ In puppyone |

- **In puppyone:** Use the agent directly in the puppyone app, powered by that agent.
- **In app:** Use the agent in its own app, connected to your puppyone folder.

## What files can puppyone open?

Select a computer in the agent view (ADE) to inspect the files it shares. The files stay on that computer.

|                     | Formats                                                                                                                                                        |     |
| ---                 | ---                                                                                                                                                            | --- |
| First-class support | Markdown, CSV, HTML                                                                                                                                            |     |
| Official support    | DOCX, DOC, ODT, RTF, XLSX, XLS, XLSM, ODS, PPTX, PPSX, ODP, PDF, PNG, JPG, SVG, WEBP, GIF, MP3, WAV, MP4, WEBM, TXT, JSON, JSONL, YAML, TOML, CSS, JS, TS, TSX |     |
| Community support   | GLB, ZIP, TAR.GZ                                                                                                                                               |     |

## What if an agent breaks something?

Review the changes on the computer where the task ran. You can restore committed files from Git history. Projects on cloud computers also keep a version history.

## License

Code is licensed under the [Apache License 2.0](LICENSE).

## Privacy

puppyone sends basic product analytics, and you can turn them off in **Settings → Privacy**. Read the full [privacy notice](PRIVACY.md).

## Trademarks

The puppyone name, logos, icons, product marks, and related brand assets are
trademarks or service marks of puppyone and are not licensed under the Apache
License 2.0.

You may use the puppyone name only to refer to the original project or to
accurately describe compatibility with it. You may not use puppyone branding to
imply endorsement, affiliation, or official distribution of a modified build
without prior written permission.

Forks and redistributed builds should use their own product name, app icon, and
branding unless they have explicit permission to use puppyone marks.
