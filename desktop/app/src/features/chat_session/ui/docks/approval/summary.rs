//! Providers can put the very same script into command, title and reason,
//! sometimes with a shorter prefix in the latter two. Preserve the actual
//! command verbatim. Never extract claims about its effects from comments.
use crate::agent::contract::dto::Approval;
use crate::localization::t;

pub(super) struct Summary<'a> {
    pub title: &'a str,
    pub reason: Option<&'a str>,
    pub body: Option<&'a str>,
    pub is_command: bool,
    pub extra: Vec<&'a str>,
}

fn long(text: &str) -> bool {
    text.contains(['\n', '\r']) || text.chars().nth(80).is_some()
}

fn repeats(text: &str, source: &str) -> bool {
    let prefix = text.strip_suffix('…').or_else(|| text.strip_suffix("..."));
    text == source.trim()
        || (long(text) && source.trim_start().starts_with(text))
        || prefix.is_some_and(|p| !p.is_empty() && source.trim_start().starts_with(p))
}

fn python_script(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let executable = words.next().unwrap_or_default().rsplit('/').next();
    matches!(executable, Some("python" | "python3")) && matches!(words.next(), Some("-" | "-c"))
}

impl<'a> Summary<'a> {
    pub fn new(approval: &'a Approval) -> Self {
        let raw_title = &approval.title;
        let title = raw_title.trim();
        let mut reason = approval.reason.as_deref().filter(|r| !r.trim().is_empty());
        let command = approval.command.as_deref().filter(|c| !c.trim().is_empty());
        let mut body = command;
        let mut extra = Vec::new();

        // Some adapters send only a tool title, or a truncated title and
        // its longer original in reason. Keep the longest supplied version.
        let mut show_title = !title.is_empty();
        if let Some(r) = reason {
            if repeats(r.trim(), title) {
                reason = None;
            } else if !title.is_empty() && repeats(title, r) {
                show_title = false;
            }
        }
        if let Some(cmd) = command {
            show_title &= !repeats(title, cmd)
                && title.strip_prefix("Run ") != Some(cmd.trim())
                && title != "Approval required"
                && !matches!(
                    title,
                    "Run command" | "bash" | "Bash" | "shell" | "Shell" | "terminal"
                );
            reason = reason.filter(|r| !repeats(r.trim(), cmd));
        }
        if show_title && (long(title) || (command.is_none() && python_script(title))) {
            show_title = false;
            if body.is_none() {
                body = Some(raw_title);
            } else {
                extra.push(raw_title.as_str());
            }
        }
        if let Some(r) = reason
            && long(r.trim())
        {
            reason = None;
            if body.is_none() {
                body = Some(r);
            } else {
                extra.push(r);
            }
        }
        let python = body.is_some_and(python_script);
        let is_command = command.is_some()
            || python
            || (approval.kind == "command" && body.is_some() && !show_title);
        let title = if show_title && title == "Operate this computer's desktop" {
            t("agent.approval.operateDesktop")
        } else if show_title {
            title
        } else if python {
            t("agent.approval.runPython")
        } else if is_command {
            t("agent.approval.runCommand")
        } else {
            t("agent.approval.required")
        };
        Self {
            title,
            reason: reason.map(str::trim),
            body,
            is_command,
            extra,
        }
    }
}
