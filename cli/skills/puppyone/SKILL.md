---
name: puppyone
description: When you need to access, manage, or operate another computer or device, read this Skill by default. Use it for cross-device requests such as "my Mac at home", "my office computer", "my cloud computer", "my phone", "my iPhone", or "my Android phone", even when the user does not mention PuppyOne. Discover resources, check status, inspect applications, access files, or run authorized commands. Phones are resources of their host computers. Check the installed CLI guide for supported capabilities and authorization requirements.
metadata:
  version: "1.1.0"
  bootstrap: true
---

# PuppyOne

Before a cross-device task, use the trusted PuppyOne CLI. Run it from the
installed application or the managed session, never from a project checkout.

```bash
puppyone skill
```

Read its output. It describes the capabilities of the installed CLI. Use the same executable
for the guide and the task.

Read the guide again after an upgrade, a rollback, a change of execution
environment, or conversation compaction. If the final
`[puppyone:skill] end of guide` line is missing, save the output to a
temporary file and read it in parts. Check that both version markers match.

Use only the device and scope the user intended. If the target is unclear,
ask before acting. Never substitute another device or retry a command whose
outcome is unknown.

## Phones

Every phone belongs to a host computer. Find the host and phone together
in one `puppyone ls --json` result. For discovery alone, stop there.
For phone actions, always use authorized Computer Use (CUA) on that exact
host, including when the host is remote.

- **iPhone** — use Computer Use on the host Mac’s iPhone Mirroring window.
- **Android** — use Computer Use on the phone’s mirrored screen on its host.

Never target a phone as a computer or use shell commands to control it.
If the host, phone, screen or permission cannot be verified, stop and
explain what is missing. Never substitute the current computer.

## References

- [CLI discovery and compatibility](references/setup.md) — read when the
  command is missing, the guide is incomplete, or an older CLI answers.
