//! Explicit computer mentions in a private local chat. A text match can
//! show a picker. A selection pins a device and a ceiling on the projects this chat may use.
use super::{UnifiedChatConversation, UnifiedSessionState};
use crate::agent::contract::dto::PromptMention;
use crate::agent::contract::session_port::MachineKind;
use crate::features::chat_session::AgentTheme;
use crate::features::{flags, hosts};
use crate::localization::t;
mod access;
mod browser;
mod picker;
use crate::workspace::hosts::computer::Target;
pub(crate) use browser::Attachment;
use browser::Browser;
use gpui::*;
use std::ops::Range;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    account: String,
    alias: String,
    device: String,
    registration: String,
    targets: Vec<Target>,
}

#[derive(Clone, Default)]
pub(crate) struct DraftComputer {
    selected: Vec<Choice>,
    text_only: Option<String>,
    caret: usize,
    query: Option<Range<usize>>,
    changing: bool,
    highlighted: usize,
    scroll: ScrollHandle,
    peer: Option<String>,
    browser: Option<Entity<Browser>>,
}

use crate::features::hosts::mention_alias as alias;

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

fn edit(draft: &mut String, files: &mut [PromptMention], range: Range<usize>, replacement: &str) {
    let start = crate::text::len16(&draft[..range.start]);
    let old = crate::text::len16(&draft[range.clone()]);
    let new = crate::text::len16(replacement);
    for file in files.iter_mut().filter(|m| m.start >= start + old) {
        file.start = file.start - old + new;
        file.end = file.end - old + new;
    }
    draft.replace_range(range, replacement);
}

fn replace(draft: &mut String, files: &mut [PromptMention], range: Range<usize>, name: &str) {
    let space = if range.end == draft.len() { " " } else { "" };
    edit(draft, files, range, &format!("@{name}{space}"));
}

struct Folder {
    id: String,
    name: String,
    command: Option<Target>,
}

struct Peer {
    account: String,
    id: String,
    registration: String,
    alias: String,
    label: String,
    platform: String,
    status: Option<&'static str>,
    folders: Vec<Folder>,
}

impl Peer {
    // Pin identity and authorized scopes. A whole-device choice is explicit.
    fn choice(&self, folder: Option<&Target>) -> Choice {
        let targets = match folder {
            Some(target) => vec![target.clone()],
            None => self
                .folders
                .iter()
                .filter_map(|f| f.command.clone())
                .collect(),
        };
        Choice {
            account: self.account.clone(),
            device: self.id.clone(),
            registration: self.registration.clone(),
            alias: self.alias.clone(),
            targets,
        }
    }

    fn contains(&self, choice: &Choice) -> bool {
        self.status.is_none()
            && self.account == choice.account
            && self.id == choice.device
            && self.registration == choice.registration
            && self.alias == choice.alias
            && choice
                .targets
                .iter()
                .all(|t| self.folders.iter().any(|f| f.command.as_ref() == Some(t)))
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
    let Some(account) = hosts::saved_account_key(cx) else {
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
            let mut folders: Vec<Folder> = device
                .readable_projects()
                .filter(|_| status.is_none())
                .map(|path| {
                    let name = device.path_label(path);
                    let command = Target::resolve(device, &path.id);
                    Folder {
                        id: path.id.clone(),
                        name,
                        command,
                    }
                })
                .collect();
            if let Some(target) = Target::device(device).filter(|_| status.is_none()) {
                folders.insert(
                    0,
                    Folder {
                        id: target.folder_revision().0,
                        name: t("hosts.exec.computer").into(),
                        command: Some(target),
                    },
                );
            }
            Peer {
                account: account.clone(),
                id: device.id.clone(),
                registration: device.registration().to_owned(),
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
    pub mode: Option<String>,
    pub computer: DraftComputer,
}

impl LauncherSubmission {
    pub(crate) fn plain(text: &str) -> Self {
        Self {
            prompt: crate::features::chat_session::SeededSubmission {
                text: text.to_owned(),
                ..Default::default()
            },
            mode: None,
            computer: Default::default(),
        }
    }
}

#[derive(Clone)]
pub(crate) enum Pick {
    Highlight(usize),
    Dismiss,
    Choose(Choice),
    Peer(Option<String>),
    Browse(hosts::AttachmentRoot),
}

fn local(state: &UnifiedSessionState) -> bool {
    state.capabilities.machine_kind == MachineKind::Local && !state.shared
}

impl DraftComputer {
    pub(crate) fn has_selection(&self) -> bool {
        !self.selected.is_empty()
    }

    pub(crate) fn needs_document(&self, text: &str) -> bool {
        self.query.is_some()
            || self.has_selection()
            || self.text_only.is_some()
            || text.contains('@')
    }

    pub(crate) fn menu_open(&self) -> bool {
        self.changing || self.query.is_some()
    }

    pub(crate) fn close_menu(&mut self) {
        self.peer = None;
        self.browser = None;
        self.query = None;
        self.changing = false;
        self.highlighted = 0;
    }
    pub(crate) fn highlight(&mut self, index: usize) {
        self.highlighted = index;
    }
    pub(crate) fn change(&mut self) {
        self.close_menu();
        self.changing = true;
        self.scroll.scroll_to_item(0);
    }
    pub(crate) fn show_peer(&mut self, peer: Option<String>) {
        self.highlighted = 0;
        self.scroll.scroll_to_item(0);
        self.peer = peer;
        self.browser = None;
    }

    // Computer access belongs to the chat, independent of the prompt text.
    pub(crate) fn edited(&mut self, text: &str, files: &[PromptMention]) {
        self.close_menu();
        let typed = mention(text, files).map(|r| &text[r.start + 1..r.end]);
        if self.text_only.as_deref() != typed {
            self.text_only = None;
        }
    }
    pub(crate) fn query_at(&mut self, text: &str, files: &[PromptMention], caret: usize) {
        self.query = text
            .get(..caret)
            .and_then(|prefix| mention(prefix, files))
            .filter(|r| {
                r.end == caret
                    && self.text_only.as_deref() != Some(&text[r.start + 1..r.end])
                    && !text[caret..].starts_with(['/', '\\', '@'])
            });
        if self.query.is_some() {
            self.scroll.scroll_to_item(0);
        }
    }
    pub(crate) fn caret_after_choice(&self, text: &str) -> usize {
        self.caret.min(text.len())
    }

    pub(crate) fn remove(&mut self, device: &str) {
        self.selected.retain(|c| c.device != device);
        self.close_menu();
    }

    pub(crate) fn consume_file_query(
        &mut self,
        text: &mut String,
        files: &mut [PromptMention],
    ) -> Option<usize> {
        let query = self.query.clone();
        self.close_menu();
        if let Some(range) = query
            && text.get(range.clone()).is_some_and(|s| s.starts_with('@'))
        {
            let caret = range.start;
            edit(text, files, range, "");
            return Some(caret);
        }
        None
    }
    pub(crate) fn dismiss(&mut self, text: &str) {
        if let Some(r) = &self.query {
            self.text_only = text
                .get(r.clone())
                .and_then(|s| s.strip_prefix('@'))
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        self.close_menu();
    }
    pub(crate) fn choose(
        &mut self,
        choice: Choice,
        text: &mut String,
        files: &mut [PromptMention],
        cx: &App,
    ) -> bool {
        if choice.targets.is_empty() || !rows(cx).iter().any(|r| r.contains(&choice)) {
            return false;
        }
        let mut next = self.selected.clone();
        next.retain(|c| c.device != choice.device);
        next.push(choice.clone());
        if !crate::agent::contract::session_port::ChatComputer::valid_set(
            &next.iter().map(Choice::snapshot).collect::<Vec<_>>(),
        ) {
            return false;
        }
        if let Some(range) = self.query.clone() {
            if !text.get(range.clone()).is_some_and(|s| s.starts_with('@')) {
                return false;
            }
            let start = range.start;
            if text.trim() == &text[range.clone()] {
                edit(text, files, range, "");
                self.caret = start;
            } else {
                // Keep the target name in a sentence like “copy from @A to @B”.
                replace(text, files, range, &choice.alias);
                self.caret = start + 1 + choice.alias.len();
            }
        } else if !self.changing {
            return false;
        } else {
            self.caret = text.len();
        }
        self.selected = next;
        self.text_only = None;
        self.close_menu();
        true
    }
}

impl UnifiedChatConversation {
    pub(super) fn computer_picker(
        &self,
        state: &UnifiedSessionState,
        a: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> Option<picker::Popup> {
        if state.submitting {
            return None;
        }
        self.computer.picker(
            &state.draft,
            &state.chat_computers,
            self.composer.read(cx).editor(),
            local(state),
            a,
            cx,
            |this, action, window, cx| {
                this.drop_notice = None;
                match action {
                    Pick::Highlight(i) => this.computer.highlight(i),
                    Pick::Peer(peer) => this.computer.show_peer(peer),
                    Pick::Browse(root) => {
                        let session_id = this.session.snapshot().session_id;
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
                                if let Some(caret) = this.computer.consume_file_query(
                                    &mut snapshot.draft,
                                    &mut snapshot.draft_mentions,
                                ) {
                                    this.set_draft(snapshot.draft, snapshot.draft_mentions);
                                    this.on_state_change(window, cx);
                                    this.composer.update(cx, |c, cx| c.place_caret(caret, cx));
                                }
                                this.add_computer_file(file, window, cx);
                            },
                        );
                    }
                    Pick::Dismiss => this.computer.dismiss(&this.session.snapshot().draft),
                    Pick::Choose(choice) => {
                        let mut current = this.session.snapshot();
                        let mut draft = this.computer.clone();
                        if local(&current)
                            && !current.computer_failed
                            && !current.computer_pending
                            && draft.choose(
                                choice,
                                &mut current.draft,
                                &mut current.draft_mentions,
                                cx,
                            )
                        {
                            let caret = draft.caret_after_choice(&current.draft);
                            if current.session_id.is_some()
                                && current.capabilities.supports_chat_computers()
                            {
                                let picked = draft.selected.pop().unwrap().snapshot();
                                let mut next = current.chat_computers.clone();
                                next.retain(|c| c.device != picked.device);
                                next.push(picked);
                                if !this
                                    .session
                                    .edit_chat_computers(&current.chat_computers, next)
                                {
                                    this.drop_notice = Some(t("agent.computer.unavailable").into());
                                    cx.notify();
                                    return;
                                }
                            }
                            this.computer = draft;
                            this.set_draft(current.draft, current.draft_mentions);
                            this.on_state_change(window, cx);
                            this.composer.update(cx, |c, cx| c.place_caret(caret, cx));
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
