//! The opt-in home is a destination, not a second workbench. Only the
//! existing drawer can request a stream. Cards use its already available
//! picture or a plate with the system's mark.
use super::grid::{GlassView, activate, glass, stamp, under_way};
use super::*;
use crate::app::agent_sidebar::device_icon;
use crate::features::{flags, settings::Page};
use crate::platform::views::screen::ScreenSurface;
use gpui_kit::component::Sizable as _;

impl Scene<'_> {
    /// The screen it already has, or what stands for it until then. `words`
    /// says on the plate why there is no picture.
    pub(super) fn device_picture(&self, m: &Computer, width: f32, words: bool, cx: &App) -> Div {
        let radius = visuals::corners().dialog;
        let view = self.glass_view(m, radius, cx);
        if matches!(view, GlassView::Picture(_) | GlassView::Last(..)) {
            return glass(view);
        }
        let status = Self::state_words(m, &view).filter(|_| words);
        backdrop::computer(m, width, 0., false).when_some(status, |d, state| {
            d.child(stamp(tr(state).into(), under_way(state)))
        })
    }

    /// Why a computer has nothing to show, when that is worth a word.
    pub(super) fn state_words(m: &Computer, view: &GlassView) -> Option<&'static str> {
        use po_client::application::computers::cloud::Presence;
        if matches!(m.machine, Machine::Cloud(_)) {
            // A stored picture and the screen session never determine power.
            return match m.presence.0 {
                Presence::Starting | Presence::Connecting | Presence::Creating => {
                    Some(m.presence.key())
                }
                _ => m.away,
            };
        }
        // A picture kept from before does not wake it.
        if let Some(away) = m.away
            && !(m.offline || m.creating || m.connecting)
            && !matches!(view, GlassView::Picture(_))
        {
            return Some(away);
        }
        match view {
            GlassView::Says { text, .. }
                if m.offline
                    || m.creating
                    || m.connecting
                    || *text == "ade.overview.glass.asleep"
                    || *text == "ade.overview.glass.starting" =>
            {
                Some(text)
            }
            _ => None,
        }
    }

    /// The same for the computer in view, whose connection is this window's.
    pub(super) fn device_state(&self, m: &Computer, cx: &App) -> Option<&'static str> {
        match self.glass_view(m, 0., cx) {
            GlassView::Says { text, .. } => Some(text),
            _ => None,
        }
    }

    fn device_chat(machine: &Machine, chat: Activity, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let machine = machine.clone();
        let card = chat.card;
        let id = format!("device-chat-{card}");
        h_flex()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .aria_label(chat.title.clone())
            .w_full()
            .h(px(theme::sidebar_stride()))
            .items_center()
            .px(px(visuals::spacing().compact))
            .gap(px(visuals::spacing().normal))
            .rounded(px(visuals::corners().field))
            .text_color(if chat.mark.is_some() {
                t.text
            } else {
                t.ink_secondary()
            })
            .text_size(px(theme::ty().left.content))
            .cursor(theme::clickable_cursor())
            .hover(move |d| d.bg(t.hover).text_color(t.text))
            .child(AgentSidebar::overview_glyph(chat.icon.as_deref(), &t))
            .child(div().flex_1().min_w_0().truncate().child(chat.title))
            .when_some(chat.mark, |d, mark| {
                d.child(AgentSidebar::status_mark(
                    mark,
                    &card,
                    visuals::sidebar().rail_icon,
                ))
            })
            .on_click(activate(cx, move |shell, _, w, cx| {
                shell.open_overview_card(&machine, &card, w, cx);
            }))
            .into_any_element()
    }

    fn device_card(
        &self,
        m: Computer,
        width: f32,
        compact: bool,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let t = cx.palette();
        let space = visuals::spacing();
        let can_chat = !m.creating
            && !m.offline
            && m.machine.remote_id().is_none_or(|id| {
                self.agent
                    .sessions
                    .read(cx)
                    .remote_chat_folder(id, cx)
                    .is_some()
            });
        let selected = self.agent.overview.selected.as_ref() == Some(&m.machine);
        let screen_id = format!("ade-overview-screen-{}", m.key);
        let machine = m.machine.clone();
        let thumb = div()
            .id(SharedString::from(screen_id.clone()))
            .debug_selector(move || screen_id.clone())
            .aria_label(m.title.clone())
            .relative()
            .size_full()
            .when(!m.offline, |d| {
                d.cursor(theme::clickable_cursor()).on_click(activate(
                    cx,
                    move |shell, _, w, cx| {
                        shell.focus_overview_computer(&machine, w, cx);
                    },
                ))
            })
            .child(
                div()
                    .absolute()
                    .inset(px(-space.tight))
                    .rounded(px(visuals::corners().dialog + space.tight))
                    .border_2()
                    .border_color(if selected {
                        t.ink_faint()
                    } else {
                        theme::alpha(t.text, 0.)
                    })
                    .hover(move |d| d.border_color(t.sidebar_divider)),
            )
            .child(self.device_picture(&m, width, true, cx));
        let preview = div()
            .relative()
            .w_full()
            .h(px(width / ASPECT))
            .flex_none()
            .child(thumb);
        let machine = m.machine.clone();
        let name_id = format!("ade-overview-name-{}", m.key);
        let name = h_flex()
            .id(SharedString::from(name_id.clone()))
            .debug_selector(move || name_id.clone())
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(px(space.inline))
            .text_color(if m.offline { t.muted } else { t.text })
            .text_size(px(theme::ty().left.content))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!m.offline, |d| {
                d.cursor(theme::clickable_cursor())
                    .on_click(activate(cx, move |shell, _, w, cx| {
                        shell.enter_computer(&machine, w, cx)
                    }))
            })
            .child(
                ComputerMark::from_identity(&m.identity)
                    .size(visuals::sidebar().mark_size)
                    .still(true),
            )
            .child(div().min_w_0().truncate().child(m.title))
            .when(matches!(m.machine, Machine::Cloud(_)), |row| {
                row.child(presence_dot(
                    format!("wall-status-{}", m.key),
                    m.presence,
                    cx,
                ))
            })
            .child(
                Icon::new(device_icon(&m.machine, cx))
                    .with_size(px(visuals::labels().meta))
                    .color(t.ink_tertiary()),
            );
        let empty = m.activities.is_empty();
        let add_id = format!("device-home-new-{}", m.key);
        let machine = m.machine.clone();
        let new_chat = h_flex()
            .id(SharedString::from(add_id.clone()))
            .debug_selector(move || add_id.clone())
            .h(px(theme::control()))
            .px(px(space.compact))
            .gap(px(space.normal))
            .items_center()
            .rounded(px(visuals::corners().field))
            .aria_label(tr("puppytwo.sidebar.newChat"))
            .tooltip(tooltip(tr("puppytwo.sidebar.newChat")))
            .cursor(theme::clickable_cursor())
            .hover(move |d| d.bg(t.hover))
            .w_full()
            .text_color(t.muted)
            .text_size(px(theme::ty().left.content))
            .child(Icon::new("square-pen").small().color(t.muted))
            .child(tr("puppytwo.sidebar.newChat"))
            .on_click(activate(cx, move |shell, _, w, cx| {
                shell.new_device_chat(&machine, w, cx)
            }));
        v_flex()
            .w(px(width))
            .flex_none()
            .child(preview)
            .child(
                h_flex()
                    .mt(px(if compact { space.panel } else { space.outer }))
                    .items_center()
                    .h(px(theme::control()))
                    .child(name),
            )
            .when(empty && can_chat, |d| d.child(new_chat))
            .children(
                m.activities
                    .into_iter()
                    .take(if compact { 2 } else { 3 })
                    .map(|chat| Self::device_chat(&m.machine, chat, cx)),
            )
            .into_any_element()
    }

    fn home_attachment(
        &self,
        card: Option<&AttachedCard>,
        width: f32,
        compact: bool,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let preview = card.and_then(|item| item.local_preview);
        let available = card.is_none() || preview.is_some();
        let key = format!(
            "device-home-{}",
            card.map_or("phone", |item| item.key.as_str())
        );
        let label: SharedString = match card {
            Some(item) if preview.is_none() => format!("{} · {}", item.name, item.note).into(),
            Some(item) => item.name.clone().into(),
            None => tr("ade.iphone.connect").into(),
        };
        let last = preview
            .filter(|target| target.apple())
            .and_then(|_| self.sidebar.read(cx).phone_last(cx));
        let t = cx.palette();
        let space = visuals::spacing();
        v_flex()
            .id(SharedString::from(key.clone()))
            .debug_selector(move || key.clone())
            .w(px(width))
            .flex_none()
            .aria_label(label.clone())
            .text_color(t.text)
            .when(available, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |d| d.text_color(t.accent))
            })
            .when(!available, |d| {
                d.tooltip(tooltip(tr("ade.computers.attachmentUnavailable")))
            })
            .child(
                phone_picture(width, card, last, cx)
                    .h(px(width / ASPECT))
                    .flex_none(),
            )
            .child(
                h_flex()
                    .mt(px(if compact { space.panel } else { space.outer }))
                    .items_center()
                    .h(px(theme::control()))
                    .text_size(px(theme::ty().left.content))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
            .when(available, |d| {
                d.on_click(activate(cx, move |shell, _, w, cx| {
                    if shell.agent.overview.open()
                        && !shell.modal(cx)
                        && (preview.is_none()
                            || preview.is_some_and(|target| {
                                shell.sidebar.read(cx).can_open_attachment(target, cx)
                            }))
                    {
                        shell.dismiss_overview(cx);
                        if let Some(target) = preview {
                            shell.open_attachment(target, w, cx)
                        } else {
                            shell.look_at_phone(w, cx)
                        }
                    }
                }))
            })
            .into_any_element()
    }

    pub(super) fn device_wall(
        &mut self,
        computers: Vec<Computer>,
        panel: Rect,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let t = cx.palette();
        let space = visuals::spacing();
        let attachments = self.sidebar.read(cx).attached_cards(cx);
        let fresh =
            attachments.is_empty() && computers.len() == 1 && computers[0].machine.is_local();
        let cloud = flags::cloud_setup_visible(cx);
        let other = flags::personal_computers_available(cx);
        let count = computers.len()
            + attachments.len()
            + usize::from(fresh && cloud)
            + usize::from(fresh && other);
        let compact = count > 3;
        let gap = if compact { 28. } else { 40. };
        let available = (panel.w - 2. * space.outer).max(1.);
        let cols =
            (((available + gap) / (216. + gap)).floor() as usize).clamp(1, count.clamp(1, 4));
        const CARD_WIDTH: f32 = 340.;
        let width =
            ((available + gap) / cols as f32 - gap).min(if compact { 252. } else { CARD_WIDTH });
        self.agent.overview.columns = cols;
        if self.agent.overview.reveal {
            if let Some(index) = computers
                .iter()
                .position(|m| Some(&m.machine) == self.agent.overview.selected.as_ref())
            {
                self.agent.overview.scroll.scroll_to_item(index / cols);
            }
            self.agent.overview.reveal = false;
        }
        let mut cards: Vec<_> = computers
            .into_iter()
            .map(|m| self.device_card(m, width, compact, cx))
            .collect();
        let mut header = h_flex()
            .h(px(theme::HEADER))
            .flex_none()
            .items_center()
            .when(frame.headerless, |d| {
                d.child(
                    chrome::window_frame::title_bar::drag_area("device-home-drag")
                        .flex_1()
                        .h_full(),
                )
            })
            .when(!frame.headerless, |d| d.child(div().flex_1()))
            .pr(px(space.content))
            .gap(px(space.inline));
        let icons_only = !fresh && panel.w < 2. * CARD_WIDTH;
        for (visible, id, icon, label, action) in [
            (
                cloud,
                "ade-overview-add",
                "cloud",
                "ade.newMachine.title",
                Shell::open_new_cloud_machine as fn(&mut Shell, &mut Window, &mut Context<Shell>),
            ),
            (
                other,
                "device-home-other",
                "monitor",
                "hosts.settings.add",
                |s, w, cx| s.open_settings(Page::OtherComputers, w, cx),
            ),
        ] {
            if !visible {
                continue;
            }
            let action = h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .items_center()
                .justify_center()
                .rounded(px(visuals::corners().dialog))
                .text_color(t.muted)
                .text_size(px(theme::ty().left.content))
                .gap(px(space.inline))
                .aria_label(tr(label))
                .cursor(theme::clickable_cursor())
                .hover(move |d| d.bg(t.hover).text_color(t.text))
                .when(fresh, |d| {
                    d.flex_col()
                        .w(px(width))
                        .h(px(width / ASPECT))
                        .border_1()
                        .border_color(t.sidebar_divider)
                        .child(
                            Icon::new(icon)
                                .with_size(px(visuals::sidebar().mark_size * 3.))
                                .color(t.ink_tertiary()),
                        )
                })
                .when(!fresh, |d| d.h(px(theme::control())).px(px(space.normal)))
                .when(icons_only, |d| d.tooltip(tooltip(tr(label))))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(space.inline))
                        .child(Icon::new("plus").small().color(t.muted))
                        .when(icons_only, |d| {
                            d.child(Icon::new(icon).small().color(t.muted))
                        })
                        .when(!icons_only, |d| d.child(tr(label))),
                )
                .on_click(activate(cx, move |s, _, w, cx| action(s, w, cx)));
            if fresh {
                cards.push(action.into_any_element());
            } else {
                header = header.child(action);
            }
        }
        let header = header.when(frame.headerless, |d| {
            d.children(chrome::window_frame::window_controls::render(window, cx))
        });
        let mut grid = v_flex()
            .id("ade-overview-grid")
            .debug_selector(|| "ade-overview-grid".into())
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .py(px(space.outer))
            .gap(px(space.outer))
            .track_scroll(&self.agent.overview.scroll)
            .overflow_y_scroll();
        // Auto margins share surplus height, then collapse to zero when
        // the wall needs scrolling. Keep each row a direct scroll target.
        let side = self.sidebar.read(cx);
        let mut attached = attachments
            .iter()
            .map(|card| self.home_attachment(Some(card), width, compact, cx))
            .collect::<Vec<_>>();
        if side.supports_local_phone(cx) && !side.has_local_phone(cx) {
            attached.push(self.home_attachment(None, width, compact, cx));
        }
        let computer_rows = cards.len().div_ceil(cols);
        let rows = computer_rows + attached.len().div_ceil(cols);
        let mut attached = attached.into_iter();
        let mut cards = cards.into_iter();
        for row in 0..rows {
            grid = grid.child(
                h_flex()
                    .flex_none()
                    .when(row == 0, |d| d.mt_auto())
                    .when(row + 1 == rows, |d| d.mb_auto())
                    .items_start()
                    .gap(px(gap))
                    .w(px((width + gap) * cols as f32 - gap))
                    .children(cards.by_ref().take(cols))
                    .when(row >= computer_rows, |d| {
                        d.children(attached.by_ref().take(cols))
                    }),
            );
        }
        v_flex()
            .debug_selector(|| "device-home".into())
            .size_full()
            .bg(t.canvas)
            .child(header)
            .child(grid)
            .child(
                div()
                    .w(px(visuals::sidebar().overview_min_width))
                    .flex_none()
                    .child(self.agent.sidebar.clone()),
            )
            .into_any_element()
    }
}

/// A shared screen silhouette, regardless of the device behind it.
pub(super) fn device_plate(color: Rgba) -> Div {
    v_flex()
        .size_full()
        .relative()
        .rounded(px(visuals::corners().dialog))
        .bg(theme::screen_bezel_surface()
            .blend(theme::alpha(color, visuals::tints().mark_preview_surface)))
        .items_center()
        .justify_center()
}

/// The phone as it was last seen, or the mark of one that can be added.
pub(super) fn phone_picture(
    width: f32,
    added: Option<&AttachedCard>,
    last: Option<&(ScreenSurface, i64)>,
    cx: &App,
) -> Div {
    if let Some(card) = added {
        return backdrop::attachment(width, width / ASPECT, card, last, cx);
    }
    device_plate(cx.palette().accent).child(crate::app::right_sidebar::phone_mark(
        theme::screen_overlay_ink(),
        width * 0.23,
        true,
    ))
}
