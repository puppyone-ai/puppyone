//! L1 composer-first launcher layout composition for the right sidebar:
//! hero composer card (`composer.rs`), delayed discovery feedback, local Agent
//! setup suggestions, recent sessions when history is permitted, and quiet
//! bottom utility actions (Terminal, History, Scan again).
use super::*;
use crate::features::chat_session::{
    AgentTheme, create_agent_chat_history_target, format_history_date,
};
use crate::features::local_agents::Offer;
use crate::localization::{Arg, t as tr, tf};
use crate::theme;
use crate::theme::visuals;
use crate::ui::agent_brand_mark::{AgentMark, monochrome_mark};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use crate::ui::resource_drag::ResourceDrag;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;

/// Default column width shared with the official chat template.
#[cfg(test)]
pub(crate) const HERO_COLUMN_MAX: f32 = crate::features::chat_session::CHAT_COLUMN_MAX;

/// Discovery feedback appears only after 200ms (`useDelayedDiscoveryFeedback`).
const FEEDBACK_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

/// Place the PNG on the composer's centre line. The speech overlay must never
/// participate in the width calculation or displace either the picture or input.
fn portrait_greeting(
    image: Arc<RenderImage>,
    label: &po_ui_templates::surface::Node,
    width: f32,
    height: f32,
    focus: &FocusHandle,
    key: u64,
) -> AnyElement {
    let side = (height * 0.46)
        .clamp(170., 420.)
        .min((width * 0.66).max(100.))
        .floor();
    let offset = (side * 0.209).ceil() + 30.;
    let room = (width * 0.5 - offset).floor();
    let stacked = room < 157. || label.value.chars().count() as f32 * 15. + 34. > room;
    let max_font = f32::from(label.paint.font_px().unwrap_or(24)).clamp(15., 32.);
    let font = if stacked {
        18.
    } else {
        ((room - 34.) / (label.value.chars().count().max(1) as f32))
            .floor()
            .clamp(15., max_font)
    };
    let color = label.paint.background.map(gpui::rgba);
    let bubble = label
        .paint
        .apply(div(), true)
        .text_size(px(font))
        .when(stacked || label.paint.line_px().is_none(), |b| {
            b.line_height(px(font + 10.))
        })
        .when(stacked, |b| {
            b.py(px(visuals::spacing().field))
                .pl(px(visuals::components().launcher.inset))
                .pr(px(visuals::spacing().content))
                .rounded(px(visuals::corners().hero))
        })
        .when(!stacked && !label.paint.has_padding(), |b| {
            b.py(px(visuals::components().launcher.inset))
                .pl(px(visuals::spacing().nested))
                .pr(px(visuals::spacing().section))
        })
        .when(!stacked && label.paint.radius_px().is_none(), |b| {
            b.rounded(px(visuals::corners().portrait))
        })
        .child(label.value.clone());
    let speech = div()
        .relative()
        .max_w_full()
        .text_center()
        .child(bubble)
        .when_some(color, |s, bg| {
            s.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let at = |x: f32, y: f32| {
                            point(bounds.origin.x + px(x), bounds.origin.y + px(y))
                        };
                        let mut path = PathBuilder::fill();
                        if stacked {
                            path.move_to(at(0., 0.));
                            path.cubic_bezier_to(at(15., 16.), at(9., 3.), at(14., 12.));
                            path.cubic_bezier_to(at(24., 0.), at(15., 9.), at(17., 3.));
                        } else {
                            path.move_to(at(26., 0.));
                            path.cubic_bezier_to(at(0., 23.), at(22., 12.), at(12., 19.));
                            path.cubic_bezier_to(at(38., 14.), at(14., 24.), at(27., 21.));
                            path.line_to(at(38., 0.));
                        }
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, bg);
                        }
                    },
                )
                .absolute()
                .when(stacked, |c| {
                    c.left(relative(0.45))
                        .bottom(px(-12.))
                        .w(px(24.))
                        .h(px(16.))
                })
                .when(!stacked, |c| {
                    c.left(px(-20.)).bottom(px(9.)).w(px(38.)).h(px(24.))
                }),
            )
        });
    let position = div()
        .absolute()
        .when(stacked, |s| {
            s.top_0().left_0().right_0().flex().justify_center()
        })
        .when(!stacked, |s| {
            s.left(relative(0.5))
                .ml(px(offset))
                .bottom(px(side * 0.5 - 10.))
        })
        .child(speech);
    div()
        .id(("launcher-heading", key))
        .debug_selector(|| "launcher-heading".into())
        .test_support()
        .track_focus(focus)
        .role(Role::Heading)
        .aria_label(label.value.clone())
        .relative()
        .w_full()
        .h(px(side + if stacked { 69. } else { 0. }))
        .flex_shrink_0()
        .flex()
        .items_end()
        .justify_center()
        .child(
            img(image)
                .size(px(side))
                .flex_shrink_0()
                .object_fit(ObjectFit::Contain),
        )
        .child(position)
        .into_any_element()
}

impl AgentBenchLauncher {
    /// `availabilityMessage` while discovery runs: nothing for the first
    /// 200ms, then what it is doing. Never a failure or an empty result:
    /// background discovery is best-effort and manual refresh stays.
    pub(super) fn discovery_label(&self) -> Option<&'static str> {
        let shown = self.scanning
            && !self.is_cloud_target()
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
        if self.is_cloud_target() {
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

    /// Reuse the same installation offers for the menu and first-chat shortcuts.
    fn sync_setup(&mut self, cx: &mut Context<Self>) -> Vec<Offer> {
        use crate::features::local_agents::{Presentation, SetupSection};
        use crate::platform::local_agent_setup::Surface;
        let surface = if self.chat_mode {
            Surface::Chat
        } else {
            Surface::Terminal
        };
        if self.setup.is_none() {
            let Some(preferences) = self.preferences.clone() else {
                return Vec::new();
            };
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
        let Some(section) = self.setup.clone() else {
            return Vec::new();
        };
        let observations = if self.scanning {
            vec![]
        } else {
            self.observations.clone()
        };
        section.update(cx, |s, cx| {
            s.set_surface(surface, cx);
            s.set_observations(observations, cx);
            // Reads the companion apps once, so the rail is ready when the
            // menu opens.
            s.offers(cx)
        })
    }

    /// Show shortcuts only until the first local chat. Selecting one previews
    /// the same install card as the menu and leaves the selected Agent alone.
    fn first_chat_setup(
        &self,
        slot: LauncherSlot,
        offers: Vec<Offer>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let mut suggestions = offers
            .into_iter()
            .filter(|o| o.operation.is_none())
            .peekable();
        suggestions.peek()?;
        let sessions = self.sessions.as_ref()?.upgrade()?;
        if !sessions.read(cx).first_local_chat() {
            return None;
        }
        let t = cx.palette();
        let ink = t.ink_tertiary();
        let buttons = suggestions.map(|offer| {
            let id = offer.setup_id;
            let label: SharedString = tf(
                "puppytwo.picker.installTitle",
                &[("agent", Arg::Text(offer.display_name.to_owned()))],
            )
            .into();
            let mark = AgentMark::from_icon_key(id);
            gpui_kit::base::Button::new((id, slot.element_key()))
                .debug_selector(move || format!("launcher-first-setup-{id}"))
                .accessibility_label(label.clone())
                .h(px(26.))
                .px(px(visuals::spacing().control))
                .gap(px(visuals::spacing().inline))
                .rounded(px(visuals::corners().field))
                .text_size(px(visuals::labels().meta))
                .text_color(ink)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .when_some(mark, |button, runtime| {
                    button.child(monochrome_mark(runtime, t.dark, 14., ink, t.canvas))
                })
                .child(label)
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.set_picker_open(slot, true, cx);
                    s.page_mut(slot, cx).install_preview = Some(id);
                    cx.notify();
                }))
        });
        Some(
            h_flex()
                .mt(px(visuals::spacing().normal))
                .w_full()
                .flex_wrap()
                .justify_center()
                .gap(px(visuals::spacing().inline))
                .children(buttons)
                .into_any_element(),
        )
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
            .px(px(visuals::spacing().control))
            .gap(px(visuals::spacing().inline))
            .rounded(px(visuals::corners().field))
            .text_size(px(visuals::labels().meta))
            .line_height(px(visuals::lines().dense))
            .text_color(t.ink_tertiary())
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
                    .color(t.ink_tertiary()),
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
        let mut list = v_flex().w_full().gap(px(visuals::spacing().stroke));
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
                    .px(px(visuals::spacing().inline))
                    .gap(px(visuals::spacing().normal))
                    .rounded(px(visuals::corners().card))
                    .text_size(px(visuals::labels().tag))
                    .text_color(a.text_muted)
                    .cursor(theme::navigation_cursor())
                    .hover(move |s| s.bg(t.hover).text_color(row_hover_ink))
                    .children(mark.map(|runtime| {
                        monochrome_mark(runtime, t.dark, 13., a.text_meta, t.canvas)
                    }))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .when(!updated.is_empty(), |r| {
                        r.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(visuals::labels().small))
                                .text_color(a.text_meta)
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
                        if s.is_slot_cloud(slot, None) {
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
                .mt(px(visuals::spacing().outer))
                .gap(px(visuals::spacing().tight))
                .child(
                    h_flex()
                        .w_full()
                        .px(px(visuals::spacing().tight))
                        .pb(px(visuals::spacing().micro))
                        .items_center()
                        .justify_between()
                        .text_size(px(visuals::labels().note))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(a.text_meta)
                                .child(tr("native.launcher.recent")),
                        )
                        .child(
                            div()
                                .id(("launcher-recent-all", key_id))
                                .debug_selector(|| "launcher-history".into())
                                .text_color(a.text_meta)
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
            .gap(px(visuals::spacing().micro))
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
                .rounded(px(visuals::corners().field))
                .disabled(disabled)
                .when(disabled, |b| b.opacity(0.45))
                .when(!disabled, |b| {
                    b.cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(t.hover).text_color(a.text_muted))
                })
                .child(
                    Icon::new("refresh-cw")
                        .with_size(px(12.5))
                        .stroke(1.75)
                        .color(t.ink_tertiary()),
                )
                .on_click(cx.listener(|s, _, _, cx| s.rescan(cx)))
        });

        Some(
            div()
                .flex_shrink_0()
                .w_full()
                .pb(px(visuals::spacing().content))
                .flex()
                .justify_center()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .max_w(px(stage_width))
                        .items_center()
                        .justify_between()
                        .pt(px(visuals::spacing().normal))
                        .border_t_1()
                        .border_color(theme::alpha(t.divider, 0.55))
                        .child(left)
                        .children(scan_btn),
                )
                .into_any_element(),
        )
    }

    /// Quiet bottom-right action (`>_ Switch to terminal`) for an unstarted
    /// local ADE View launcher page.
    fn render_terminal_switch(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        cloud: bool,
        terminals: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if cloud || !terminals {
            return None;
        }
        let key_id = slot.element_key();
        let t = cx.palette();
        let a = AgentTheme::new(&t);
        let m = theme::ty();
        let (rest, hover) = (a.text_muted, a.text);
        let hover_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.7)
        } else {
            t.hover
        };
        let group_name = SharedString::from(format!("launcher-switch-terminal-{key_id}"));
        Some(
            div()
                .absolute()
                .right(px(14.))
                .bottom(px(12.))
                .child(
                    gpui_kit::base::Button::new(("launcher-switch-terminal", key_id))
                        .debug_selector(|| "launcher-switch-terminal".into())
                        .accessibility_label(tr("puppytwo.launcher.switchToTerminal"))
                        .group(group_name.clone())
                        .flex_shrink_0()
                        .h(px(28.))
                        .px(px(visuals::spacing().field))
                        .gap(px(visuals::spacing().inline))
                        .rounded(px(theme::metric::SIDEBAR_ROW_RADIUS))
                        .text_size(px(m.left.content))
                        .line_height(px(m.left.line_height))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rest)
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(hover_bg).text_color(hover))
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.set_picker_open(slot, false, cx);
                            s.launch(group, tab, None, window, cx);
                        }))
                        .child(
                            Icon::new("terminal")
                                .with_size(px(15.))
                                .stroke(1.8)
                                .color(rest)
                                .group_hover_color(group_name, hover),
                        )
                        .child(tr("puppytwo.launcher.switchToTerminal")),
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
        if let Some(history) = context
            .tab
            .and_then(|tab| self.render_history(tab, &context.skin, cx))
        {
            return history;
        }
        self.launcher(context, window, cx).into_any_element()
    }

    fn launcher(
        &mut self,
        context: LauncherContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let LauncherContext {
            group, tab, width, ..
        } = context;
        let slot = LauncherSlot::of(group, tab);
        let key_id = slot.element_key();
        let t = cx.palette();
        let m = theme::ty();
        let cloud_project = self.slot_cloud_project(slot, context.root.as_deref());
        let cloud = cloud_project.is_some();
        let remote = self.is_remote_slot(slot, context.root.as_deref());
        let (visible, active) = if remote {
            (Vec::new(), None)
        } else if let Some(project_id) = cloud_project.as_deref() {
            let store = crate::features::cloud::global_computer_agents(cx);
            let store_read = store.read(cx);
            let visible =
                crate::features::cloud::cloud_visible_installations(store_read, project_id);
            let active = Some(crate::features::cloud::cloud_active_installation(
                store_read, project_id,
            ));
            (visible, active)
        } else {
            let visible = self.visible_installations();
            let active =
                self.selection
                    .resolve_active(&visible, &self.hidden_agents, self.scanning, false);
            (visible, active)
        };
        let (chats, terminals) = (context.can_chat, context.can_terminal && !remote);

        let hero_card = self.render_hero_composer(
            &context.skin,
            slot,
            group,
            tab,
            active.as_ref(),
            &visible,
            chats,
            terminals,
            cloud_project.as_deref(),
            context.root.as_deref().filter(|_| context.ade_view),
            window,
            cx,
        );

        // Discovery feedback (200ms delayed) renders inside the composer's
        // model selector (`composer.rs`) rather than below the card.
        if self.scanning && !cloud && !remote && self.discovery_label().is_none() {
            self.wake.after(FEEDBACK_DELAY);
        }

        let first_setup = if !cloud && !remote {
            let offers = self.sync_setup(cx);
            if context.ade_view
                && chats
                && self.chat_mode
                && context.skin.regions.launcher.is_none()
            {
                self.first_chat_setup(slot, offers, cx)
            } else {
                None
            }
        } else {
            None
        };

        // Launch refusal / failure error banner.
        let error_row = self.launch_error(slot).map(|message| {
            h_flex()
                .debug_selector(|| "launcher-error".into())
                .w_full()
                .min_w_0()
                .items_start()
                .gap(px(visuals::spacing().inline))
                .px(px(visuals::spacing().content))
                .py(px(visuals::spacing().control))
                .rounded(px(visuals::corners().card))
                .bg(theme::alpha(t.danger, 0.08))
                .text_color(t.danger)
                .text_size(px(m.right.caption))
                .line_height(px(m.right.caption_line_height))
                .child(
                    div()
                        .mt(px(visuals::spacing().stroke))
                        .flex_shrink_0()
                        .child(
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

        let a = AgentTheme::new(&t);
        let stage_width = (width - 2. * context.skin.gutter()).clamp(0., context.skin.width());
        // Agent view (`context.ade_view == true`) lists threads/channels in the
        // left Agent sidebar and keeps a minimal stage; Files view keeps the
        // recent-chats list and bottom Terminal / History / Scan dock inside
        // the right sidebar.
        let (recent_section, footer) = if remote || context.global || context.ade_view {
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

        // Every launcher leads with its centered display headline above the
        // composer (and above the ADE View's place tray); it also serves as
        // the screen-reader heading and non-tab-stop focus target.
        let heading_focus = self.heading_focus(slot, cx);
        // The type table's title at every width: a narrow stage truncates
        // it, never shrinks it.
        let heading_size = m.ui.display;
        let heading_line = (heading_size * 1.25).round();
        let place_parts = self.place_trigger_and_menu(slot, &context, cx);
        let place_mode = place_parts.is_some();
        let heading_text = if place_mode || remote {
            tr("puppytwo.launcher.title")
        } else if cloud {
            tr("puppytwo.launcher.titleCloud")
        } else {
            tr("puppytwo.launcher.titleLocal")
        };
        let skin = &context.skin;
        let style = skin.root(Region::Launcher);
        let portrait = (context.global || context.ade_view)
            .then(|| {
                skin.art
                    .get(po_ui_templates::bundle::PORTRAIT_AREA)
                    .zip(style.find(Slot::Greeting))
            })
            .flatten()
            .filter(|(_, node)| !node.value.trim().is_empty());
        let greeting = style.find(Slot::Greeting);
        let heading_text = greeting
            .map(|node| node.value.as_str())
            .unwrap_or(heading_text)
            .to_owned();
        let heading = if let Some((avatar, label)) = portrait {
            portrait_greeting(
                avatar.image.clone(),
                label,
                stage_width,
                f32::from(window.viewport_size().height),
                &heading_focus,
                key_id,
            )
        } else {
            div()
                .id(("launcher-heading", key_id))
                .debug_selector(|| "launcher-heading".into())
                .test_support()
                .track_focus(&heading_focus)
                .role(Role::Heading)
                .aria_label(heading_text.clone())
                .w_full()
                .truncate()
                .text_center()
                .text_size(px(heading_size))
                .line_height(px(heading_line))
                .font_weight(FontWeight::MEDIUM)
                .text_color(a.text)
                .mb(px(if place_mode { 56. } else { 24. }))
                .when_some(greeting, |div, node| node.paint.apply(div, true))
                .child(heading_text)
                .into_any_element()
        };
        // The tucked banner tray above the initial composer: carries each
        // computer's configured banner (per-computer Livery, solid Color, or
        // Neutral gray) in one unified borderless geometry (`48px` total with
        // `10px` tucked behind `hero_card`, `38px` visible band) so switching
        // styles never shifts layout height.
        const BANNER_HEIGHT: f32 = 48.;
        const BANNER_VISIBLE_ROW: f32 = 38.;
        // The tray normally overlaps the editor. With computers between
        // them, give the location its own row and keep both chip gaps clear.
        let detached = !cloud
            && !remote
            && skin.regions.launcher.is_none()
            && self
                .pages
                .get(&slot)
                .is_some_and(|p| p.computer.has_selection());
        let place_bar = place_parts.map(|parts| {
            let plain = detached
                && matches!(
                    &parts.banner,
                    crate::ui::components::ComputerBanner::Neutral
                );
            let neutral_bg = theme::mix(a.text, a.canvas, if t.dark { 0.09 } else { 0.075 });
            let mut strip = div()
                .relative()
                .w_full()
                .h(px(if detached {
                    BANNER_VISIBLE_ROW
                } else {
                    BANNER_HEIGHT
                }))
                .when(!detached, |d| d.rounded_t(px(10.)))
                .when(detached && !plain, |d| d.rounded(px(10.)))
                .overflow_hidden();
            strip = match parts.banner {
                crate::ui::components::ComputerBanner::Livery { family, seed } => {
                    let spec = crate::workspace::cloud::livery::LiverySpec { family, seed };
                    let family_key = family.key();
                    strip
                        .child(
                            div()
                                .debug_selector(|| "launcher-place-livery".into())
                                .absolute()
                                .inset_0()
                                .child(
                                    crate::ui::livery::LiverySurface::new(spec)
                                        .rounded_top(10.)
                                        .members(parts.star_members)
                                        .activity_buckets(parts.activity_buckets)
                                        .edge_scrim(true)
                                        .twinkle(true),
                                ),
                        )
                        .child(
                            div()
                                .debug_selector(move || {
                                    format!("launcher-place-livery-family:{family_key}:{seed:04}")
                                })
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .size(px(1.)),
                        )
                }
                crate::ui::components::ComputerBanner::Color { color: hex } => {
                    let s = theme::computer_banner_surface(hex, a.canvas, t.text, t.dark);
                    strip.bg(s.bg).child(
                        div()
                            .debug_selector(move || {
                                format!("launcher-place-banner-color:{hex:06x}")
                            })
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .size(px(1.)),
                    )
                }
                crate::ui::components::ComputerBanner::Neutral if plain => {
                    strip.border_b_1().border_color(a.border_subtle)
                }
                crate::ui::components::ComputerBanner::Neutral => strip.bg(neutral_bg),
            };
            div()
                .debug_selector(|| "launcher-place".into())
                .relative()
                .when(!detached, |d| {
                    d.mx(px(visuals::components().launcher.inset))
                })
                .child(
                    strip.child(
                        h_flex()
                            .relative()
                            .w_full()
                            .h(px(BANNER_VISIBLE_ROW))
                            .px(px(if plain { 3. } else { visuals::spacing().inline }))
                            .items_center()
                            .justify_between()
                            .gap(px(visuals::spacing().normal))
                            .child(parts.trigger)
                            .children(parts.members_pill),
                    ),
                )
                .children(parts.menu)
                .children(parts.members_popover)
                .into_any_element()
        });
        let hero_card = if place_mode && !detached && skin.regions.launcher.is_none() {
            div()
                .relative()
                .mt(px(-visuals::spacing().content))
                .child(hero_card)
                .into_any_element()
        } else {
            hero_card
        };

        // Admission can change while a session is preparing. It gates sending,
        // never the draft's picker or its keyboard handlers.
        let hero_card = self.with_computer_picker(hero_card, slot, !cloud && !remote, &a, cx);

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
                .px(px(visuals::spacing().tight))
                .text_size(px(m.right.caption))
                .line_height(px(m.right.caption_line_height))
                .text_color(a.text_subtle)
                .whitespace_normal()
                .child(message.to_owned())
        });

        let panel_picker = tab
            .filter(|_| context.global)
            .and_then(|tab| self.panel_picker(group, tab, width, cx));
        let terminal_switch = (context.global || context.ade_view)
            .then(|| self.render_terminal_switch(slot, group, tab, cloud, terminals, cx))
            .flatten();

        // The one line that says what the chosen cloud CLI waits on; it sits
        // under the composer and goes away once the CLI is signed in.
        let cloud_status_row = cloud_project.as_deref().and_then(|project_id| {
            let auto_send = self.has_pending_computer_send(slot, project_id);
            crate::features::cloud::render_cloud_status_row(project_id, auto_send, cx)
        });
        let scroll = self.page_scroll(slot, cx);
        use po_ui_templates::surface::{Region, Slot};
        let mut hero = Some(hero_card);
        let card = style
            .paint
            .apply(
                v_flex().min_w_0().w_full().gap(px(style.gap_px() as f32)),
                false,
            )
            .children(style.children.iter().filter_map(|node| {
                match node.slot {
                    Slot::Text => Some(
                        node.paint
                            .apply(div().truncate(), true)
                            .child(node.value.clone())
                            .into_any_element(),
                    ),
                    Slot::LauncherBody => hero.take(),
                    _ => None,
                }
            }));
        let (stage, recent_section) = if let Some(render) = skin.regions.launcher {
            let mut ui = po_ui_templates::native::LauncherUi {
                inks: crate::features::ui_templates::inks(&t),
                width: (width - 2. * skin.gutter()).max(0.),
                cloud,
                remote,
                heading: Some(heading),
                location: place_bar,
                composer: Some(card.into_any_element()),
                recent: recent_section,
            };
            let custom = render(&mut ui);
            (
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(custom)
                    .children(ui.location)
                    .children(ui.composer),
                ui.recent,
            )
        } else {
            (
                v_flex()
                    .w_full()
                    .min_w_0()
                    .max_w(px(skin.width()))
                    .child(heading)
                    .children(place_bar)
                    .child(card),
                recent_section,
            )
        };
        div()
            .relative()
            .size_full()
            .bg(if skin.has_background(Region::Workbench) {
                theme::alpha(t.agent(), 0.28)
            } else {
                t.agent()
            })
            .child(
                div()
                    .id(("launcher", key_id))
                    .debug_selector(|| "launcher-page".into())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .text_color(t.terminal_fg)
                    .on_drop(cx.listener(move |s, drag: &ResourceDrag, w, cx| {
                        s.drop_resources(slot, group, tab, drag, w, cx);
                    }))
                    .on_drop(cx.listener(move |s, paths: &ExternalPaths, w, cx| {
                        s.add_external_paths(slot, group, tab, paths.paths().to_vec(), w, cx);
                    }))
                    .child(
                        v_flex().min_h_full().w_full().child(
                            v_flex()
                                .flex_1()
                                .w_full()
                                .px(px(context.skin.gutter()))
                                .when(context.global || context.ade_view, |d| {
                                    d.pb(px(visuals::spacing().footer))
                                })
                                .items_center()
                                // The prompt sits at the page's optical centre:
                                // two balanced halves around it. Notices and setup
                                // hang in the lower half, so they never move it.
                                .child(div().flex_1().min_h(px(context.skin.gutter())))
                                .child(
                                    stage
                                        .debug_selector(|| "launcher-stage".into())
                                        .relative()
                                        .child(availability),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_h(px(context.skin.gutter()))
                                        .w_full()
                                        .min_w_0()
                                        .max_w(px(context.skin.width()))
                                        .children(cloud_status_row.map(|row| {
                                            div().mt(px(visuals::spacing().content)).child(row)
                                        }))
                                        .children(notice_row.map(|n| {
                                            div().mt(px(visuals::spacing().normal)).child(n)
                                        }))
                                        .children(error_row.map(|e| {
                                            div().mt(px(visuals::spacing().content)).child(e)
                                        }))
                                        .children(first_setup)
                                        .children(recent_section)
                                        .when_some(footer, |d, footer| {
                                            d.child(div().flex_1().min_h(px(12.))).child(footer)
                                        }),
                                ),
                        ),
                    ),
            )
            .child(crate::ui::scrollbar::vertical(
                ("launcher-scrollbar", key_id),
                &scroll,
            ))
            .children(terminal_switch)
            .children(panel_picker)
    }
}
