//! Explicit computer mentions in a private local chat. A text match can
//! show a picker. Only a click pins a particular device and shared folder.
use super::{UnifiedChatConversation, UnifiedSessionState};
use crate::agent::contract::dto::PromptMention;
use crate::agent::contract::session_port::MachineKind;
use crate::features::chat_session::{AgentTheme, session::ComputerSelection};
use crate::features::{flags, hosts};
use crate::localization::{bidi_isolate, t};
use crate::theme;
use crate::workspace::hosts::computer::Target;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use std::ops::Range;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Choice {
    alias: String,
    label: String,
    target: Target,
}

#[derive(Default)]
pub(super) struct DraftComputer {
    selected: Option<Choice>,
    text_only: bool,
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
    let replacement = format!("@{name}{space}");
    let new = replacement.encode_utf16().count();
    for file in files.iter_mut().filter(|m| m.start >= start + old) {
        file.start = file.start - old + new;
        file.end = file.end - old + new;
    }
    draft.replace_range(range, &replacement);
}

fn choices(state: &UnifiedSessionState, cx: &App) -> Vec<Choice> {
    if !state.draft.contains('@')
        || state.capabilities.machine_kind != MachineKind::Local
        || state.shared
        || !flags::host_devices_available(cx)
    {
        return Vec::new();
    }
    let Some(catalog) = hosts::current(cx) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for device in catalog.others().filter(|d| catalog.reachable(d, cx)) {
        let name = alias(&device.name);
        if name.is_empty() || name.len() > 256 {
            continue;
        }
        for folder in device.readable_projects() {
            if let Some(target) = Target::resolve(device, &folder.id) {
                let label = format!(
                    "{}  /  {}",
                    bidi_isolate(&catalog.device_label(device)),
                    bidi_isolate(&device.path_label(folder))
                );
                rows.push(Choice {
                    alias: name.clone(),
                    label,
                    target,
                });
            }
        }
    }
    rows
}

impl DraftComputer {
    pub(super) fn edited(&mut self, text: &str, files: &[PromptMention]) {
        self.text_only = false;
        if let Some(choice) = &self.selected
            && !mention(text, files).is_some_and(|r| text[r.start + 1..r.end] == choice.alias)
        {
            self.selected = None;
        }
    }

    pub(super) fn selection(
        &self,
        state: &UnifiedSessionState,
        cx: &App,
    ) -> Result<Option<ComputerSelection>, &'static str> {
        if self.text_only {
            return Ok(None);
        }
        let Some(range) = mention(&state.draft, &state.draft_mentions) else {
            return Ok(None);
        };
        let typed = &state.draft[range.start + 1..range.end];
        let options = choices(state, cx);
        if let Some(choice) = &self.selected {
            if typed != choice.alias || !options.contains(choice) {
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
        if options.iter().any(|c| c.alias.eq_ignore_ascii_case(typed)) {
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
        if state.running() || state.submitting || self.computer.text_only {
            return None;
        }
        let range = mention(&state.draft, &state.draft_mentions)?;
        let typed = &state.draft[range.start + 1..range.end];
        let mut rows = choices(state, cx);
        let selected = self.computer.selected.as_ref();
        if let Some(choice) = selected {
            rows.retain(|c| c == choice);
        } else {
            let partial = range.end == state.draft.len();
            rows.retain(|c| {
                c.alias.eq_ignore_ascii_case(typed)
                    || (partial && c.alias.to_lowercase().starts_with(&typed.to_lowercase()))
            });
            if rows.is_empty() {
                return None;
            }
        }
        let title = if rows.is_empty() {
            t("agent.computer.unavailable")
        } else if selected.is_some() {
            t("agent.computer.selected")
        } else {
            t("agent.computer.select")
        };
        let hover = a.row_hover;
        let mut list = v_flex()
            .id("computer-choices")
            .max_h(px(124.))
            .overflow_y_scroll();
        for (index, row) in rows.into_iter().enumerate() {
            let range = range.clone();
            let label = h_flex()
                .min_w_0()
                .gap(px(8.))
                .px(px(6.))
                .py(px(5.))
                .child(
                    div()
                        .text_color(a.text)
                        .truncate()
                        .child(format!("@{}", row.alias)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(a.text_muted)
                        .child(row.label.clone()),
                );
            list = if selected.is_some() {
                list.child(label)
            } else {
                let draft = state.draft.clone();
                list.child(
                    label
                        .id(("select-computer", index))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let mut current = this.session.snapshot();
                            if current.draft != draft || !choices(&current, cx).contains(&row) {
                                return;
                            }
                            replace(
                                &mut current.draft,
                                &mut current.draft_mentions,
                                range.clone(),
                                &row.alias,
                            );
                            this.set_draft(current.draft, current.draft_mentions);
                            this.computer.selected = Some(row.clone());
                            this.drop_notice = None;
                            this.on_state_change(window, cx);
                            this.focus_composer(window, cx);
                        })),
                )
            };
        }
        Some(
            v_flex()
                .w_full()
                .p(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(a.border_subtle)
                .bg(a.composer_surface)
                .text_size(px(theme::ty().left.meta))
                .child(
                    h_flex()
                        .justify_between()
                        .gap(px(6.))
                        .px(px(6.))
                        .text_color(a.text_muted)
                        .child(div().min_w_0().child(title))
                        .child(
                            div()
                                .id("computer-as-text")
                                .cursor_pointer()
                                .rounded(px(4.))
                                .px(px(4.))
                                .py(px(3.))
                                .hover(move |s| s.bg(hover))
                                .child(t("agent.computer.textOnly"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.computer = DraftComputer {
                                        text_only: true,
                                        selected: None,
                                    };
                                    this.drop_notice = None;
                                    this.focus_composer(window, cx);
                                    cx.notify();
                                })),
                        ),
                )
                .child(list)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/chat/unit/po_app/computers.rs"]
mod unit_tests;
