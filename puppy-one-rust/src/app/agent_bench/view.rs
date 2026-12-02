//! L1 composer-first launcher layout composition for the right sidebar:
//! hero composer card (`composer.rs`), delayed discovery feedback, local Agent
//! setup suggestions, recent sessions when history is permitted, and quiet
//! bottom utility actions (Terminal, History, Scan again).
use super::*;
use crate::features::desktop_agent::{
    AgentTheme, create_agent_chat_history_target, format_history_date,
};
use crate::localization::t as tr;
use crate::theme;
use crate::ui::agent_brand_mark::{AgentMark, monochrome_mark};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, Spinner, tooltip};
use crate::ui::resource_drag::ResourceDrag;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;

/// Horizontal gutter around the centered L1 launcher stage: the chat's.
const STAGE_GUTTER: f32 = crate::features::desktop_agent::CHAT_GUTTER;

/// The first screen's prompt column: the conversation column
/// ([`crate::features::desktop_agent::CHAT_COLUMN_MAX`]), so the composer
/// keeps its width once the conversation starts.
pub(crate) const HERO_COLUMN_MAX: f32 = crate::features::desktop_agent::CHAT_COLUMN_MAX;

/// Discovery feedback appears only after 200ms (`useDelayedDiscoveryFeedback`).
const FEEDBACK_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

impl AgentBenchLauncher {
    /// `availabilityMessage` while discovery runs: nothing for the first
    /// 200ms, then what it is doing. Never a failure or an empty result:
    /// background discovery is best-effort and manual refresh stays.
    pub(super) fn discovery_label(&self) -> Option<&'static str> {
        let shown = self.scanning
            && !self.hosted.is_open()
            && self
                .scan_started
                .is_some_and(|start| start.elapsed() >= FEEDBACK_DELAY);
        shown.then_some(if self.refreshing {
            "terminal.launcher.refreshing"
        } else {
            "terminal.launcher.detecting"
        })
    }

    /// `availabilityMessage`, the launcher's polite status: what discovery
    /// is doing once its feedback shows, then that it finished — unless it
    /// failed or found no Agent, which it never announces.
    pub(super) fn availability(&self) -> Option<&'static str> {
        use crate::platform::local_agent_setup::{ObservationFailure, ObservationStatus};
        if self.hosted.is_open() {
            return None;
        }
        if self.scanning {
            return self.discovery_label();
        }
        let failed = self.observations.iter().any(|o| {
            o.status == ObservationStatus::Failed
                || o.failure == Some(ObservationFailure::EnvironmentUnavailable)
        });
        let found = self.installations.iter().any(|i| !i.bundled());
        (!failed && found).then_some("terminal.launcher.detectionComplete")
    }

    /// `onReturnToLauncher`: when a setup dialog closes, return keyboard focus
    /// to the launcher's hero composer (when an Agent is usable) or else its
    /// non-tab-stop heading.
    pub(super) fn return_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slot = self
            .setup_slot
            .filter(|slot| self.pages.contains_key(slot))
            .or_else(|| self.pages.keys().min().copied());
        let Some(slot) = slot else {
            return;
        };
        let can_chat = self
            .workbench
            .upgrade()
            .is_none_or(|w| w.read(cx).can_create(ItemKind::Chat));
        let target = if can_chat && self.active_installation().is_some() {
            self.pages
                .get(&slot)
                .and_then(|p| p.input.as_ref().map(|i| i.focus_handle(cx)))
        } else {
            None
        }
        .or_else(|| self.pages.get(&slot).map(|p| p.heading_focus.clone()));
        if let Some(target) = target {
            target.focus(window, cx);
        }
    }

    /// The launcher's setup section, narrowed to this launcher's surface and
    /// the detected Agents.
    fn setup_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::features::local_agents::SetupSection>> {
        use crate::features::local_agents::{Presentation, SetupSection};
        use crate::platform::local_agent_setup::Surface;
        let surface = if self.chat_mode {
            Surface::Chat
        } else {
            Surface::Terminal
        };
        if self.setup.is_none() {
            let preferences = self.preferences.clone()?;
            let owner = self.owner.clone();
            let host = cx.weak_entity();
            let section = cx.new(|cx| {
                SetupSection::new(Presentation::Launcher, surface, preferences, owner, cx)
                    .on_return(move |window, cx| {
                        let _ = host.update(cx, |l, cx| l.return_focus(window, cx));
                    })
            });
            cx.observe(&section, |_, _, cx| cx.notify()).detach();
            self.setup = Some(section);
        }
        let section = self.setup.clone()?;
        let observations = if self.scanning {
            vec![]
        } else {
            self.observations.clone()
        };
        section.update(cx, |s, cx| {
            s.set_surface(surface, cx);
            s.set_observations(observations, cx);
        });
        section.update(cx, |s, cx| s.visible(cx)).then_some(section)
    }

    /// Quiet bottom utility action button (`Terminal`, `History`).
    fn footer_button(
        id: ElementId,
        selector: &'static str,
        icon: &'static str,
        label: &'static str,
        disabled: bool,
        cx: &App,
    ) -> gpui_kit::base::Button {
        let t = cx.palette();
        let a = AgentTheme::new(&t);
        gpui_kit::base::Button::new(id)
            .accessibility_label(label)
            .debug_selector(move || selector.into())
            .h(px(26.))
            .px(px(7.))
            .gap(px(6.))
            .rounded(px(7.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(t.subtle)
            .disabled(disabled)
            .when(disabled, |b| b.opacity(0.45))
            .when(!disabled, |b| {
                b.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(t.hover).text_color(a.text_muted))
            })
            .child(
                Icon::new(icon)
                    .with_size(px(13.))
                    .stroke(1.75)
                    .color(theme::alpha(t.subtle, 0.85)),
            )
            .child(label)
    }

    /// Recent sessions list shown beneath the hero composer when history is
    /// permitted and cached sessions exist (Files view right sidebar).
    fn render_recent_sessions(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        recent: &[crate::agent::contract::dto::SessionMetadata],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if recent.is_empty() {
            return None;
        }
        let key_id = slot.element_key();
        let t = cx.palette();
        let a = AgentTheme::new(&t);
        let row_hover_ink = theme::mix(a.text, a.text_muted, 0.55);
        let mut list = v_flex().w_full().gap(px(1.));
        for (index, session) in recent.iter().enumerate() {
            let icon_key = session
                .runtime
                .as_ref()
                .and_then(|r| r.icon_key.as_deref())
                .or(session.runtime_id.as_deref())
                .unwrap_or("");
            let mark = AgentMark::from_icon_key(icon_key);
            let title = if session.title.trim().is_empty() {
                tr("agent.header.newChat").to_string()
            } else {
                session.title.clone()
            };
            let updated = (session.updated_at_known != Some(false))
                .then_some(session.updated_at.as_str())
                .filter(|at| !at.is_empty())
                .and_then(crate::clock::date_parse)
                .map(format_history_date)
                .unwrap_or_default();
            let target = create_agent_chat_history_target(session);
            list = list.child(
                h_flex()
                    .id(("launcher-recent", key_id * 8 + index as u64))
                    .debug_selector(move || format!("launcher-recent-{index}"))
                    .h(px(30.))
                    .w_full()
                    .px(px(6.))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .text_size(px(12.5))
                    .text_color(a.text_muted)
                    .cursor(theme::navigation_cursor())
                    .hover(move |s| s.bg(t.hover).text_color(row_hover_ink))
                    .children(mark.map(|runtime| {
                        monochrome_mark(runtime, t.dark, 13., a.text_subtle, t.canvas)
                    }))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .when(!updated.is_empty(), |r| {
                        r.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(theme::alpha(a.text_subtle, 0.78))
                                .child(updated),
                        )
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        let Some(workbench) = s.workbench.upgrade() else {
                            return;
                        };
                        let Some(target_tab) = tab.or_else(|| {
                            workbench.update(cx, |wb, cx| wb.new_launcher_tab(group, cx))
                        }) else {
                            return;
                        };
                        if s.hosted.is_open() {
                            s.open_hosted_history_target(group, target_tab, target.clone(), w, cx);
                        } else {
                            s.restore_history_target(group, target_tab, target.clone(), w, cx);
                        }
                    })),
            );
        }
        Some(
            v_flex()
                .w_full()
                .mt(px(24.))
                .gap(px(4.))
                .child(
                    h_flex()
                        .w_full()
                        .px(px(4.))
                        .pb(px(2.))
                        .items_center()
                        .justify_between()
                        .text_size(px(11.5))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::alpha(a.text_subtle, 0.88))
                                .child(tr("native.launcher.recent")),
                        )
                        .child(
                            div()
                                .id(("launcher-recent-all", key_id))
                                .debug_selector(|| "launcher-history".into())
                                .text_color(a.text_subtle)
                                .cursor(theme::clickable_cursor())
                                .hover(move |s| s.text_color(a.text_muted))
                                .on_click(
                                    cx.listener(move |s, _, w, cx| {
                                        s.open_history(group, tab, w, cx)
                                    }),
                                )
                                .child(tr("native.launcher.allHistory")),
                        ),
                )
                .child(list)
                .into_any_element(),
        )
    }

    /// Quiet bottom utility dock aligned to the stage column: Terminal & History
    /// on the left, subtle icon-only Scan again refresh button on the right.
    #[allow(clippy::too_many_arguments)]
    fn render_footer(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        stage_width: f32,
        cloud: bool,
        terminals: bool,
        has_recent: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if cloud && has_recent {
            return None;
        }
        let key_id = slot.element_key();
        let t = cx.palette();
        let a = AgentTheme::new(&t);
        let history_btn = (!has_recent).then(|| {
            Self::footer_button(
                ElementId::NamedInteger("launcher-history".into(), key_id),
                "launcher-history",
                "history",
                tr("agent.history.title"),
                false,
                cx,
            )
            .on_click(cx.listener(move |s, _, w, cx| s.open_history(group, tab, w, cx)))
        });

        let left = h_flex()
            .items_center()
            .gap(px(2.))
            .when(!cloud, |f| {
                f.child(
                    Self::footer_button(
                        ElementId::NamedInteger("open-shell".into(), key_id),
                        "launcher-shell",
                        "square-terminal",
                        tr("terminal.title"),
                        !terminals,
                        cx,
                    )
                    .on_click(cx.listener(move |s, _, w, cx| s.launch(group, tab, None, w, cx))),
                )
            })
            .children(history_btn);

        let scan_btn = (!cloud).then(|| {
            let disabled = self.scanning;
            gpui_kit::base::Button::new(ElementId::NamedInteger("launcher-scan".into(), key_id))
                .accessibility_label(tr("terminal.launcher.scanAgain"))
                .debug_selector(|| "launcher-scan".into())
                .size(px(26.))
                .rounded(px(7.))
                .disabled(disabled)
                .when(disabled, |b| b.opacity(0.45))
                .when(!disabled, |b| {
                    b.cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(t.hover).text_color(a.text_muted))
                })
                .tooltip(tooltip(tr("terminal.launcher.scanAgain")))
                .child(
                    Icon::new("refresh-cw")
                        .with_size(px(12.5))
                        .stroke(1.75)
                        .color(theme::alpha(t.subtle, 0.82)),
                )
                .on_click(cx.listener(|s, _, _, cx| s.rescan(cx)))
        });

        let _ = stage_width;
        Some(
            div()
                .flex_shrink_0()
                .w_full()
                .pb(px(10.))
                .flex()
                .justify_center()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .max_w(px(crate::features::desktop_agent::CHAT_COLUMN_MAX))
                        .items_center()
                        .justify_between()
                        .pt(px(8.))
                        .border_t_1()
                        .border_color(theme::alpha(t.divider, 0.55))
                        .child(left)
                        .children(scan_btn),
                )
                .into_any_element(),
        )
    }

    /// The launcher tab `context.tab`: its History browser when open, else
    /// the L1 composer-first launcher.
    pub(super) fn render_launcher(
        &mut self,
        context: LauncherContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(history) = context.tab.and_then(|tab| self.render_history(tab)) {
            return history;
        }
        self.launcher(context, window, cx).into_any_element()
    }

    fn launcher(
        &mut self,
        context: LauncherContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let LauncherContext {
            group, tab, width, ..
        } = context;
        self.keep_chat_ready(context.root.clone(), context.can_chat, window, cx);
        let slot = LauncherSlot::of(group, tab);
        let key_id = slot.element_key();
        let t = cx.palette();
        let m = theme::ty();
        let cloud = self.hosted.is_open();
        let visible = self.visible_installations();
        let active = self.active_installation();
        let (chats, terminals) = (context.can_chat, context.can_terminal);

        let hero_card = self.render_hero_composer(
            slot,
            group,
            tab,
            active.as_ref(),
            &visible,
            chats,
            terminals,
            cloud,
            window,
            cx,
        );

        // Discovery feedback (200ms delayed, outside the Agent list).
        let scanning = self.scanning && !cloud;
        let feedback = self.discovery_label();
        if scanning && feedback.is_none() {
            let wake = self.wake.clone();
            wake.after(FEEDBACK_DELAY);
        }
        let discovery_row = feedback.map(|label| {
            h_flex()
                .debug_selector(|| "launcher-discovery".into())
                .w_full()
                .justify_center()
                .gap(px(7.))
                .py(px(2.))
                .text_size(px(m.right.caption))
                .line_height(px(m.right.meta_line_height))
                .text_color(t.subtle)
                .child(Spinner::new(
                    ElementId::NamedInteger("launcher-scanning".into(), key_id),
                    t.border,
                    t.subtle,
                ))
                .child(tr(label))
        });

        // Optional local agent setup suggestion section.
        let setup_view = (!cloud)
            .then(|| self.setup_section(cx))
            .flatten()
            .map(|setup| {
                div()
                    .debug_selector(|| "launcher-setup".into())
                    .w_full()
                    .capture_any_mouse_down(
                        cx.listener(move |s, _, _, _| s.setup_slot = Some(slot)),
                    )
                    .capture_key_down(cx.listener(move |s, _, _, _| s.setup_slot = Some(slot)))
                    .child(setup)
            });

        // Launch refusal / failure error banner.
        let error_row = self.launch_error(slot).map(|message| {
            h_flex()
                .debug_selector(|| "launcher-error".into())
                .w_full()
                .min_w_0()
                .items_start()
                .gap(px(6.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(theme::alpha(t.danger, 0.08))
                .text_color(t.danger)
                .text_size(px(m.right.caption))
                .line_height(px(m.right.caption_line_height))
                .child(
                    div().mt(px(1.)).flex_shrink_0().child(
                        Icon::new("circle-alert")
                            .with_size(px(13.))
                            .stroke(1.7)
                            .color(t.danger),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .child(message.to_owned()),
                )
        });

        // Where the chat works: this computer, and a folder only if picked.
        let place_row = self.place_row(
            slot,
            group,
            tab,
            context.root.as_deref(),
            context.global,
            cx,
        );
        let a = AgentTheme::new(&t);
        // "Switch to terminal": the chosen Agent's own CLI in a terminal tab
        // instead of a chat, for a local Agent that has one.
        let terminal_switch: Option<AnyElement> = active
            .as_ref()
            .filter(|i| !cloud && terminals && !i.bundled())
            .cloned()
            .map(|target| {
                let (rest, hover) = (a.text_subtle, a.text);
                h_flex()
                    .flex_shrink_0()
                    .child(
                        gpui_kit::base::Button::new(("launcher-switch-terminal", key_id))
                            .debug_selector(|| "launcher-switch-terminal".into())
                            .accessibility_label(tr("puppytwo.launcher.switchToTerminal"))
                            .h(px(24.))
                            .px(px(6.))
                            .gap(px(6.))
                            .rounded(px(theme::metric::CONTROL_RADIUS))
                            .text_size(px(m.ui.caption))
                            .line_height(px(m.right.caption_line_height))
                            .text_color(rest)
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.text_color(hover))
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.set_picker_open(slot, false, cx);
                                s.chat_mode = false;
                                s.launch(group, tab, Some(target.clone()), window, cx);
                            }))
                            .child(
                                Icon::new("square-terminal")
                                    .with_size(px(13.))
                                    .stroke(1.75)
                                    .color(rest),
                            )
                            .child(tr("puppytwo.launcher.switchToTerminal")),
                    )
                    .into_any_element()
            });
        // Place on the left, the terminal switch on the right; a narrow pane
        // wraps the switch onto its own line.
        let controls_row = (place_row.is_some() || terminal_switch.is_some()).then(|| {
            h_flex()
                .w_full()
                .min_w_0()
                .mt(px(8.))
                .flex_wrap()
                .justify_between()
                .items_center()
                .gap_x(px(8.))
                .children(place_row)
                .children(terminal_switch)
        });
        let stage_width = (width - 2. * STAGE_GUTTER).clamp(0., HERO_COLUMN_MAX);
        // Agent view (`context.global == true`) lists threads in the left Agent
        // sidebar and keeps a minimal stage; Files view keeps the recent-chats
        // list and bottom Terminal / History / Scan dock inside the right sidebar.
        let (recent_section, footer) = if context.global {
            (None, None)
        } else {
            let recent = self.recent_sessions(cx);
            let has_recent = !recent.is_empty();
            (
                self.render_recent_sessions(slot, group, tab, &recent, cx),
                self.render_footer(
                    slot,
                    group,
                    tab,
                    stage_width,
                    cloud,
                    terminals,
                    has_recent,
                    cx,
                ),
            )
        };

        // Polite screen-reader availability region (visually silent).
        let availability = div()
            .id(("launcher-availability", key_id))
            .role(Role::Status)
            .when_some(self.availability(), |d, message| d.aria_label(tr(message)))
            .test_support()
            .absolute()
            .size(px(1.))
            .overflow_hidden();

        // The page's title above the prompt asks what to start and says
        // where the Agent works: on this computer or in the cloud. It is
        // also where focus returns when no Agent can take the prompt.
        let title = tr(if cloud {
            "puppytwo.launcher.titleCloud"
        } else {
            "puppytwo.launcher.titleLocal"
        });
        let heading_focus = self.heading_focus(slot, cx);
        // The type table's title, one step down on a narrow stage.
        let heading_size = if stage_width >= 440. {
            theme::ty().ui.title
        } else {
            theme::ty().ui.body_large
        };
        let heading = div()
            .id(("launcher-heading", key_id))
            .debug_selector(|| "launcher-heading".into())
            .test_support()
            .track_focus(&heading_focus)
            .role(Role::Heading)
            .aria_label(title)
            .w_full()
            .min_w_0()
            .px(px(2.))
            .mb(px(14.))
            .text_size(px(heading_size))
            .line_height(px((heading_size * 1.4).round()))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::mix(a.text, a.text_muted, 0.28))
            .truncate()
            .child(title);

        // Quiet drop/attachment status notice (e.g. cross-workspace refusal).
        let notice_row = self.notice(slot).map(|message| {
            let selector = format!("launcher-notice:{message}");
            h_flex()
                .id(("launcher-notice", key_id))
                .role(Role::Status)
                .aria_label(message.to_owned())
                .debug_selector(move || selector)
                .test_support()
                .w_full()
                .min_w_0()
                .px(px(4.))
                .text_size(px(m.right.caption))
                .line_height(px(m.right.caption_line_height))
                .text_color(a.text_subtle)
                .whitespace_normal()
                .child(message.to_owned())
        });

        let scroll = self.page_scroll(slot, cx);
        div()
            .id(("launcher", key_id))
            .debug_selector(|| "launcher-page".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .bg(t.agent())
            .text_color(t.terminal_fg)
            .on_drop(cx.listener(move |s, drag: &ResourceDrag, w, cx| {
                s.drop_resources(slot, group, tab, drag, w, cx);
            }))
            .on_drop(cx.listener(move |s, paths: &ExternalPaths, w, cx| {
                s.add_external_paths(slot, group, tab, paths.paths().to_vec(), w, cx);
            }))
            .child(
                v_flex()
                    .min_h_full()
                    .w_full()
                    .child(
                        v_flex()
                            .flex_1()
                            .w_full()
                            .px(px(STAGE_GUTTER))
                            .items_center()
                            // The prompt sits at the page's vertical centre:
                            // two equal halves around it. Notices and setup
                            // hang in the lower half, so they never move it.
                            .child(div().flex_1().min_h(px(STAGE_GUTTER)))
                            .child(
                                v_flex()
                                    .debug_selector(|| "launcher-stage".into())
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .max_w(px(HERO_COLUMN_MAX))
                                    .child(heading)
                                    .child(hero_card)
                                    .child(availability),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_h(px(STAGE_GUTTER))
                                    .w_full()
                                    .min_w_0()
                                    .max_w(px(HERO_COLUMN_MAX))
                                    .children(controls_row)
                                    .children(notice_row.map(|n| div().mt(px(8.)).child(n)))
                                    .children(error_row.map(|e| div().mt(px(10.)).child(e)))
                                    .children(discovery_row.map(|d| div().mt(px(10.)).child(d)))
                                    .children(setup_view.map(|s| div().mt(px(12.)).child(s)))
                                    .children(recent_section)
                                    .when_some(footer, |d, footer| {
                                        d.child(div().flex_1().min_h(px(12.))).child(footer)
                                    }),
                            ),
                    ),
            )
            .child(crate::ui::scrollbar::vertical(
                ("launcher-scrollbar", key_id),
                &scroll,
            ))
    }
}
