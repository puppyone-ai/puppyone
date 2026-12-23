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
    token_id: String,
    device: String,
    registration: String,
    targets: Vec<Target>,
    reads: Vec<Target>,
}

#[derive(Clone, Default)]
pub(crate) struct DraftComputer {
    selected: Option<Choice>,
    text_only: Option<String>,
    // Only a visual span. Never handed to the Host as a file reference.
    span: Option<PromptMention>,
    query: Option<Range<usize>>,
    changing: bool,
    highlighted: usize,
    scroll: ScrollHandle,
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
    read: Option<Target>,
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
    // Pin the identity and the snapshot of eligible projects. An empty
    // snapshot stays mention-only even if permissions change before send.
    fn choice(&self, folder: Option<&Target>) -> Choice {
        let targets = match folder {
            Some(target) => vec![target.clone()],
            None => self
                .folders
                .iter()
                .filter_map(|f| f.command.clone())
                .collect(),
        };
        let reads = self
            .folders
            .iter()
            .filter(|f| folder.is_none() || f.command.as_ref() == folder)
            .filter_map(|f| f.read.clone())
            .collect();
        Choice {
            account: self.account.clone(),
            reads,
            device: self.id.clone(),
            registration: self.registration.clone(),
            alias: self.alias.clone(),
            token_id: format!("{COMPUTER_TOKEN}{}:{}", self.platform, self.label),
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
                .reads
                .iter()
                .all(|t| self.folders.iter().any(|f| f.read.as_ref() == Some(t)))
            && choice
                .targets
                .iter()
                .all(|t| self.folders.iter().any(|f| f.command.as_ref() == Some(t)))
    }
}

// Stable across reconnects. hosts::current additionally checks the current
// login instance and epoch, including when a prior account had the same name.
fn account(cx: &App) -> Option<String> {
    let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
    let key = serde_json::json!([binding.environment.api(), binding.user]);
    Some(
        blake3::hash(key.to_string().as_bytes())
            .to_hex()
            .to_string(),
    )
}

// Presence, read access and terminal access are three separate questions.
fn rows(cx: &App) -> Vec<Peer> {
    if !flags::host_devices_available(cx) {
        return Vec::new();
    }
    let Some(catalog) = hosts::current(cx) else {
        return Vec::new();
    };
    let Some(account) = account(cx) else {
        return Vec::new();
    };
    catalog
        .others()
        .map(|device| {
            let mut alias = alias(&device.name);
            if alias.is_empty() || alias.len() > 256 {
                alias = "Computer".into();
            }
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
                    let command = Target::resolve(device, &path.id);
                    Folder {
                        read: Target::readable(device, &path.id),
                        id: path.id.clone(),
                        name,
                        command,
                    }
                })
                .collect();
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

const COMPUTER_TOKEN: &str = "computer-mention:";
pub(crate) fn is_computer_token(id: &str) -> bool {
    id.starts_with(COMPUTER_TOKEN)
}
pub(crate) fn token_identity(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix(COMPUTER_TOKEN)?.split_once(':')
}

impl DraftComputer {
    pub(crate) fn needs_document(&self, text: &str) -> bool {
        self.query.is_some()
            || self.selected.is_some()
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
        self.changing = self.selected.is_some();
        self.scroll.scroll_to_item(0);
    }
    pub(crate) fn show_peer(&mut self, peer: Option<String>) {
        self.highlighted = 0;
        self.scroll.scroll_to_item(0);
        self.peer = peer;
        self.browser = None;
    }

    // The editor moves the token with the text. Only an already selected
    // device can follow it. A pasted name or restored draft cannot grant access.
    pub(crate) fn edited(&mut self, text: &str, files: &[PromptMention]) {
        self.close_menu();
        self.span = self.selected.as_ref().and_then(|choice| {
            files
                .iter()
                .find(|m| m.reference_id == choice.token_id)
                .cloned()
        });
        if self.selected_range(text).is_none() {
            self.selected = None;
            self.span = None;
        }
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
    fn selected_range(&self, text: &str) -> Option<Range<usize>> {
        let choice = self.selected.as_ref()?;
        let span = self.span.as_ref()?;
        let range =
            crate::text::head16(text, span.start).len()..crate::text::head16(text, span.end).len();
        (text.get(range.clone())?.strip_prefix('@')? == choice.alias).then_some(range)
    }
    pub(crate) fn after_token(&self, text: &str) -> usize {
        self.selected_range(text).map_or(text.len(), |r| r.end)
    }
    pub(super) fn decorate(&self, text: &str, files: &mut Vec<PromptMention>) {
        if let Some(span) = self.span.as_ref()
            && self.selected_range(text).is_some()
            && !files
                .iter()
                .any(|m| m.start < span.end && span.start < m.end)
        {
            files.push(span.clone());
        }
    }
    pub(super) fn trim_leading(&mut self, text: &str) {
        // The first text-only submission is trimmed before entering the session.
        if let Some(span) = &mut self.span {
            let removed =
                crate::text::len16(&text[..text.len() - crate::text::trim_start(text).len()]);
            span.start = span.start.saturating_sub(removed);
            span.end = span.end.saturating_sub(removed);
        }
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
        files: &mut Vec<PromptMention>,
        cx: &App,
    ) -> bool {
        if !rows(cx).iter().any(|r| r.contains(&choice)) {
            return false;
        }
        let old = self.selected_range(text);
        let Some(mut range) = (if self.changing {
            old.clone()
        } else {
            self.query.clone()
        }) else {
            return false;
        };
        if !text.get(range.clone()).is_some_and(|s| s.starts_with('@')) {
            return false;
        }
        files.retain(|m| !is_computer_token(&m.reference_id));
        if let Some(prev) = old
            && prev != range
        {
            if prev.end <= range.start {
                range = range.start - prev.len()..range.end - prev.len();
            }
            edit(text, files, prev, "");
        }
        let start = crate::text::len16(&text[..range.start]);
        replace(text, files, range, &choice.alias);
        let span = PromptMention {
            reference_id: choice.token_id.clone(),
            start,
            end: start + 1 + crate::text::len16(&choice.alias),
        };
        files.push(span.clone());
        files.sort_by_key(|m| m.start);
        self.span = Some(span);
        self.selected = Some(choice);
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
                                this.computer
                                    .decorate(&snapshot.draft, &mut snapshot.draft_mentions);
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
                        if local(&current)
                            && this.computer.choose(
                                choice,
                                &mut current.draft,
                                &mut current.draft_mentions,
                                cx,
                            )
                        {
                            let caret = this.computer.after_token(&current.draft);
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
