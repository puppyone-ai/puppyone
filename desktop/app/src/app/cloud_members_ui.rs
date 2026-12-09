//! Cloud Computer human collaborator presence UI (`CloudWorkspaceMemberPeople`):
//! - Overlapping circular member faces pill (`max 3 + +N`) on a frosted livery decal
//! - Breathing livery-accent ring for members whose Agent is actively working
//! - `"On {Space} now"` anchored popover listing online Space members, status,
//!   active file/task, away count, and a quick `"Customize livery…"` shortcut
//!
//! Strictly human Space members — separate from external Agents (`cloud_agents_ui.rs`).
use super::window_cloud::{CloudEvent, WindowCloud};
use crate::localization::{Arg, t as tr, tf};
use crate::theme::{self, Theme};
use crate::ui::{
    appearance::ActiveAppearance as _,
    components::{Icon, SurfaceFrame, tooltip},
    livery::{livery_plate, livery_rgba},
};
use crate::workspace::cloud::livery::resolve_livery_accent;
use crate::workspace::cloud::presence::WorkbenchMemberPresence;
use gpui::{prelude::*, *};
use crate::ui::motion::{Loop, LoopExt};
use gpui_kit::{
    base::{Positioner, h_flex, v_flex},
    component::Sizable as _,
};
use std::{cell::Cell, rc::Rc, time::Duration};

type Handler = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

const MAX_FACES: usize = 3;
const FACE_SIZE: f32 = 20.;
const POPOVER_WIDTH: f32 = 280.;
const POPOVER_PRIORITY: usize = 3;
const AVATAR_ENTER_MS: u64 = 240;
const AVATAR_EXIT_MS: u64 = 160;
const AVATAR_ENTER_SIZE: f32 = 16.;
const AVATAR_SLIDE_PX: f32 = 4.;

fn avatar_ease_out(t: f32) -> f32 {
    crate::ui::motion::cubic_bezier(0.22, 1., 0.36, 1., t)
}

fn avatar_ease_in(t: f32) -> f32 {
    crate::ui::motion::cubic_bezier(0.4, 0., 1., 1., t)
}

fn avatar_motion_reduced(cx: &App) -> bool {
    cx.reduce_motion() || crate::platform::accessibility::reduce_motion()
}

/// Where a Header or tray member-faces pill sits, so its popover hangs under it.
pub(in crate::app) type MembersAnchor = Rc<Cell<Bounds<Pixels>>>;

/// Compact frosted decal pill showing up to 3 overlapping human Space member faces
/// plus `+N` overflow. Reused by both the Header and the ADE View composer tray.
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn member_faces_pill(
    id: impl Into<ElementId>,
    selector: &'static str,
    members: &[WorkbenchMemberPresence],
    accent: Rgba,
    space_name: &str,
    anchor: MembersAnchor,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let online: Vec<&WorkbenchMemberPresence> = members.iter().filter(|m| m.here).collect();
    if online.is_empty() {
        return None;
    }
    let t = cx.palette();
    let plate = livery_plate(t.dark);
    let shown = online.len().min(MAX_FACES);
    let overflow = online.len().saturating_sub(MAX_FACES);
    let still = avatar_motion_reduced(cx);

    let mut stack = h_flex().items_center();
    for (idx, member) in online.iter().take(shown).enumerate() {
        let bg = livery_rgba(member.avatar_rgb(), 1.0);
        let mut face = div()
            .relative()
            .flex_none()
            .size(px(FACE_SIZE))
            .when(idx > 0, |d| d.ml(px(-3.)))
            .rounded_full()
            .bg(bg)
            .border(px(1.5))
            .border_color(plate.solid)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.5))
            .line_height(px(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::on_solid())
            .child(member.initial());

        if member.working {
            let ring_id = SharedString::from(format!("member-working-ring-{}", member.user_id));
            let ring = div()
                .absolute()
                .inset(px(-3.5))
                .rounded_full()
                .border(px(1.5))
                .border_color(accent);
            let ring_el: AnyElement = if still {
                ring.opacity(0.75).into_any_element()
            } else {
                ring.looping(
                    ring_id,
                    Loop::breathe(Duration::from_millis(2400)),
                    |d, delta| {
                        let pulse = (delta * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                        d.opacity(0.15 + 0.75 * pulse)
                    },
                )
                .into_any_element()
            };
            face = face.child(ring_el);
        }
        let face_el: AnyElement = if still {
            face.into_any_element()
        } else {
            face.with_animation(
                SharedString::from(format!("{selector}-face-{}", member.user_id)),
                Animation::new(Duration::from_millis(AVATAR_ENTER_MS)).with_easing(avatar_ease_out),
                |d, delta| d.opacity(delta),
            )
            .into_any_element()
        };
        stack = stack.child(face_el);
    }

    if overflow > 0 {
        let more = div()
            .flex_none()
            .size(px(FACE_SIZE))
            .ml(px(-3.))
            .rounded_full()
            .bg(theme::mix(t.text, t.canvas, 0.12))
            .border(px(1.5))
            .border_color(plate.solid)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9.5))
            .line_height(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(format!("+{overflow}"));
        let more_el: AnyElement = if still {
            more.into_any_element()
        } else {
            more.with_animation(
                SharedString::from(format!("{selector}-overflow")),
                Animation::new(Duration::from_millis(AVATAR_ENTER_MS)).with_easing(avatar_ease_out),
                |d, delta| d.opacity(delta),
            )
            .into_any_element()
        };
        stack = stack.child(more_el);
    }

    let tip = format!(
        "{} · {}",
        tf(
            "cloud.presence.onSpaceNow",
            &[("space", Arg::Text(space_name.to_owned()))],
        ),
        tf(
            "cloud.presence.onlineCount",
            &[("count", Arg::Number(online.len() as i64))],
        ),
    );
    let writer = anchor;
    let pill = h_flex()
        .id(id)
        .debug_selector(move || selector.into())
        .relative()
        .flex_none()
        .h(px(26.))
        .pl(px(7.))
        .pr(px(5.))
        .items_center()
        .rounded_full()
        .bg(plate.bg)
        .border(px(0.5))
        .border_color(plate.edge)
        .shadow(plate.shadow)
        .cursor(theme::clickable_cursor())
        .tooltip(tooltip(tip))
        .child(stack)
        .child(
            canvas(move |bounds, _, _| writer.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            on_toggle(event, window, cx);
        });
    Some(if still {
        pill.into_any_element()
    } else {
        pill.with_animation(
            SharedString::from(format!("{selector}-enter")),
            Animation::new(Duration::from_millis(AVATAR_ENTER_MS)).with_easing(avatar_ease_out),
            |d, delta| {
                d.left(px(AVATAR_SLIDE_PX * (1. - delta)))
                    .opacity(delta)
            },
        )
        .into_any_element()
    })
}

/// Bare borderless user avatar(s) placed directly at the top-right edge above
/// the ADE View Cloud Chat composer — no outer capsule container, no ring or
/// border around each avatar circle. Each face enters smoothly inside a fixed
/// slot keyed by `(anim_scope, user_id)` so switching between Cloud Computers
/// keeps the signed-in user rock-steady while newly appearing faces glide in.
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn member_faces_bare(
    id: impl Into<ElementId>,
    selector: &'static str,
    anim_scope: u64,
    members: &[WorkbenchMemberPresence],
    space_name: &str,
    anchor: MembersAnchor,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let online: Vec<&WorkbenchMemberPresence> = members.iter().filter(|m| m.here).collect();
    if online.is_empty() {
        return None;
    }
    let t = cx.palette();
    let still = avatar_motion_reduced(cx);
    let shown = online.len().min(MAX_FACES);
    let overflow = online.len().saturating_sub(MAX_FACES);

    let mut row = h_flex().items_center().gap(px(4.));
    for member in online.iter().take(shown) {
        let bg = livery_rgba(member.avatar_rgb(), 1.0);
        let circle = div()
            .relative()
            .flex_none()
            .size(px(FACE_SIZE))
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.5))
            .line_height(px(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::on_solid())
            .child(member.initial());
        let animated: AnyElement = if still {
            circle.into_any_element()
        } else {
            circle
                .with_animation(
                    SharedString::from(format!(
                        "{selector}-{anim_scope}-face-{}",
                        member.user_id
                    )),
                    Animation::new(Duration::from_millis(AVATAR_ENTER_MS))
                        .with_easing(avatar_ease_out),
                    |d, delta| {
                        let size = AVATAR_ENTER_SIZE + (FACE_SIZE - AVATAR_ENTER_SIZE) * delta;
                        d.size(px(size))
                            .left(px(AVATAR_SLIDE_PX * (1. - delta)))
                            .opacity(delta)
                    },
                )
                .into_any_element()
        };
        row = row.child(
            div()
                .flex_none()
                .size(px(FACE_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .child(animated),
        );
    }

    if overflow > 0 {
        let more = div()
            .relative()
            .flex_none()
            .size(px(FACE_SIZE))
            .rounded_full()
            .bg(theme::mix(t.text, t.canvas, 0.12))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9.5))
            .line_height(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(format!("+{overflow}"));
        let animated: AnyElement = if still {
            more.into_any_element()
        } else {
            more.with_animation(
                SharedString::from(format!("{selector}-{anim_scope}-overflow")),
                Animation::new(Duration::from_millis(AVATAR_ENTER_MS)).with_easing(avatar_ease_out),
                |d, delta| {
                    let size = AVATAR_ENTER_SIZE + (FACE_SIZE - AVATAR_ENTER_SIZE) * delta;
                    d.size(px(size))
                        .left(px(AVATAR_SLIDE_PX * (1. - delta)))
                        .opacity(delta)
                },
            )
            .into_any_element()
        };
        row = row.child(
            div()
                .flex_none()
                .size(px(FACE_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .child(animated),
        );
    }

    let tip = format!(
        "{} · {}",
        tf(
            "cloud.presence.onSpaceNow",
            &[("space", Arg::Text(space_name.to_owned()))],
        ),
        tf(
            "cloud.presence.onlineCount",
            &[("count", Arg::Number(online.len() as i64))],
        ),
    );
    let writer = anchor;
    Some(
        h_flex()
            .id(id)
            .debug_selector(move || selector.into())
            .relative()
            .flex_none()
            .pr(px(2.))
            .items_center()
            .cursor(theme::clickable_cursor())
            .hover(|s| s.opacity(0.84))
            .tooltip(tooltip(tip))
            .child(row)
            .child(
                canvas(move |bounds, _, _| writer.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_toggle(event, window, cx);
            })
            .into_any_element(),
    )
}

/// Non-interactive fade-and-glide exit ghost rendered briefly when switching
/// from a Cloud Computer back to `This Mac` so the right-side user avatar exits
/// smoothly instead of snapping away.
pub(in crate::app) fn member_faces_bare_exiting(
    anim_scope: u64,
    exit_gen: u64,
    members: &[WorkbenchMemberPresence],
    cx: &App,
) -> Option<AnyElement> {
    if avatar_motion_reduced(cx) {
        return None;
    }
    let online: Vec<&WorkbenchMemberPresence> = members.iter().filter(|m| m.here).collect();
    if online.is_empty() {
        return None;
    }
    let t = cx.palette();
    let shown = online.len().min(MAX_FACES);
    let overflow = online.len().saturating_sub(MAX_FACES);

    let mut row = h_flex().items_center().gap(px(4.));
    for member in online.iter().take(shown) {
        let bg = livery_rgba(member.avatar_rgb(), 1.0);
        let circle = div()
            .relative()
            .flex_none()
            .size(px(FACE_SIZE))
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.5))
            .line_height(px(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::on_solid())
            .child(member.initial())
            .with_animation(
                SharedString::from(format!(
                    "launcher-cloud-members-exit-{anim_scope}-{exit_gen}-{}",
                    member.user_id
                )),
                Animation::new(Duration::from_millis(AVATAR_EXIT_MS)).with_easing(avatar_ease_in),
                |d, delta| {
                    let keep = 1. - delta;
                    let size = AVATAR_ENTER_SIZE + (FACE_SIZE - AVATAR_ENTER_SIZE) * keep;
                    d.size(px(size))
                        .left(px(AVATAR_SLIDE_PX * delta))
                        .opacity(keep)
                },
            );
        row = row.child(
            div()
                .flex_none()
                .size(px(FACE_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .child(circle),
        );
    }

    if overflow > 0 {
        let more = div()
            .relative()
            .flex_none()
            .size(px(FACE_SIZE))
            .rounded_full()
            .bg(theme::mix(t.text, t.canvas, 0.12))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9.5))
            .line_height(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(format!("+{overflow}"))
            .with_animation(
                SharedString::from(format!(
                    "launcher-cloud-members-exit-{anim_scope}-{exit_gen}-overflow"
                )),
                Animation::new(Duration::from_millis(AVATAR_EXIT_MS)).with_easing(avatar_ease_in),
                |d, delta| {
                    let keep = 1. - delta;
                    let size = AVATAR_ENTER_SIZE + (FACE_SIZE - AVATAR_ENTER_SIZE) * keep;
                    d.size(px(size))
                        .left(px(AVATAR_SLIDE_PX * delta))
                        .opacity(keep)
                },
            );
        row = row.child(
            div()
                .flex_none()
                .size(px(FACE_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .child(more),
        );
    }

    Some(
        h_flex()
            .relative()
            .flex_none()
            .pr(px(2.))
            .items_center()
            .child(row)
            .into_any_element(),
    )
}

/// Anchored `"On {Space} now"` popover showing online Space members, what each
/// is doing, away count, and an optional `"Customize livery…"` shortcut.
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn member_presence_popover(
    id: impl Into<ElementId>,
    members: &[WorkbenchMemberPresence],
    current_user_id: Option<&str>,
    space_name: &str,
    anchor: MembersAnchor,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    on_customize_livery: Option<Handler>,
    cx: &App,
) -> AnyElement {
    let t = cx.palette();
    let ty = theme::ty().ui;
    let online: Vec<&WorkbenchMemberPresence> = members.iter().filter(|m| m.here).collect();
    let away = members.iter().filter(|m| !m.here).count();

    let header = h_flex()
        .w_full()
        .px(px(8.))
        .pt(px(4.))
        .pb(px(6.))
        .items_center()
        .justify_between()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(ty.caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.muted)
                .child(tf(
                    "cloud.presence.onSpaceNow",
                    &[("space", Arg::Text(space_name.to_owned()))],
                )),
        )
        .child(
            div()
                .flex_none()
                .ml(px(8.))
                .text_size(px(ty.micro))
                .text_color(t.subtle)
                .child(tf(
                    "cloud.presence.onlineCount",
                    &[("count", Arg::Number(online.len() as i64))],
                )),
        );

    let mut rows = v_flex().w_full().gap(px(2.));
    for (idx, member) in online.iter().enumerate() {
        rows = rows.child(member_row(member, current_user_id, idx, t));
    }

    let away_row = (away > 0).then(|| {
        div()
            .w_full()
            .mt(px(4.))
            .pt(px(6.))
            .px(px(8.))
            .pb(px(2.))
            .border_t_1()
            .border_color(t.divider)
            .text_size(px(ty.caption))
            .text_color(t.subtle)
            .child(tf(
                "cloud.presence.awayCount",
                &[("count", Arg::Number(away as i64))],
            ))
    });

    let customize_row = on_customize_livery.map(|action| {
        let hover_bg = t.hover;
        h_flex()
            .id("members-popover-customize-livery")
            .debug_selector(|| "members-popover-customize-livery".into())
            .w_full()
            .mt(px(4.))
            .pt(px(6.))
            .border_t_1()
            .border_color(t.divider)
            .child(
                h_flex()
                    .id("members-popover-customize-btn")
                    .w_full()
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(7.))
                    .items_center()
                    .rounded(px(6.))
                    .text_size(px(ty.caption))
                    .text_color(t.muted)
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg).text_color(t.text))
                    .child(Icon::new("sparkles").with_size(px(14.)).stroke(1.7).color(t.muted))
                    .child(tr("cloud.presence.customizeLivery"))
                    .on_click(move |_, window, cx| action(window, cx)),
            )
    });

    let bounds = anchor.get();
    let anchor_pos = point(bounds.right(), bounds.bottom() + px(6.));
    let out_bounds = anchor;
    let dismiss = Rc::new(on_dismiss);
    let dismiss_out = dismiss.clone();

    let frame = SurfaceFrame::menu(id)
        .debug_selector(|| "cloud-members-popover".into())
        .radius(12.)
        .w(px(POPOVER_WIDTH))
        .p(px(6.))
        .absorb_mouse_down()
        .on_mouse_down_out(move |event, window, cx| {
            if out_bounds.get().contains(&event.position) {
                return;
            }
            dismiss_out(window, cx);
        })
        .child(
            v_flex()
                .w_full()
                .child(header)
                .child(rows)
                .children(away_row)
                .children(customize_row),
        );

    deferred(
        Positioner::corner(Anchor::TopRight, anchor_pos)
            .margin(px(12.))
            .occlude()
            .child(frame),
    )
    .with_priority(POPOVER_PRIORITY)
    .into_any_element()
}

fn member_row(
    member: &WorkbenchMemberPresence,
    current_user_id: Option<&str>,
    index: usize,
    t: Theme,
) -> Stateful<Div> {
    let ty = theme::ty().ui;
    let body_size = theme::ty().left.content;
    let is_you = current_user_id == Some(member.user_id.as_str());
    let bg = livery_rgba(member.avatar_rgb(), 1.0);
    let subtitle = if member.working {
        match member.doing.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(doing) => format!("{} · {doing}", tr("cloud.presence.working")),
            None => tr("cloud.presence.working").to_owned(),
        }
    } else if let Some(path) = member
        .active_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        tf("cloud.presence.viewing", &[("path", Arg::Text(path.to_owned()))])
    } else {
        tr("cloud.presence.online").to_owned()
    };

    h_flex()
        .id(("cloud-member-row", index))
        .w_full()
        .px(px(8.))
        .py(px(6.))
        .gap(px(10.))
        .items_center()
        .rounded(px(7.))
        .child(
            div()
                .flex_none()
                .size(px(22.))
                .rounded_full()
                .bg(bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .line_height(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Rgba { r: 1., g: 1., b: 1., a: 1. })
                .child(member.initial()),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(5.))
                        .items_center()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(body_size))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(member.label().to_owned()),
                        )
                        .when(is_you, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_size(px(ty.micro))
                                    .text_color(t.subtle)
                                    .child(format!("· {}", tr("cloud.presence.you"))),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(5.))
                        .items_center()
                        .child(
                            div()
                                .flex_none()
                                .size(px(6.))
                                .rounded_full()
                                .bg(t.success),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(ty.caption))
                                .text_color(t.muted)
                                .child(subtitle),
                        ),
                ),
        )
}

impl WindowCloud {
    /// Header collaborating human Space members pill + anchored popover.
    pub(super) fn members_control(&self, cx: &App) -> Option<AnyElement> {
        let (spec, space_name, space_id) = self.active_cloud_livery(cx)?;
        let presence = self.presence.read(cx);
        if !presence.has_online_members() {
            return None;
        }
        let members = presence.members.clone();
        let accent = livery_rgba(resolve_livery_accent(spec.family, spec.seed), 1.0);
        let anchor = self.members_anchor.clone();
        let pill = member_faces_pill(
            "header-cloud-members",
            "header-cloud-members",
            &members,
            accent,
            &space_name,
            anchor.clone(),
            self.listener(|s, _, _, cx| {
                s.members_panel = !s.members_panel;
                if s.members_panel {
                    s.agents_panel = false;
                    s.computer_peek = false;
                }
                cx.notify();
            }),
            cx,
        )?;
        let popover = self.members_panel.then(|| {
            let current_user = presence.current_user_id().map(str::to_owned);
            let dismiss = self.weak.clone();
            let customize_weak = self.weak.clone();
            let customize_space = space_id.clone();
            member_presence_popover(
                "header-cloud-members-popover",
                &members,
                current_user.as_deref(),
                &space_name,
                anchor,
                move |_, cx| {
                    let _ = dismiss.update(cx, |s, cx| {
                        s.members_panel = false;
                        cx.notify();
                    });
                },
                Some(Rc::new(move |_, cx| {
                    let _ = customize_weak.update(cx, |s, cx| {
                        s.members_panel = false;
                        cx.emit(CloudEvent::OpenSpaceLivery(customize_space.clone()));
                        cx.notify();
                    });
                })),
                cx,
            )
        });
        Some(
            div()
                .relative()
                .flex_none()
                .child(pill)
                .children(popover)
                .into_any_element(),
        )
    }
}
