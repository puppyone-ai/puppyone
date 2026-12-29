//! Every device on the right side: what it last showed, which system it runs,
//! what happened there last and when. The person picks one of three looks
//! (`DeviceWall`). They share the picture and the words, and differ only in
//! where these go.
use super::{
    device_wall::{device_plate, phone_picture},
    grid::activate,
    *,
};
use crate::{
    features::{
        flags,
        settings::{DeviceWall, Page},
    },
    ui::components::{Button, ButtonVariant},
};
use gpui_kit::component::Sizable as _;
use std::time::Instant;

const ASLEEP: &str = "ade.overview.glass.asleep";
/// Below this the system is told by its mark alone.
const NARROW: f32 = 136.;
/// Pictures that cannot be brought up to date step back.
const DIM: f32 = 0.5;
/// The colours of a phone's screen around it.
const GLOW: f32 = 0.6;
/// How dark it is behind the first and under the last line of words on a
/// picture. White words have to stay readable on a white window; our own
/// plates are dark already.
const SHADE: (f32, f32) = (0.82, 0.94);
const PLATE_SHADE: (f32, f32) = (0.3, 0.42);

fn name_line() -> f32 {
    let line = theme::ty().right.control_line_height;
    line.max(visuals::lines().title)
}

fn note_line() -> f32 {
    theme::ty().right.meta_line_height
}

/// The name, and the line below it.
fn caption_height() -> f32 {
    name_line() + note_line()
}

/// One chat beside a picture, in rows.
fn chat_line() -> f32 {
    theme::ty().right.control_line_height + visuals::spacing().control
}

/// The columns and cells of one look in `room`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tracks {
    columns: usize,
    width: f32,
    height: f32,
    gap: f32,
    row_gap: f32,
}

impl Tracks {
    fn of(look: DeviceWall, room: f32, devices: usize, previous: usize) -> Self {
        let space = visuals::spacing();
        let cells = |least, gap, height: fn(f32) -> f32, row_gap| {
            let columns = Self::columns(room, least, gap, previous);
            let width = ((room + gap) / columns as f32 - gap).max(1.);
            Self {
                columns,
                width,
                height: height(width),
                gap,
                row_gap,
            }
        };
        match look {
            // Two large columns. With many devices a third is worth more
            // than size, once every picture can still be recognised.
            DeviceWall::Pictures => {
                let (least, gap) = if devices > 5 {
                    (150., space.section)
                } else {
                    (200., space.panel)
                };
                let height =
                    |w: f32| (w / ASPECT).round() + visuals::spacing().normal + caption_height();
                cells(least, gap, height, space.nested)
            }
            DeviceWall::Overlay => {
                cells(170., space.content, |w| (w * 0.74).round(), space.content)
            }
            DeviceWall::Rows => Self {
                columns: 1,
                width: room.max(1.),
                height: (row_picture(room) / ASPECT).round(),
                gap: 0.,
                row_gap: space.dialog,
            },
        }
    }

    /// A new column needs a little spare room, and stays until it no longer
    /// fits. A second one comes earlier than the ones after it.
    fn columns(room: f32, least: f32, gap: f32, previous: usize) -> usize {
        const SPARE: f32 = 10.;
        const READABLE: f32 = 132.;
        let fit = |space: f32| {
            let of = |width: f32| ((space + gap) / (width + gap)).floor().max(0.) as usize;
            of(least).max(of(READABLE).min(2))
        };
        fit(room - SPARE).max(previous.min(fit(room))).max(1)
    }
}

/// How wide the picture of a row is: it gives way to the words.
fn row_picture(room: f32) -> f32 {
    (room * 0.42).clamp(140., 196.).min(room)
}

/// Interpolate the actual cells, so their hit areas and measured pictures
/// stay together. Only a change of tracks starts a transition, never each
/// pixel of a drag. Reversing starts at the last frame on screen.
#[derive(Default)]
pub(super) struct WallGrid {
    look: DeviceWall,
    columns: usize,
    displayed: Vec<Rect>,
    transition: Option<(Instant, Vec<Rect>)>,
}

impl WallGrid {
    #[allow(clippy::too_many_arguments)]
    fn layout(
        &mut self,
        look: DeviceWall,
        room: f32,
        computers: usize,
        phone: bool,
        adds: usize,
        window: &Window,
        cx: &App,
    ) {
        if self.look != look {
            *self = Self {
                look,
                ..Self::default()
            };
        }
        let devices = computers + usize::from(phone);
        let tracks = Tracks::of(look, room, devices, self.columns);
        let count = devices + adds;
        let now = cx.background_executor().now();
        if cx.reduce_motion() || self.displayed.len() != count {
            self.transition = None;
        } else if self.columns != tracks.columns {
            self.transition = Some((now, std::mem::take(&mut self.displayed)));
        }
        self.columns = tracks.columns;
        let progress = self.transition.as_ref().map_or(1., |(start, _)| {
            now.saturating_duration_since(*start).as_secs_f32() / 0.18
        });
        if progress >= 1. {
            self.transition = None;
        } else {
            window.request_animation_frame();
        }

        // The phone begins a fresh row. Adding takes the next free cells.
        let extra = if phone {
            computers.next_multiple_of(self.columns)
        } else {
            computers
        };
        self.displayed.clear();
        for i in 0..count {
            let slot = if i < computers {
                i
            } else {
                extra + i - computers
            };
            let height = if look == DeviceWall::Rows && i >= devices {
                theme::control() + visuals::spacing().section
            } else {
                tracks.height
            };
            let x = (slot % self.columns) as f32 * (tracks.width + tracks.gap);
            let y = (slot / self.columns) as f32 * (tracks.height + tracks.row_gap);
            let target = Rect::new(x, y, tracks.width, height);
            let rect = match &self.transition {
                Some((_, from)) => motion::interpolate(from[i], target, progress),
                None => target,
            };
            self.displayed.push(rect);
        }
    }
}

/// What is at the end of a device's name.
enum End {
    Nothing,
    Time(SharedString),
    Busy,
    /// Someone has to answer this chat.
    View(String),
    Wake(String),
}

/// What a device says for itself, the same in every look.
struct Caption {
    presence: Option<DevicePresence>,
    name: SharedString,
    system: (&'static str, &'static str),
    words: SharedString,
    waiting: bool,
    end: End,
}

/// The computer's own screen, or the best there is instead.
struct Picture {
    element: Div,
    seen_at_ms: Option<i64>,
    /// Its last chats are written there, so the words need not repeat them.
    chats: bool,
    /// Whatever a screen shows can be bright; our own plates never are.
    screen: bool,
}

struct Cell {
    id: String,
    machine: Option<Machine>,
    picture: Div,
    screen: bool,
    caption: Caption,
    chats: Vec<(Option<String>, SharedString)>,
}

type Act = fn(&mut Shell, &mut Window, &mut Context<Shell>);

/// A free cell: any device, or one kind when there is room to say which.
#[derive(Clone, Copy)]
struct Add {
    id: &'static str,
    art: Option<(&'static str, f32)>,
    name: &'static str,
    note: Option<&'static str>,
    act: Act,
}

/// The inks of the words, on the page or on a picture.
#[derive(Clone, Copy)]
struct Inks {
    name: Rgba,
    note: Rgba,
    waiting: Rgba,
    on_picture: bool,
}

impl Scene<'_> {
    pub(super) fn wall(
        &mut self,
        computers: &[Computer],
        phone: bool,
        room: f32,
        window: &Window,
        cx: &Context<Shell>,
    ) -> Stateful<Div> {
        let space = visuals::spacing();
        let look = self.agent.sidebar.read(cx).device_wall(cx);
        let adds = self.wall_adds(look, computers.len(), phone, cx);
        self.agent.overview.wall_grid.layout(
            look,
            room,
            computers.len(),
            phone,
            adds.len(),
            window,
            cx,
        );
        let cells = &self.agent.overview.wall_grid.displayed;
        let height = cells.iter().map(|r| r.bottom()).fold(0., f32::max);
        let cards = cells.iter().enumerate().map(|(i, &rect)| {
            let card = match computers.get(i) {
                Some(m) => self.computer_cell(look, m, rect, cx),
                None if phone && i == computers.len() => self.phone_cell(look, rect, cx),
                None => {
                    let add = adds[i - computers.len() - usize::from(phone)];
                    Self::add_cell(look, add, rect, cx)
                }
            };
            at(rect).child(card)
        });
        v_flex()
            .id("computers-panel-wall")
            .debug_selector(|| "computers-panel-wall".into())
            .flex_1()
            .min_h_0()
            .track_scroll(&self.agent.overview.panel_scroll)
            .overflow_y_scroll()
            .items_center()
            .py(px(space.group))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(room))
                    .h(px(height))
                    .children(cards),
            )
    }

    fn wall_adds(
        &self,
        look: DeviceWall,
        computers: usize,
        phone: bool,
        cx: &Context<Shell>,
    ) -> Vec<Add> {
        if !self.sidebar.read(cx).supports_local_phone(cx) {
            return Vec::new();
        }
        let any = Add {
            id: "computers-panel-add",
            art: None,
            name: "ade.setup.add",
            note: None,
            act: Shell::add_device,
        };
        // Alone, this computer leaves room to show what else could be here.
        if look != DeviceWall::Pictures || computers > 1 || phone {
            return vec![any];
        }
        let own = flags::personal_computers_available(cx).then_some(Add {
            id: "computers-panel-add-own",
            art: Some(("home/add-own.svg", 0.44)),
            name: "ade.computers.addOther",
            note: Some("ade.setup.systems"),
            act: |s, w, cx| s.open_settings(Page::OtherComputers, w, cx),
        });
        let cloud = flags::cloud_setup_visible(cx).then_some(Add {
            id: "computers-panel-add-cloud",
            art: Some(("home/add-cloud.svg", 0.54)),
            name: "ade.computers.addCloud",
            note: Some("ade.setup.always"),
            act: Shell::open_new_cloud_machine,
        });
        let iphone = Add {
            id: "computers-panel-add-iphone",
            art: Some(("home/add-iphone.svg", 0.42)),
            name: "ade.setup.iphone",
            note: Some("ade.setup.viaMac"),
            act: Shell::add_iphone,
        };
        if own.is_none() && cloud.is_none() {
            return vec![any];
        }
        cloud.into_iter().chain([iphone]).chain(own).collect()
    }

    fn computer_cell(
        &self,
        look: DeviceWall,
        m: &Computer,
        rect: Rect,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let view = self.glass_view(m, 0., cx);
        let state = Self::state_words(m, &view);
        let picture = self.last_seen(look, m, state, rect, cx);
        let chats: Vec<_> = if look == DeviceWall::Rows && !m.offline && !m.creating {
            m.activities
                .iter()
                .map(|a| (a.icon.clone(), a.title.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let listed = picture.chats || !chats.is_empty();
        let caption = self.computer_caption(m, state, listed, picture.seen_at_ms, cx);
        let machine = m.machine.clone();
        self.cell(
            look,
            rect,
            Cell {
                id: format!("computers-panel-tile-{}", m.key),
                machine: Some(m.machine.clone()),
                picture: picture.element,
                screen: picture.screen,
                caption,
                chats,
            },
            move |s, w, cx| s.look_at_computer(&machine, w, cx),
            cx,
        )
    }

    /// The last picture of its screen. A computer nobody has looked at yet
    /// shows its last chats, and one without any its mark.
    fn last_seen(
        &self,
        look: DeviceWall,
        m: &Computer,
        state: Option<&'static str>,
        rect: Rect,
        cx: &Context<Shell>,
    ) -> Picture {
        let radius = visuals::corners().dialog;
        let away = m.offline || state == Some(ASLEEP) || (state.is_some() && state == m.away);
        let screen = self.cloud.read(cx).screen.read(cx);
        if !m.creating
            && let Some((screen, seen_at_ms)) = screen.last_picture(&m.machine, radius, away, cx)
        {
            return Picture {
                element: div()
                    .size_full()
                    .relative()
                    .rounded(px(radius))
                    .bg(theme::screen_surface())
                    .child(
                        div()
                            .size_full()
                            .when(away, |d| d.opacity(DIM))
                            .child(screen.size_full()),
                    ),
                seen_at_ms,
                chats: false,
                screen: true,
            };
        }
        let color = theme::computer_mark_body(m.identity.color, true);
        let plate = device_plate(color);
        if look != DeviceWall::Rows && !m.offline && !m.creating && !m.activities.is_empty() {
            return Picture {
                element: Self::chats_plate(plate, look, m, rect, cx),
                seen_at_ms: None,
                chats: true,
                screen: false,
            };
        }
        let (width, words) = match look {
            DeviceWall::Pictures => (rect.w, 0.),
            DeviceWall::Overlay => (rect.w, caption_height()),
            DeviceWall::Rows => (row_picture(rect.w), 0.),
        };
        Picture {
            element: div()
                .size_full()
                .rounded(px(radius))
                .bg(theme::screen_surface())
                .child(
                    plate.pb(px(words)).when(away, |d| d.opacity(DIM)).child(
                        ComputerMark::from_identity(&m.identity)
                            .size(width * 0.24)
                            .ink(theme::screen_overlay_ink(), true)
                            .still(true),
                    ),
                ),
            seen_at_ms: None,
            chats: false,
            screen: false,
        }
    }

    /// Its last chats, newest first, on the computer's own colour.
    fn chats_plate(plate: Div, look: DeviceWall, m: &Computer, rect: Rect, cx: &App) -> Div {
        let space = visuals::spacing();
        let ty = theme::ty().right;
        let small = rect.w < 190.;
        let shown = if look == DeviceWall::Overlay { 2 } else { 3 };
        let ink = theme::screen_overlay_ink();
        // The plate is dark in both colour schemes.
        let on_dark = theme::on_picture(cx.palette());
        plate
            .items_start()
            .gap(px(if small { space.compact } else { space.normal }))
            .px(px(if small { space.content } else { space.panel }))
            .when(look == DeviceWall::Overlay, |d| d.pb(px(caption_height())))
            .children(m.activities.iter().take(shown).enumerate().map(|(i, a)| {
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(space.normal))
                    .text_size(px(if small { ty.caption } else { ty.meta }))
                    .line_height(px(ty.caption_line_height))
                    .text_color(if i == 0 {
                        ink
                    } else {
                        theme::screen_overlay_muted()
                    })
                    .child(AgentSidebar::overview_glyph(a.icon.as_deref(), &on_dark))
                    .child(div().flex_1().min_w_0().truncate().child(a.title.clone()))
            }))
    }

    fn computer_caption(
        &self,
        m: &Computer,
        state: Option<&'static str>,
        listed: bool,
        seen_at_ms: Option<i64>,
        cx: &Context<Shell>,
    ) -> Caption {
        let time = || {
            m.last_active
                .clone()
                .or_else(|| seen_at_ms.and_then(AgentSidebar::compact_time))
                .map_or(End::Nothing, |time| End::Time(time.into()))
        };
        let marked = |mark| m.activities.iter().find(|a| a.mark == Some(mark));
        let mut waiting = false;
        // Someone who waits can be answered even if the computer went away.
        let state = state.filter(|s| m.away != Some(*s) || marked(Mark::Waiting).is_none());
        let (words, end) = if let Some(state) = state {
            let end = match (state, &m.machine) {
                (ASLEEP, Machine::Cloud(id)) => End::Wake(id.clone()),
                _ if m.offline || state == ASLEEP || m.away == Some(state) => time(),
                _ => End::Busy,
            };
            (tr(state).into(), end)
        } else if let Some(chat) = marked(Mark::Waiting) {
            waiting = true;
            let shown = self.agent.sessions.read(cx).shown() == Some(chat.card.as_str());
            let words = if listed {
                tr("ade.computers.waiting").into()
            } else {
                chat.title.clone()
            };
            let end = if shown {
                End::Nothing
            } else {
                End::View(chat.card.clone())
            };
            (words, end)
        } else if let Some(chat) = marked(Mark::Running) {
            let words = if listed {
                tr("cloud.presence.working").into()
            } else {
                chat.title.clone()
            };
            (words, End::Busy)
        } else if matches!(
            m.presence.0,
            po_client::application::computers::cloud::Presence::Running
                | po_client::application::computers::cloud::Presence::Partial
        ) {
            (m.presence.label().into(), time())
        } else if m.machine.is_local() {
            (tr("ade.overview.glass.here").into(), End::Nothing)
        } else {
            let words = match m.activities.first().filter(|_| !listed) {
                Some(chat) => chat.title.clone(),
                None => tr("ade.computers.idle").into(),
            };
            (words, time())
        };
        let system = m.system.as_deref();
        Caption {
            presence: matches!(m.machine, Machine::Cloud(_)).then_some(m.presence),
            name: m.title.clone(),
            system: (
                crate::app::agent_sidebar::system_icon(system),
                crate::features::computers::system_name(system.unwrap_or_default()),
            ),
            words,
            waiting,
            end,
        }
    }

    fn phone_cell(&self, look: DeviceWall, rect: Rect, cx: &Context<Shell>) -> AnyElement {
        let (width, height) = picture_size(look, rect);
        let last = self.sidebar.read(cx).phone_last(cx);
        let radius = visuals::corners().dialog;
        let picture = match last {
            // It stands in the picture and is cut below, so that what it
            // shows can be read.
            Some((still, _)) => {
                let (w, h) = still.dims();
                let phone = (width * 0.5).min(height * 0.92);
                let tall = phone * h as f32 / w.max(1) as f32;
                let corner = phone * 0.17;
                let frame = Rect::new((width - phone) / 2., height * 0.1, phone, tall);
                device_plate(cx.palette().accent)
                    .overflow_hidden()
                    .children(still.paint_colours(radius).map(|colours| {
                        div()
                            .absolute()
                            .inset_0()
                            .opacity(GLOW)
                            .child(colours.size_full())
                    }))
                    .child(
                        at(frame)
                            .child(still.paint_filling(corner, false).size_full())
                            .child(
                                div()
                                    .absolute()
                                    .inset(px(-1.))
                                    .rounded(px(corner + 1.))
                                    .border_1()
                                    .border_color(theme::screen_overlay_border()),
                            ),
                    )
            }
            None => phone_picture(width, true, cx)
                .when(look == DeviceWall::Overlay, |d| d.pb(px(caption_height()))),
        };
        let end = last
            .and_then(|(_, at_ms)| AgentSidebar::compact_time(*at_ms))
            .map_or(End::Nothing, |time| End::Time(time.into()));
        self.cell(
            look,
            rect,
            Cell {
                id: "computers-panel-phone".into(),
                machine: None,
                picture,
                screen: last.is_some(),
                caption: Caption {
                    presence: None,
                    name: "iPhone".into(),
                    system: ("os-apple", "iOS"),
                    words: tr("ade.computers.phoneNote").into(),
                    waiting: false,
                    end,
                },
                chats: Vec::new(),
            },
            |s, w, cx| s.look_at_phone(w, cx),
            cx,
        )
    }

    /// One button under the picture and the words. What can be done about the
    /// device is its own button above it.
    fn cell(
        &self,
        look: DeviceWall,
        rect: Rect,
        cell: Cell,
        open: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + Clone + 'static,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let t = cx.palette();
        let space = visuals::spacing();
        let group = SharedString::from(cell.id.clone());
        let selector = cell.id.clone();
        let button = gpui_kit::base::Button::new(group.clone())
            .debug_selector(move || selector.clone())
            .absolute()
            .inset_0()
            .accessibility_label(cell.caption.name.clone())
            .cursor(theme::clickable_cursor())
            .on_click(activate(cx, move |s, _, w, cx| open(s, w, cx)));
        let (width, height) = picture_size(look, rect);
        let radius = visuals::corners().dialog;
        let picture = div()
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .child(cell.picture)
            .children(
                cell.machine
                    .as_ref()
                    .map(|m| self.agent.overview.measure_tile(m, None)),
            )
            .child(
                div()
                    .absolute()
                    .inset(px(-space.mark))
                    .rounded(px(radius + space.mark))
                    .border(px(space.mark))
                    .border_color(theme::alpha(t.selected, 0.))
                    .group_hover(group.clone(), move |d| d.border_color(t.selected)),
            );
        let inks = if look == DeviceWall::Overlay {
            Inks {
                name: theme::screen_overlay_ink(),
                note: theme::screen_toolbar_text(),
                waiting: theme::sidebar_status_waiting(true),
                on_picture: true,
            }
        } else {
            Inks {
                name: t.text,
                note: t.muted,
                waiting: theme::sidebar_status_waiting(t.dark),
                on_picture: false,
            }
        };
        let words = |width| {
            Self::caption(
                &cell.id,
                &cell.caption,
                cell.machine.as_ref(),
                inks,
                width,
                cx,
            )
        };
        let root = div().relative().size_full().group(group).child(button);
        let (over, under) = if cell.screen { SHADE } else { PLATE_SHADE };
        match look {
            DeviceWall::Pictures => root.child(picture).child(words(width).mt(px(space.normal))),
            DeviceWall::Overlay => root.child(picture).child(
                v_flex()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(shade(space.outer * 2., 0., over, None))
                    .child(
                        shade(caption_height() + space.content, over, under, Some(radius))
                            .px(px(space.section))
                            .child(words(width)),
                    ),
            ),
            DeviceWall::Rows => {
                let left = height - space.mark - caption_height() - space.compact;
                let shown = (left / chat_line()).floor().clamp(0., 2.) as usize;
                let ty = theme::ty().right;
                root.child(
                    h_flex()
                        .size_full()
                        .items_start()
                        .gap(px(space.panel))
                        .child(picture)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .pt(px(space.mark))
                                .child(words(rect.w - width).mb(px(space.compact)))
                                .children(cell.chats.iter().take(shown).map(|(icon, title)| {
                                    h_flex()
                                        .h(px(chat_line()))
                                        .items_center()
                                        .gap(px(space.normal))
                                        .text_size(px(ty.content))
                                        .text_color(t.ink_secondary())
                                        .child(AgentSidebar::overview_glyph(icon.as_deref(), &t))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(title.clone()),
                                        )
                                })),
                        ),
                )
            }
        }
        .into_any_element()
    }

    fn caption(
        id: &str,
        caption: &Caption,
        machine: Option<&Machine>,
        inks: Inks,
        width: f32,
        cx: &Context<Shell>,
    ) -> Div {
        let ty = theme::ty().right;
        let space = visuals::spacing();
        let end = match &caption.end {
            End::Nothing => None,
            End::Time(time) => Some(
                div()
                    .flex_none()
                    .text_size(px(ty.meta))
                    .text_color(inks.note)
                    .child(time.clone())
                    .into_any_element(),
            ),
            End::Busy => Some(AgentSidebar::styled_status_mark(
                Mark::Running,
                id,
                visuals::sidebar().rail_icon,
                inks.on_picture.then_some(inks.name),
            )),
            End::View(card) => machine.map(|machine| {
                let (machine, card) = (machine.clone(), card.clone());
                Self::action(id, "view", "ade.computers.view", true)
                    .on_picture(inks.on_picture)
                    .on_click(activate(cx, move |s, _, w, cx| {
                        s.open_computer_chat(&machine, &card, w, cx)
                    }))
                    .into_any_element()
            }),
            End::Wake(project) => {
                let project = project.clone();
                Some(
                    Self::action(id, "wake", "ade.computers.wake", false)
                        .on_picture(inks.on_picture)
                        .on_click(activate(cx, move |s, _, _, cx| {
                            s.wake_computer(&project, cx)
                        }))
                        .into_any_element(),
                )
            }
        };
        let acts = matches!(caption.end, End::View(_) | End::Wake(_));
        let (icon, system) = caption.system;
        let words = match system {
            "" => caption.words.clone(),
            _ if width < NARROW => caption.words.clone(),
            // Someone waits: that is worth more than the system's name.
            _ if caption.waiting && width < 170. => caption.words.clone(),
            system => format!("{system} · {}", caption.words).into(),
        };
        let note = if caption.waiting {
            inks.waiting
        } else {
            inks.note
        };
        v_flex()
            .min_w_0()
            .child(
                h_flex()
                    .h(px(name_line()))
                    .items_center()
                    .gap(px(space.normal))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(ty.content))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(inks.name)
                            .child(caption.name.clone()),
                    )
                    .when_some(caption.presence, |row, presence| {
                        row.child(presence_dot(format!("{id}-status"), presence, cx))
                    })
                    // The cell below must not take this click too.
                    .children(
                        end.map(|end| div().flex_none().when(acts, |d| d.occlude()).child(end)),
                    ),
            )
            .child(
                h_flex()
                    .h(px(note_line()))
                    .items_center()
                    .gap(px(space.inline))
                    .text_size(px(ty.meta))
                    .text_color(note)
                    .child(
                        Icon::new(icon)
                            .with_size(px(visuals::labels().meta))
                            .color(note),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(words)),
            )
    }

    fn action(id: &str, kind: &str, label: &str, solid: bool) -> Button {
        let id = format!("{id}-{kind}");
        let selector = id.clone();
        Button::new(SharedString::from(id))
            .debug_selector(move || selector.clone())
            .line_height(relative(1.4))
            .xsmall()
            .when(solid, |b| b.variant(ButtonVariant::Solid))
            .label(tr(label))
    }

    fn add_cell(look: DeviceWall, add: Add, rect: Rect, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let space = visuals::spacing();
        let ty = theme::ty().right;
        let group = SharedString::from(add.id);
        let name = tr(add.name);
        let plus = |size: f32| Icon::new("plus").with_size(px(size));
        let plate = h_flex()
            .items_center()
            .justify_center()
            .gap(px(space.normal))
            .rounded(px(visuals::corners().dialog))
            .bg(t.hover)
            .group_hover(group.clone(), move |d| d.bg(t.selected));
        let button = gpui_kit::base::Button::new(group.clone())
            .debug_selector(move || add.id.into())
            .group(group)
            .size_full()
            .flex_col()
            .accessibility_label(name)
            .cursor(theme::clickable_cursor())
            .text_size(px(ty.content))
            .text_color(t.muted)
            .hover(move |d| d.text_color(t.text))
            .on_click(activate(cx, move |s, _, w, cx| (add.act)(s, w, cx)));
        match look {
            DeviceWall::Rows => button.child(plate.size_full().child(plus(15.)).child(name)),
            DeviceWall::Overlay => {
                button.child(plate.flex_col().size_full().child(plus(22.)).child(name))
            }
            DeviceWall::Pictures => {
                let (width, height) = picture_size(look, rect);
                button
                    .items_start()
                    .justify_start()
                    .child(
                        plate
                            .flex_none()
                            .w(px(width))
                            .h(px(height))
                            .map(|d| match add.art {
                                Some((art, share)) => d.child(
                                    svg().path(art).size(px(height * share)).text_color(t.muted),
                                ),
                                None => d.child(plus((width * 0.1).clamp(18., 26.))),
                            }),
                    )
                    .child(
                        div()
                            .mt(px(space.normal))
                            .h(px(name_line()))
                            .line_height(px(name_line()))
                            .max_w_full()
                            .truncate()
                            .child(name),
                    )
                    .children(add.note.map(|note| {
                        div()
                            .h(px(note_line()))
                            .line_height(px(note_line()))
                            .max_w_full()
                            .truncate()
                            .text_size(px(ty.meta))
                            .text_color(t.muted)
                            .child(tr(note))
                    }))
            }
        }
        .into_any_element()
    }
}

fn picture_size(look: DeviceWall, rect: Rect) -> (f32, f32) {
    match look {
        DeviceWall::Pictures => (rect.w, (rect.w / ASPECT).round()),
        DeviceWall::Rows => {
            let width = row_picture(rect.w);
            (width, (width / ASPECT).round())
        }
        DeviceWall::Overlay => (rect.w, rect.h),
    }
}

/// Part of the shade that keeps words readable on any picture.
fn shade(height: f32, from: f32, to: f32, corner: Option<f32>) -> Div {
    let dark = theme::screen_bezel_surface();
    div()
        .h(px(height))
        .flex_none()
        .when_some(corner, |d, corner| d.rounded_b(px(corner)))
        .bg(linear_gradient(
            180.,
            linear_color_stop(theme::alpha(dark, from), 0.),
            linear_color_stop(theme::alpha(dark, to), 1.),
        ))
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/overview_wall.rs"]
mod unit_tests;
