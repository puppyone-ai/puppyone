//! Slack's channel picker in "Add to chat": the workspace, its channels to
//! search and pick from, who may ask there, and one press that puts the
//! Agent in, with no line to copy and no knock to answer
//! (artifact `ade-slack-connect/v1.html`, "best": pick a channel here).
use super::chat_apps::{marked, platform_mark, who_label};
use super::invite::action;
use super::*;
use crate::features::cloud::{AddFlow, FlowError};
use crate::ui::components::{Select, SelectOption};
use crate::workspace::cloud::chat_apps::{Platform, SlackChannel, WhoCanAsk};

/// Copy as owned text; the glob import's `tr` lends it.
fn tr(key: &str) -> String {
    crate::localization::t(key).to_string()
}

const ROW: f32 = 32.;
/// About seven rows; more scroll.
const LIST_MAX: f32 = 228.;

/// Where a channel stands for this project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seat {
    /// Free to pick; how many people are in it, when Slack says.
    Free(Option<u32>),
    /// It is in this project's chats already.
    Here,
    /// Another project has it.
    Elsewhere,
}
pub(super) fn seat(channel: &SlackChannel) -> Seat {
    match &channel.bound {
        // A channel still knocking here is let in by picking it, and one it
        // was removed from there is brought back by picking it ("Add again").
        Some(b) if b.here && b.state.as_deref() != Some("asking") && !b.removed => Seat::Here,
        Some(b) if !b.here => Seat::Elsewhere,
        _ => Seat::Free(channel.members),
    }
}
/// The channels the search leaves: by name, with or without the `#`.
pub(super) fn matching<'a>(channels: &'a [SlackChannel], query: &str) -> Vec<&'a SlackChannel> {
    let needle = query.trim().trim_start_matches('#').to_lowercase();
    channels
        .iter()
        .filter(|c| needle.is_empty() || c.name.to_lowercase().contains(&needle))
        .collect()
}

impl WindowCloud {
    pub(super) fn slack_picker(&self, flow: &AddFlow, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().ui;
        let chats = self.chats.read(cx);
        let mention = chats.mention(Platform::Slack).to_owned();
        let workspaces: Vec<(String, String)> = chats
            .slack_workspaces()
            .map(|c| (c.id.clone(), c.display_name.clone()))
            .collect();
        let entity = self.chats.clone();
        let listed = flow.channels.as_ref();
        let workspace = listed
            .map(|l| l.workspace_name.clone())
            .or_else(|| flow.connection.as_ref().map(|c| c.display_name.clone()))
            .unwrap_or_default();
        let current = flow.connection.as_ref().map(|c| c.id.clone());
        let hint = |text: String| {
            div()
                .text_size(px(ty.caption))
                .line_height(px(16.))
                .text_color(t.subtle)
                .child(text)
        };

        // The workspace, and a way to another one.
        let switch = {
            let entity = entity.clone();
            let label = tr("native.chatApps.switchWorkspace");
            Select::new("cloud-chat-slack-workspace", label, move |_| {
                let mut options: Vec<SelectOption> = workspaces
                    .iter()
                    .map(|(id, name)| {
                        let (entity, id) = (entity.clone(), id.clone());
                        SelectOption::new(name.clone())
                            .selected(current.as_deref() == Some(id.as_str()))
                            .on_select(move |_, cx| {
                                entity.update(cx, |c, cx| c.slack_switch(&id, cx))
                            })
                    })
                    .collect();
                let entity = entity.clone();
                options.push(
                    SelectOption::new(tr("native.chatApps.addWorkspace"))
                        .on_select(move |_, cx| entity.update(cx, |c, cx| c.slack_install(cx))),
                );
                options
            })
            .disabled(flow.busy)
        };
        let head = h_flex()
            .id("cloud-chat-slack-head")
            .debug_selector(|| "cloud-chat-slack-head".into())
            .gap(px(10.))
            .items_center()
            .child(platform_mark(Platform::Slack, 26., t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(workspace),
            )
            .child(div().flex_none().child(switch));

        // The scopes it lacks: one reconnect before it can join by itself.
        let reconnect = (listed.is_some_and(|l| !l.missing_scopes.is_empty())
            || flow.error == Some(FlowError::SlackReconnect))
        .then(|| {
            let entity = entity.clone();
            h_flex()
                .id("cloud-chat-slack-pick-reconnect")
                .debug_selector(|| "cloud-chat-slack-pick-reconnect".into())
                .gap(px(10.))
                .items_center()
                .justify_between()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(10.))
                .bg(theme::alpha(t.warning, 0.10))
                .border_1()
                .border_color(theme::alpha(t.warning, 0.30))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(ty.caption))
                        .line_height(px(16.))
                        .text_color(t.text)
                        .child(tr("native.chatApps.slackPickReconnect")),
                )
                .child(marked(
                    "cloud-chat-slack-pick-reinstall",
                    action(
                        "cloud-chat-slack-pick-reinstall",
                        tr("native.chatApps.reconnectSlack"),
                        ButtonVariant::Outline,
                    )
                    .on_click(move |_, _, cx| entity.update(cx, |c, cx| c.slack_install(cx))),
                ))
        });

        let query = self.chat_inputs.channel_search.read(cx).text().to_owned();
        let list: AnyElement = match listed {
            None if flow.busy => h_flex()
                .id("cloud-chat-slack-reading")
                .debug_selector(|| "cloud-chat-slack-reading".into())
                .h(px(ROW * 3.))
                .gap(px(8.))
                .items_center()
                .justify_center()
                .text_color(t.muted)
                .child(
                    Icon::new("loader-circle")
                        .with_size(px(14.))
                        .stroke(2.)
                        .color(t.accent_text)
                        .spinning("cloud-chat-slack-reading-spin"),
                )
                .child(tr("native.chatApps.readingChannels"))
                .into_any_element(),
            None => {
                let entity = entity.clone();
                h_flex()
                    .h(px(ROW * 2.))
                    .gap(px(10.))
                    .items_center()
                    .justify_center()
                    .child(marked(
                        "cloud-chat-slack-reread",
                        action(
                            "cloud-chat-slack-reread",
                            tr("native.chatApps.tryAgain"),
                            ButtonVariant::Outline,
                        )
                        .on_click(move |_, _, cx| entity.update(cx, |c, cx| c.pick(cx))),
                    ))
                    .into_any_element()
            }
            Some(listed) => {
                let shown = matching(&listed.channels, &query);
                let empty = if listed.channels.is_empty() {
                    Some("native.chatApps.noChannels")
                } else if shown.is_empty() {
                    Some("native.chatApps.noChannelMatch")
                } else {
                    None
                };
                let rows = shown
                    .into_iter()
                    .map(|channel| self.channel_row(channel, flow, cx))
                    .collect::<Vec<_>>();
                v_flex()
                    .id("cloud-chat-slack-channels")
                    .debug_selector(|| "cloud-chat-slack-channels".into())
                    .max_h(px(LIST_MAX))
                    .overflow_y_scroll()
                    .p(px(4.))
                    .rounded(px(10.))
                    .bg(theme::alpha(t.inset, 0.3))
                    .border_1()
                    .border_color(t.border_subtle)
                    .children(rows)
                    .children(empty.map(|key| {
                        div()
                            .h(px(ROW * 2.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(t.subtle)
                            .child(tr(key))
                    }))
                    .into_any_element()
            }
        };

        // Private channels show once it is in them.
        let notes = {
            let entity = entity.clone();
            v_flex()
                .gap(px(4.))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .justify_between()
                        .child(
                            hint(tf(
                                "native.chatApps.privateHint",
                                &[("mention", mention.into())],
                            ))
                            .flex_1()
                            .min_w_0(),
                        )
                        .child(marked(
                            "cloud-chat-slack-refresh",
                            action(
                                "cloud-chat-slack-refresh",
                                tr("native.chatApps.refresh"),
                                ButtonVariant::Ghost,
                            )
                            .disabled(flow.busy)
                            .on_click(move |_, _, cx| entity.update(cx, |c, cx| c.pick(cx))),
                        )),
                )
                .when(listed.is_some_and(|l| !l.complete), |d| {
                    d.child(hint(tr("native.chatApps.firstThousand")))
                })
        };

        // Who may ask in the channel picked.
        let picked = flow
            .channel
            .as_ref()
            .and_then(|id| listed.and_then(|l| l.channels.iter().find(|c| &c.id == id).cloned()));
        let picked_name = picked.as_ref().map(|c| format!("#{}", c.name));
        let who_hint = picked_name.as_ref().map(|name| match flow.who {
            WhoCanAsk::Members => tf(
                "native.chatApps.membersHint",
                &[("chat", name.clone().into())],
            ),
            WhoCanAsk::Owner => tr("native.chatApps.ownerHint"),
            WhoCanAsk::Anyone => tf(
                "native.chatApps.anyoneHint",
                &[("chat", name.clone().into())],
            ),
        });
        let who = {
            let entity = entity.clone();
            let current = flow.who;
            Select::new("cloud-chat-slack-who", who_label(current), move |_| {
                WhoCanAsk::choices(Platform::Slack)
                    .iter()
                    .copied()
                    .map(|w| {
                        let entity = entity.clone();
                        SelectOption::new(who_label(w))
                            .selected(w == current)
                            .on_select(move |_, cx| entity.update(cx, |c, cx| c.pick_who(w, cx)))
                    })
                    .collect()
            })
            .disabled(flow.busy)
        };
        let who_row = h_flex()
            .id("cloud-chat-slack-who-row")
            .gap(px(12.))
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(div().text_color(t.text).child(tr("native.chatApps.who")))
                    .children(who_hint.map(hint)),
            )
            .child(div().flex_none().child(who));

        let can_put = picked
            .as_ref()
            .is_some_and(|c| matches!(seat(c), Seat::Free(_)))
            && !flow.busy;
        let put = {
            let entity = entity.clone();
            marked(
                "cloud-chat-slack-put",
                action(
                    "cloud-chat-slack-put",
                    match &picked_name {
                        Some(name) => tf("native.chatApps.putIn", &[("chat", name.clone().into())]),
                        None => tr("native.chatApps.pickStep"),
                    },
                    ButtonVariant::FilledPrimary,
                )
                .disabled(!can_put)
                .on_click(move |_, _, cx| entity.update(cx, |c, cx| c.bind(cx))),
            )
        };
        let footer = h_flex()
            .gap(px(10.))
            .items_center()
            .justify_between()
            .child(hint(tr("native.chatApps.putInNote")).flex_1().min_w_0())
            .child(div().flex_none().child(put));
        let error = flow
            .error
            .filter(|e| *e != FlowError::SlackReconnect)
            .map(|e| {
                div()
                    .id("cloud-chat-slack-error")
                    .debug_selector(|| "cloud-chat-slack-error".into())
                    .text_color(t.danger)
                    .child(self.flow_error_text(e, Platform::Slack, cx))
            });

        v_flex()
            .id("cloud-chat-slack-pick")
            .debug_selector(|| "cloud-chat-slack-pick".into())
            .gap(px(10.))
            .min_w_0()
            .child(head)
            .children(reconnect)
            .child(
                div()
                    .id("cloud-chat-slack-search")
                    .debug_selector(|| "cloud-chat-slack-search".into())
                    .child(self.chat_inputs.channel_search.clone()),
            )
            .child(list)
            .child(notes)
            .child(who_row)
            .children(error)
            .child(footer)
            .into_any_element()
    }

    fn channel_row(
        &self,
        channel: &SlackChannel,
        flow: &AddFlow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().ui;
        let at = seat(channel);
        let free = matches!(at, Seat::Free(_));
        let picked = flow.channel.as_deref() == Some(channel.id.as_str());
        let id = channel.id.clone();
        let entity = self.chats.clone();
        let selector = format!("cloud-chat-slack-channel:{}", channel.name);
        let end: AnyElement = match at {
            _ if picked && free => Icon::new("check")
                .with_size(px(14.))
                .stroke(2.5)
                .color(t.accent_text)
                .into_any_element(),
            Seat::Free(Some(n)) => div()
                .child(tf("native.chatApps.people", &[("n", n.to_string().into())]))
                .into_any_element(),
            Seat::Free(None) => div().into_any_element(),
            Seat::Here => div()
                .child(tr("native.chatApps.alreadyHere"))
                .into_any_element(),
            Seat::Elsewhere => div()
                .child(tr("native.chatApps.otherProject"))
                .into_any_element(),
        };
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex_none()
            .h(px(ROW))
            .px(px(10.))
            .gap(px(8.))
            .items_center()
            .rounded(px(7.))
            .when(picked && free, |d| d.bg(theme::alpha(t.accent, 0.10)))
            .when(free, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |d| d.bg(t.hover))
                    .on_click(move |_, _, cx| entity.update(cx, |c, cx| c.select_channel(&id, cx)))
            })
            .when(!free, |d| d.opacity(0.55))
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .text_color(t.subtle)
                    .child(if channel.private {
                        Icon::new("lock-keyhole")
                            .with_size(px(12.))
                            .stroke(2.)
                            .into_any_element()
                    } else {
                        div().child("#").into_any_element()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(t.text)
                    .child(channel.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(ty.caption))
                    .text_color(t.subtle)
                    .child(end),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::workspace::cloud::chat_apps::Bound;
    use core::prelude::v1::test;

    fn channel(name: &str, bound: Option<(bool, &str)>) -> SlackChannel {
        SlackChannel {
            id: format!("C{}", name.to_uppercase()),
            name: name.into(),
            private: false,
            member: false,
            members: Some(8),
            bound: bound.map(|(here, state)| Bound {
                here,
                state: Some(state.into()),
                removed: false,
                conversation_id: None,
            }),
        }
    }

    #[test]
    fn a_channel_is_free_here_or_elsewhere() {
        assert_eq!(seat(&channel("kyoto", None)), Seat::Free(Some(8)));
        assert_eq!(seat(&channel("kyoto", Some((true, "active")))), Seat::Here);
        // Still knocking here: picking it lets it in.
        assert_eq!(
            seat(&channel("kyoto", Some((true, "asking")))),
            Seat::Free(Some(8))
        );
        assert_eq!(
            seat(&channel("kyoto", Some((false, "active")))),
            Seat::Elsewhere
        );
        // Removed from it in Slack: "Add again" picks it like a free one.
        let mut removed = channel("kyoto", Some((true, "active")));
        removed.bound.as_mut().unwrap().removed = true;
        assert_eq!(seat(&removed), Seat::Free(Some(8)));
        // Removed while another project has it: still that project's.
        let mut elsewhere = channel("kyoto", Some((false, "active")));
        elsewhere.bound.as_mut().unwrap().removed = true;
        assert_eq!(seat(&elsewhere), Seat::Elsewhere);
    }

    #[test]
    fn the_search_reads_names_with_or_without_the_hash() {
        let all = [channel("kyoto-trip", None), channel("general", None)];
        let names = |q| {
            matching(&all, q)
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(""), ["kyoto-trip", "general"]);
        assert_eq!(names("#KYO"), ["kyoto-trip"]);
        assert_eq!(names(" gen "), ["general"]);
        assert!(names("zzz").is_empty());
    }
}
