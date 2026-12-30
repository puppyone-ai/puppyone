//! Summary-first approvals. Only the full request scrolls. The decision
//! remains attached to the selected request, even when the queue changes.
mod summary;

use self::summary::Summary;
use super::super::elements::{ButtonTone, agent_button, detail_copy_button, detail_line_count};
use super::super::theme::AgentTheme;
use super::{DockEvent, DocksView};
use crate::agent::contract::dto::{Approval, RecordRef};
use crate::features::chat_session::domain::interactions::{
    negative_decision, offers_decision, reply_in_flight,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme::{self, visuals};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, ProductIcon, tooltip};
use gpui::{prelude::*, *};
use gpui_kit::base::{Button, h_flex, v_flex};
use gpui_kit::component::Sizable as _;

/// `approvalActionLabel(action)`.
fn action_label(action: RecordRef<'_>) -> String {
    let kind = action.text("type").unwrap_or("action");
    let name = action.text("name");
    let target = action.text("path").or_else(|| action.text("command"));
    [Some(name.unwrap_or(kind)), target]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(": ")
}

fn meta(text: String, a: AgentTheme) -> Div {
    let selector = format!("agent-approval-detail:{text}");
    div()
        .debug_selector(move || selector)
        .text_size(px(theme::ty().left.meta))
        .line_height(px(theme::ty().left.meta * 1.5))
        .text_color(a.text_muted)
        .whitespace_normal()
        .child(text)
}

/// Scope and policy are material even in the collapsed state.
fn scope(
    approval: &Approval,
    runtime: &str,
    a: AgentTheme,
    scroll: &ScrollHandle,
) -> Option<Stateful<Div>> {
    let mut rows = Vec::new();
    let mut target = |key, value: String| {
        let selector = format!("agent-approval-detail:{value}");
        rows.push(
            v_flex().child(meta(t(key).into(), a)).child(
                div()
                    .debug_selector(move || selector)
                    .font_family(theme::mono())
                    .text_size(px(theme::ty().right.code))
                    .whitespace_normal()
                    .child(value),
            ),
        );
    };
    if let Some(network) = &approval.network_approval_context {
        target(
            "agent.approval.networkTarget",
            format!("{}://{}", network.protocol, network.host),
        );
    }
    if let Some(root) = approval.grant_root.as_ref().filter(|g| !g.is_empty()) {
        target("agent.approval.writeScope", root.clone());
    }
    if approval.policy_change_requested {
        rows.push(meta(
            tf(
                "agent.approval.policyNote",
                &[("agent", Arg::Text(bidi_isolate(runtime)))],
            ),
            a,
        ));
    }
    if approval.command.as_deref().is_none_or(str::is_empty) {
        for action in &approval.command_actions {
            rows.push(meta(format!("• {}", action_label(action.view())), a));
        }
    }
    (!rows.is_empty()).then(|| {
        // Extremely long permission lists still leave the title and buttons in view.
        v_flex()
            .id("approval-scope")
            .debug_selector(|| "agent-approval-scope".into())
            .relative()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .gap(px(visuals::spacing().inline))
            .children(rows.into_iter().map(|row| row.flex_shrink_0()))
            .child(crate::ui::scrollbar::vertical(
                "approval-scope-scrollbar",
                scroll,
            ))
    })
}

impl DocksView {
    fn approval_header(
        &self,
        title: &str,
        resolving: bool,
        a: AgentTheme,
        cx: &Context<Self>,
    ) -> Div {
        let count = self.data.approvals.len();
        let index = self.approval_index;
        let nav = |id: &'static str, label: &'static str, icon: &'static str, target: usize| {
            Button::new(id)
                .debug_selector(move || id.into())
                .accessibility_label(label)
                .tooltip(tooltip(label))
                .size(px(24.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(visuals::corners().button))
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(a.row_hover))
                .child(Icon::new(icon).with_size(px(14.)).color(a.text_muted))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if !s.data.approval_resolving && target < s.data.approvals.len() {
                        s.select_approval(target);
                        cx.notify();
                    }
                }))
        };
        let status = if resolving {
            Some(t("agent.approval.resolving").to_string())
        } else if count > 1 {
            Some(format!("{} / {count}", index + 1))
        } else {
            None
        };
        let selector = format!("agent-approval-title:{title}");
        h_flex()
            .min_w_0()
            .gap(px(visuals::spacing().normal))
            .child(
                div()
                    .size(px(24.))
                    .flex_shrink_0()
                    .rounded(px(visuals::corners().button))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(a.blocking_icon_surface)
                    .child(
                        Icon::new("shield-alert")
                            .with_size(px(14.))
                            .stroke(1.7)
                            .color(a.blocking_icon),
                    ),
            )
            .child(
                div()
                    .id("approval-title")
                    .debug_selector(move || selector)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .tooltip(tooltip(title.to_string()))
                    .child(title.to_string()),
            )
            .when_some(status, |d, status| {
                let selector = format!("agent-approval-status:{status}");
                d.child(
                    h_flex()
                        .flex_shrink_0()
                        .text_size(px(theme::ty().left.meta))
                        .text_color(a.text_muted)
                        .child(div().debug_selector(move || selector).child(status))
                        .when(count > 1 && !self.data.approval_resolving, |d| {
                            d.child(nav(
                                "agent-approval-previous",
                                t("agent.approval.previous"),
                                "chevron-left",
                                (index + count - 1) % count,
                            ))
                            .child(nav(
                                "agent-approval-next",
                                t("agent.approval.next"),
                                "chevron-right",
                                (index + 1) % count,
                            ))
                        }),
                )
            })
    }

    fn approval_body(
        &self,
        summary: &Summary,
        body: &str,
        a: AgentTheme,
        cx: &Context<Self>,
    ) -> Div {
        let expanded = self.approval_expanded;
        let label = t(if expanded {
            "agent.approval.collapse"
        } else {
            "agent.approval.expand"
        });
        let count = tf(
            "agent.approval.lines",
            &[("count", Arg::Number(detail_line_count(body) as i64))],
        );
        let preview = body.trim_start().lines().next().unwrap_or_default();
        let toggle = Button::new("approval-toggle")
            .debug_selector(|| "agent-approval-toggle".into())
            .accessibility_label(label)
            .tooltip(tooltip(label))
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(visuals::spacing().normal))
            .h(px(34.))
            .px(px(visuals::spacing().content))
            .rounded(px(visuals::corners().field))
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(a.row_hover))
            .child(
                Icon::new(if summary.is_command {
                    "terminal"
                } else {
                    "file-text"
                })
                .with_size(px(14.))
                .color(a.text_muted),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .line_height(px(visuals::tools().detail_line))
                    .when(!expanded, |d| {
                        d.font_family(theme::mono())
                            .text_size(px(theme::ty().right.code))
                            .child(preview.to_string())
                    })
                    .when(expanded, |d| {
                        d.text_size(px(theme::ty().left.meta))
                            .text_color(a.text_muted)
                            .child(label)
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::ty().left.meta))
                    .text_color(a.text_muted)
                    .child(count),
            )
            .child(
                Icon::new(if expanded {
                    "chevron-up"
                } else {
                    "chevron-down"
                })
                .with_size(px(14.))
                .color(a.text_muted),
            )
            .on_click(cx.listener(|s, _, _, cx| {
                s.approval_expanded = !s.approval_expanded;
                s.approval_scroll = ScrollHandle::new();
                cx.notify();
            }));
        let bar = h_flex()
            .min_w_0()
            .flex_shrink_0()
            .child(toggle)
            .when(expanded, |d| {
                d.pr(px(visuals::spacing().control)).child(
                    detail_copy_button(
                        "approval-copy",
                        body.to_owned(),
                        "agent.toolStep.copyCommand",
                        false,
                        None,
                        &a,
                    )
                    .debug_selector(|| "agent-approval-copy".into()),
                )
            });
        v_flex()
            .min_w_0()
            .min_h(px(34.))
            .rounded(px(visuals::corners().field))
            .bg(a.code_surface)
            .child(bar)
            .when(expanded, |d| {
                let scroll = v_flex()
                    .id("approval-content")
                    .debug_selector(|| "agent-approval-content".into())
                    .relative()
                    .min_w_0()
                    .max_h(px(visuals::tools().detail_line * 8.))
                    .overflow_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.approval_scroll)
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(visuals::spacing().content))
                            .pb(px(visuals::spacing().normal))
                            .font_family(theme::mono())
                            .text_size(px(visuals::tools().detail_font))
                            .line_height(px(visuals::tools().detail_line))
                            .whitespace_normal()
                            .child(body.to_string()),
                    )
                    .children(summary.extra.iter().map(|s| {
                        meta(s.to_string(), a)
                            .flex_shrink_0()
                            .px(px(visuals::spacing().content))
                            .pb(px(visuals::spacing().normal))
                    }))
                    .child(crate::ui::scrollbar::both(
                        "agent-interaction-dock-scrollbar",
                        &self.approval_scroll,
                    ));
                d.child(scroll)
            })
    }

    fn approval_footer(
        &self,
        approval: &Approval,
        resolving: bool,
        a: AgentTheme,
        cx: &Context<Self>,
    ) -> Div {
        let resolve = |decision: &'static str| {
            let request_id = approval.request_id.clone();
            let turn_id = approval.turn_id.clone();
            cx.listener(move |s, _, _, cx| {
                let Some(current) = s.data.approvals.get(s.approval_index) else {
                    return;
                };
                if current.request_id != request_id
                    || current.turn_id != turn_id
                    || s.data.approval_resolving
                    || reply_in_flight(current.reply_status.as_deref())
                    || !offers_decision(current, decision)
                {
                    return;
                }
                cx.emit(DockEvent::Approve {
                    turn_id: turn_id.clone(),
                    request_id: request_id.clone(),
                    decision,
                });
            })
        };
        let mut footer = h_flex()
            .min_w_0()
            .justify_end()
            .flex_wrap()
            .gap(px(visuals::spacing().tight));
        if let Some(cwd) = approval.cwd.as_ref().filter(|v| !v.is_empty()) {
            let path = tf(
                "agent.approval.inPath",
                &[("path", Arg::Text(bidi_isolate(cwd)))],
            );
            footer = footer.child(
                h_flex()
                    .id("approval-directory")
                    .flex_1()
                    .min_w(px(96.))
                    .gap(px(visuals::spacing().inline))
                    .tooltip(tooltip(path))
                    .child(
                        Icon::product(ProductIcon::Folder)
                            .with_size(px(14.))
                            .color(a.text_muted),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::ty().left.meta))
                            .text_color(a.text_muted)
                            .child(bidi_isolate(cwd)),
                    ),
            );
        }
        let button = |id, key, tone, decision| {
            let selector = format!("agent-approval:{decision}");
            agent_button(id, t(key).into(), tone, resolving, &a)
                .debug_selector(move || selector)
                .on_click(resolve(decision))
        };
        // Wrap the path before splitting the decisions on narrow surfaces.
        let actions = h_flex()
            .max_w_full()
            .justify_end()
            .flex_wrap()
            .gap(px(visuals::spacing().tight))
            .when_some(negative_decision(approval), |d, decision| {
                d.child(button(
                    "approval-deny",
                    "agent.approval.deny",
                    ButtonTone::Quiet,
                    decision,
                ))
            })
            .when(offers_decision(approval, "acceptForSession"), |d| {
                d.child(button(
                    "approval-session",
                    "agent.approval.allowSession",
                    ButtonTone::Secondary,
                    "acceptForSession",
                ))
            })
            .when(offers_decision(approval, "accept"), |d| {
                d.child(button(
                    "approval-once",
                    "agent.approval.allowOnce",
                    ButtonTone::Primary,
                    "accept",
                ))
            });
        footer.child(actions)
    }

    pub(super) fn render_approval_dock(
        &self,
        approval: &Approval,
        cx: &Context<Self>,
    ) -> AnyElement {
        let a = AgentTheme::new(&cx.palette());
        let summary = Summary::new(approval);
        let resolving =
            self.data.approval_resolving || reply_in_flight(approval.reply_status.as_deref());
        let inset = px(24. + visuals::spacing().normal);
        let header = v_flex()
            .min_w_0()
            .child(self.approval_header(summary.title, resolving, a, cx))
            .when_some(summary.reason, |d, reason| {
                d.child(
                    meta(reason.to_string(), a)
                        .id("approval-reason")
                        .ml(inset)
                        .truncate()
                        .tooltip(tooltip(reason.to_string())),
                )
            })
            .when(self.data.can_approve_in_slack, |d| {
                d.child(
                    meta(t("native.chatApps.approveInSlackOrHere").into(), a)
                        .debug_selector(|| "agent-approval-slack-hint".into())
                        .ml(inset),
                )
            });
        self.dock_frame(&a, "agent-approval-dock")
            .max_h(px(360.))
            .gap(px(visuals::spacing().content))
            .child(header.flex_shrink_0())
            .children(scope(
                approval,
                &self.data.runtime_label,
                a,
                &self.approval_scope_scroll,
            ))
            .when_some(summary.body, |d, body| {
                d.child(self.approval_body(&summary, body, a, cx))
            })
            .child(
                self.approval_footer(approval, resolving, a, cx)
                    .flex_shrink_0(),
            )
            .into_any_element()
    }
}
