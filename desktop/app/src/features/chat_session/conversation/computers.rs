//! Explicit computer mentions in a private local chat. A text match can
//! show a picker. Only a click pins a particular device and shared folder.
use super::{UnifiedChatConversation, UnifiedSessionState};
use crate::agent::contract::dto::PromptMention;
use crate::agent::contract::session_port::MachineKind;
use crate::features::chat_session::{AgentTheme, session::ComputerSelection};
use crate::features::{flags, hosts};
use crate::localization::{bidi_isolate, t};
mod browser;
mod picker;
use crate::workspace::hosts::computer::Target;
pub(crate) use browser::Attachment;
use browser::Browser;
use gpui::*;
use std::ops::Range;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    alias: String,
    label: String,
    target: Target,
}

#[derive(Clone, Default)]
pub(crate) struct DraftComputer {
    selected: Option<Choice>,
    text_only: Option<String>,
    menu: bool,
    peer: Option<String>,
    browser: Option<Entity<Browser>>,
}

fn alias(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Byte offsets in the document. File chips have UTF-16 offsets.
fn mention(draft: &str, files: &[PromptMention]) -> Option<Range<usize>> {
    draft.rmatch_indices('@').find_map(|(start, _)| {
        if draft[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || "._-/@".contains(c))
        {
            return None;
        }
        let after = &draft[start + 1..];
        let len = after
            .find(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_'))
            .unwrap_or(after.len());
        let end = start + 1 + len;
        if draft[end..].starts_with(['@', '/', '\\'])
            || (draft[end..].starts_with('.')
                && draft[end + 1..].starts_with(char::is_alphanumeric))
        {
            return None;
        }
        let offset = draft[..start].encode_utf16().count();
        if files.iter().any(|m| m.start <= offset && offset < m.end) {
            return None;
        }
        Some(start..end)
    })
}

fn replace(draft: &mut String, files: &mut [PromptMention], range: Range<usize>, name: &str) {
    let start = draft[..range.start].encode_utf16().count();
    let old = draft[range.clone()].encode_utf16().count();
    let space = if range.end == draft.len() { " " } else { "" };
    let prefix = if range.is_empty() && draft[..range.start].ends_with(|c: char| !c.is_whitespace())
    {
        " "
    } else {
        ""
    };
    let replacement = format!("{prefix}@{name}{space}");
    let new = replacement.encode_utf16().count();
    for file in files.iter_mut().filter(|m| m.start >= start + old) {
        file.start = file.start - old + new;
        file.end = file.end - old + new;
    }
    draft.replace_range(range, &replacement);
}

struct Folder {
    id: String,
    name: String,
    command: Option<Choice>,
}

struct Peer {
    id: String,
    alias: String,
    label: String,
    platform: String,
    status: Option<&'static str>,
    folders: Vec<Folder>,
}

impl Peer {
    fn contains(&self, choice: &Choice) -> bool {
        self.folders
            .iter()
            .any(|f| f.command.as_ref() == Some(choice))
    }
}

// Presence, read access and terminal access are three separate questions.
fn rows(cx: &App) -> Vec<Peer> {
    if !flags::host_devices_available(cx) {
        return Vec::new();
    }
    let Some(catalog) = hosts::current(cx) else {
        return Vec::new();
    };
    catalog
        .others()
        .map(|device| {
            let alias = alias(&device.name);
            let label = catalog.device_label(device);
            let status = if device.paused() {
                Some(t("native.chatApps.statusPaused"))
            } else if !catalog.reachable(device, cx) {
                Some(t("hosts.paths.offline"))
            } else {
                None
            };
            let folders = device
                .readable_projects()
                .filter(|_| status.is_none())
                .map(|path| {
                    let name = device.path_label(path);
                    let command = Target::resolve(device, &path.id)
                        .filter(|_| !alias.is_empty() && alias.len() <= 256)
                        .map(|target| Choice {
                            alias: alias.clone(),
                            label: format!("{} / {}", bidi_isolate(&label), bidi_isolate(&name)),
                            target,
                        });
                    Folder {
                        id: path.id.clone(),
                        name,
                        command,
                    }
                })
                .collect();
            Peer {
                id: device.id.clone(),
                alias,
                label,
                platform: device.platform.clone(),
                status,
                folders,
            }
        })
        .collect()
}

/// Desktop-only, per-launch intent. Never serialized into a chat or its history.
pub(crate) struct LauncherSubmission {
    pub prompt: crate::features::chat_session::SeededSubmission,
    pub computer: DraftComputer,
}

impl LauncherSubmission {
    pub(crate) fn plain(text: &str) -> Self {
        Self {
            prompt: crate::features::chat_session::SeededSubmission {
                text: text.to_owned(),
                ..Default::default()
            },
            computer: Default::default(),
        }
    }
}

pub(crate) enum Pick {
    Attach,
    Dismiss,
    Choose(Choice),
    Peer(Option<String>),
    Browse(hosts::AttachmentRoot),
}

fn local(state: &UnifiedSessionState) -> bool {
    state.capabilities.machine_kind == MachineKind::Local && !state.shared
}

impl DraftComputer {
    pub(crate) fn needs_document(&self, text: &str) -> bool {
        self.menu || self.selected.is_some() || self.text_only.is_some() || text.contains('@')
    }

    pub(crate) fn toggle_menu(&mut self) {
        let open = !self.menu;
        self.close_menu();
        self.menu = open;
    }

    pub(crate) fn close_menu(&mut self) {
        self.peer = None;
        self.browser = None;
        self.menu = false;
    }

    pub(crate) fn show_peer(&mut self, peer: Option<String>) {
        self.peer = peer;
        self.browser = None;
    }

    pub(crate) fn consume_file_query(
        &mut self,
        text: &mut String,
        files: &mut [PromptMention],
    ) -> bool {
        let query = mention(text, files).filter(|r| {
            r.end == text.len()
                && (!self.menu || r.len() == 1)
                && self.selected.is_none()
                && self.text_only.is_none()
        });
        self.close_menu();
        if let Some(range) = query {
            text.truncate(range.start);
            return true;
        }
        false
    }

    pub(crate) fn dismiss(&mut self, text: &str, files: &[PromptMention]) {
        if !self.menu {
            self.selected = None;
            self.text_only = mention(text, files).map(|r| text[r.start + 1..r.end].to_owned());
        }
        self.close_menu();
    }

    pub(crate) fn edited(&mut self, text: &str, files: &[PromptMention]) {
        self.close_menu();
        let typed = mention(text, files).map(|r| &text[r.start + 1..r.end]);
        if self.text_only.as_deref() != typed {
            self.text_only = None;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|c| Some(c.alias.as_str()) != typed)
        {
            self.selected = None;
        }
    }

    pub(crate) fn choose(
        &mut self,
        choice: Choice,
        text: &mut String,
        files: &mut [PromptMention],
        cx: &App,
    ) -> bool {
        if !rows(cx).iter().any(|r| r.contains(&choice)) {
            return false;
        }
        let range = mention(text, files).filter(|r| {
            !self.menu
                || self.selected.is_some()
                || (r.end == text.len()
                    && choice
                        .alias
                        .to_lowercase()
                        .starts_with(&text[r.start + 1..r.end].to_lowercase()))
        });
        let end = text.len();
        replace(text, files, range.unwrap_or(end..end), &choice.alias);
        self.selected = Some(choice);
        self.text_only = None;
        self.close_menu();
        true
    }

    pub(super) fn selection(
        &self,
        state: &UnifiedSessionState,
        cx: &App,
    ) -> Result<Option<ComputerSelection>, &'static str> {
        if !local(state) {
            return if self.selected.is_some() {
                Err(t("agent.computer.unavailable"))
            } else {
                Ok(None)
            };
        }
        self.resolve(&state.draft, &state.draft_mentions, cx)
    }

    pub(crate) fn resolve(
        &self,
        text: &str,
        files: &[PromptMention],
        cx: &App,
    ) -> Result<Option<ComputerSelection>, &'static str> {
        let typed = mention(text, files).map(|r| &text[r.start + 1..r.end]);
        if let Some(choice) = &self.selected {
            if typed != Some(&choice.alias) || !rows(cx).iter().any(|r| r.contains(choice)) {
                return Err(t("agent.computer.unavailable"));
            }
            let hosts = hosts::current(cx)
                .and_then(|catalog| catalog.hosts())
                .ok_or_else(|| t("agent.computer.unavailable"))?;
            return Ok(Some(ComputerSelection {
                hosts,
                target: choice.target.clone(),
                alias: choice.alias.clone(),
            }));
        }
        if let Some(name) = typed
            && !name.is_empty()
            && self.text_only.as_deref() != typed
            && rows(cx).iter().any(|c| c.alias.eq_ignore_ascii_case(name))
        {
            return Err(t("agent.computer.select"));
        }
        Ok(None)
    }
}

impl UnifiedChatConversation {
    pub(super) fn computer_picker(
        &self,
        state: &UnifiedSessionState,
        a: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if state.submitting {
            return None;
        }
        self.computer.picker(
            &state.draft,
            &state.draft_mentions,
            local(state),
            a,
            cx,
            |this, action, window, cx| {
                let mut current = this.session.snapshot();
                this.drop_notice = None;
                match action {
                    Pick::Peer(peer) => this.computer.show_peer(peer),
                    Pick::Browse(root) => {
                        let session_id = current.session_id.clone();
                        this.computer.browse(
                            root,
                            window,
                            cx,
                            move |this, source, file, window, cx| {
                                let mut snapshot = this.session.snapshot();
                                if !this.computer.browsing(source)
                                    || session_id != snapshot.session_id
                                    || !local(&snapshot)
                                    || snapshot.submitting
                                {
                                    return;
                                }
                                if this.computer.consume_file_query(
                                    &mut snapshot.draft,
                                    &mut snapshot.draft_mentions,
                                ) {
                                    this.set_draft(snapshot.draft, snapshot.draft_mentions);
                                }
                                this.add_computer_file(file, window, cx);
                            },
                        );
                    }
                    Pick::Attach => {
                        this.computer.close_menu();
                        this.pick_files(window, cx);
                    }
                    Pick::Dismiss => this
                        .computer
                        .dismiss(&current.draft, &current.draft_mentions),
                    Pick::Choose(choice) => {
                        if local(&current)
                            && this.computer.choose(
                                choice,
                                &mut current.draft,
                                &mut current.draft_mentions,
                                cx,
                            )
                        {
                            this.set_draft(current.draft, current.draft_mentions);
                            this.on_state_change(window, cx);
                        } else {
                            this.drop_notice = Some(t("agent.computer.unavailable").into());
                        }
                    }
                }
                this.focus_composer(window, cx);
                cx.notify();
            },
        )
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/chat/unit/po_app/computers.rs"]
mod unit_tests;
