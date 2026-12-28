//! One cloud-computer draft. Appearance stays visible while sharing and
//! connection instructions each get their own page.
use super::{BootDetail, BootStep, NewCloudMachine, NewMachineSheet, Phase, destination};
use crate::app::dialogs::DialogKey;
use crate::localization::{Arg, t as tr, tf};
use crate::theme::visuals;
use crate::theme::{self, Theme};
use crate::ui::{
    appearance::ActiveAppearance,
    components::{
        Button, ButtonVariant, COMPUTER_COLORS, ComputerMark, Icon, IconButton, PersonMark,
        Segment, SegmentedControl, Spinner, SurfaceFrame, computer_color_label_key, tooltip,
    },
};
use po_client::cloud_access::organizations::{OrganizationMembership, mark_initial, mark_tone};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Dialog as BaseDialog, Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};
use std::time::Duration;

use po_ui_templates::surface::{Region, Slot};

impl NewCloudMachine {
    pub(super) fn render_dialog(
        &mut self,
        _key: DialogKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(sheet) = self.sheet.as_ref() else {
            return Empty.into_any_element();
        };
        let t = cx.palette();
        let viewport = window.viewport_size();
        let teams = self.destinations(cx);
        let booting = matches!(sheet.phase, Phase::Booting { .. });
        let store = crate::features::ui_templates::global(cx);
        let choice = self
            .launcher
            .read(cx)
            .preferences
            .as_ref()
            .and_then(|prefs| {
                prefs
                    .read(cx)
                    .state
                    .experimental
                    .workbench_template
                    .as_deref()
            });
        let skin = store.read(cx).skin(choice);
        let layout = skin.layout(Region::NewMachine);
        let node = &layout.root;
        let width = px(f32::from(
            layout.metrics.width.expect("resolved sheet width"),
        ))
        .min((viewport.width - px(32.)).max(px(0.)));
        let part = |slot| &node.find(slot).expect("validated sheet part").paint;

        let body = match &sheet.phase {
            Phase::Pick => self.render_pick_body(sheet, &teams, &t, cx),
            Phase::Guide { copied } => return self.render_guide(sheet, *copied, cx),
            Phase::Access { invalid_email } => {
                return self.render_access(sheet, *invalid_email, &t, cx);
            }
            Phase::Booting {
                step,
                detail,
                started_at,
                name,
                shared_count,
                error,
                ..
            } => self.render_boot_body(
                *step,
                *detail,
                started_at.elapsed().as_secs(),
                name,
                *shared_count,
                error.as_deref(),
                &t,
                cx,
            ),
        };

        let header = self.render_top_bar(&t, cx);
        let hero = self.render_hero(sheet, booting, &t, cx);
        let surface = SurfaceFrame::dialog("ade-new-cloud-machine")
            .debug_selector(|| "ade-new-cloud-machine".into())
            .when_some(node.paint.background, |s, bg| {
                s.fill(theme::template_color(bg))
            })
            .when_some(node.paint.radius_px(), |s, r| s.radius(f32::from(r)))
            .w(width)
            .max_h((viewport.height - px(32.)).max(px(0.)))
            .child(
                v_flex()
                    .id("new-cloud-computer-content")
                    .w_full()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(node.gap_px().into()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, window, cx| s.finish_edit_name(window, cx)),
                    )
                    .map(|frame| {
                        let header = part(Slot::MachineHeader)
                            .apply(div().w_full(), false)
                            .child(header);
                        let hero = part(Slot::MachineHero)
                            .apply(div().w_full(), false)
                            .child(hero);
                        let body = part(Slot::MachineBody)
                            .apply(div().w_full(), false)
                            .child(body);
                        if let Some(render) = skin.regions.new_machine {
                            let mut ui = po_ui_templates::native::NewMachineUi {
                                inks: crate::features::ui_templates::inks(&t),
                                booting,
                                header: Some(header.into_any_element()),
                                hero: Some(hero.into_any_element()),
                                body: Some(body.into_any_element()),
                            };
                            frame
                                .child(render(&mut ui))
                                .children(ui.header)
                                .children(ui.body)
                        } else {
                            frame.child(header).child(hero).child(body)
                        }
                    }),
            );
        let surface = node.paint.apply(surface, false);

        let host = cx.weak_entity();
        let dialog = BaseDialog::new(cx)
            .accessibility_label(tr("ade.newMachine.title"))
            .focus_handle(sheet.focus.clone())
            .close_on_escape(true)
            .close_on_backdrop_press(true)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| {
                let _ = host.update(cx, |s, cx| s.dismiss(cx));
                false
            })
            .backdrop(div().size_full().bg(t.backdrop))
            .popup(surface);
        div()
            .when(!booting && !sheet.editing_name, |d| {
                d.on_key_down(cx.listener(|s, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.modifiers != Modifiers::none() {
                        return;
                    }
                    let step = match event.keystroke.key.as_str() {
                        "left" => -1,
                        "right" => 1,
                        _ => return,
                    };
                    s.step_shape(step, cx);
                    cx.stop_propagation();
                }))
            })
            .child(dialog)
            .into_any_element()
    }

    fn render_top_bar(&self, t: &Theme, cx: &Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .h(px(22.))
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(theme::font_size(14.)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(tr("ade.newMachine.title")),
            )
            .child(
                IconButton::new("ade-new-machine-close", "x")
                    .debug_selector(|| "ade-new-machine-close".into())
                    .label(tr("common.action.close"))
                    .no_tooltip()
                    .with_size(px(22.))
                    .color(t.muted)
                    .on_click(cx.listener(|s, _, _, cx| s.dismiss(cx))),
            )
            .into_any_element()
    }

    fn render_guide(
        &self,
        sheet: &NewMachineSheet,
        copied: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        use crate::features::billing_ui as ui;
        let host = cx.weak_entity();
        let dialog = ui::sheet(
            "ade-connect-computer",
            tr("hosts.settings.add"),
            "laptop",
            cx.palette().accent,
        )
        .focus_handle(sheet.focus.clone())
        .on_close(move |w, cx| {
            let _ = host.update(cx, |s, cx| s.back_or_dismiss(w, cx));
        });
        let host = cx.weak_entity();
        crate::app::computer_guide::render(
            dialog,
            crate::app::user_account::email(cx).unwrap_or_default(),
            ui::secondary("ade-new-machine-guide-back", "ade.newMachine.back")
                .on_click(cx.listener(|s, _, w, cx| s.back_or_dismiss(w, cx))),
            copied,
            move |cx| {
                let _ = host.update(cx, |s, cx| {
                    if let Some(sheet) = &mut s.sheet
                        && let Phase::Guide { copied } = &mut sheet.phase
                    {
                        *copied = true;
                        cx.notify();
                    }
                });
            },
            cx,
        )
    }

    fn render_access(
        &self,
        sheet: &NewMachineSheet,
        invalid_email: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        use crate::features::billing_ui as ui;
        let host = cx.weak_entity();
        let email = crate::app::user_account::email(cx).unwrap_or_default();
        ui::sheet(
            "ade-machine-access",
            tr("ade.newMachine.access"),
            "user-round",
            t.accent,
        )
        .focus_handle(sheet.focus.clone())
        .on_close(move |w, cx| {
            let _ = host.update(cx, |s, cx| s.back_or_dismiss(w, cx));
        })
        .child(
            h_flex()
                .gap(px(visuals::spacing().normal))
                .items_center()
                .child(crate::app::user_account::avatar(&email, 22.))
                .child(ui::text(email, 13., 20., t.text).flex_1().truncate()),
        )
        .child(self.render_collaborator_picker(
            sheet,
            sheet.organization_id.as_deref().unwrap_or_default(),
            t,
            cx,
        ))
        .when(invalid_email, |d| {
            d.child(
                ui::text(tr("ade.newMachine.invalidEmail"), 12., 18., t.danger)
                    .debug_selector(|| "ade-new-machine-invalid-email".into()),
            )
        })
        .footer(
            ui::action(
                "ade-new-machine-access-done",
                tr("ade.newMachine.done"),
                ButtonVariant::Solid,
            )
            .on_click(cx.listener(|s, _, w, cx| {
                if s.add_invite_email(w, cx) {
                    s.back_or_dismiss(w, cx);
                }
            })),
        )
        .into_any_element()
    }

    fn render_hero(
        &self,
        sheet: &NewMachineSheet,
        booting: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mark = ComputerMark::new(sheet.shape, sheet.color)
            .size(if booting {
                72.
            } else {
                visuals::bench().machine_icon
            })
            .still(!booting)
            .busy(booting, "ade-new-machine-hero-busy");

        let animated_mark: AnyElement = if sheet.swap_gen > 0 && !cx.reduce_motion() {
            div()
                .relative()
                .child(mark)
                .with_animation(
                    SharedString::from(format!("ade-new-machine-swap-{}", sheet.swap_gen)),
                    Animation::new(Duration::from_millis(260))
                        .with_easing(|t| crate::ui::motion::cubic_bezier(0., 0., 0.58, 1., t)),
                    |el, delta| el.top(px((1. - delta) * 6.)).opacity(0.4 + 0.6 * delta),
                )
                .into_any_element()
        } else {
            mark.into_any_element()
        };

        let current = div()
            .id("ade-new-machine-hero-logo")
            .debug_selector(|| "ade-new-machine-current".into())
            .flex()
            .items_center()
            .justify_center()
            .child(animated_mark);
        if booting {
            return h_flex()
                .w_full()
                .justify_center()
                .child(current)
                .into_any_element();
        }
        let neighbor = |step| {
            let shape = Self::adjacent(sheet.shape, step);
            let label = shape.real_name();
            div()
                .id(SharedString::from(format!(
                    "ade-new-machine-shape-{}",
                    shape.id()
                )))
                .debug_selector(move || {
                    if step < 0 {
                        "ade-new-machine-left-preview"
                    } else {
                        "ade-new-machine-right-preview"
                    }
                    .into()
                })
                .flex()
                .items_center()
                .justify_center()
                .size(px(52.))
                .rounded(px(visuals::corners().panel))
                .cursor(theme::clickable_cursor())
                .tooltip(tooltip(label))
                .opacity(0.5)
                .hover(|d| d.opacity(1.))
                .on_click(cx.listener(move |s, _, _, cx| s.select_shape(shape, cx)))
                .child(
                    ComputerMark::new(shape, sheet.color)
                        .ink(t.subtle, t.dark)
                        .size(visuals::bench().machine_icon * 0.45)
                        .still(true),
                )
        };
        let arrow = |id: &'static str, icon: &'static str, label: &'static str, step| {
            IconButton::new(id, icon)
                .debug_selector(move || id.into())
                .label(tr(label))
                .with_size(px(28.))
                .color(t.muted)
                .on_click(cx.listener(move |s, _, _, cx| s.step_shape(step, cx)))
        };
        h_flex()
            .id("ade-new-machine-carousel")
            .debug_selector(|| "ade-new-machine-carousel".into())
            .w_full()
            .px(px(visuals::spacing().dialog))
            .items_center()
            .justify_between()
            .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, _, cx| {
                if let Some(sheet) = &mut s.sheet
                    && let (Some(step), _) =
                        sheet
                            .swipe
                            .on_wheel(e.touch_phase, e.delta, std::time::Instant::now())
                {
                    s.step_shape(step, cx);
                    cx.stop_propagation();
                }
            }))
            .child(arrow(
                "ade-new-machine-prev",
                "chevron-left",
                "ade.newMachine.previousLook",
                -1,
            ))
            .child(neighbor(-1))
            .child(current)
            .child(neighbor(1))
            .child(arrow(
                "ade-new-machine-next",
                "chevron-right",
                "ade.newMachine.nextLook",
                1,
            ))
            .into_any_element()
    }

    fn render_pick_body(
        &self,
        sheet: &NewMachineSheet,
        teams: &[OrganizationMembership],
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let name = self.display_name(cx);
        let chosen = destination(teams, sheet.organization_id.as_deref());
        let can_submit = !name.trim().is_empty() && chosen.is_some();

        // Keep one centered input mounted so focusing it never moves the name.
        let editing = sheet.editing_name;
        let hover_bg = theme::alpha(t.text, 0.05);
        let focus_bg = if t.dark {
            theme::alpha(t.text, 0.07)
        } else {
            theme::alpha(t.text, 0.05)
        };
        let clear_border = theme::fade(t.border, 0.);
        let focus_border = theme::alpha(t.border_strong, 0.7);
        let name_field = div()
            .id("ade-new-machine-name")
            .debug_selector(|| "ade-new-machine-name".into())
            .w(px(visuals::bench().field_width))
            .h(px(visuals::bench().field_height))
            .px(px(visuals::spacing().inline))
            .rounded(px(visuals::corners().field))
            .border_1()
            .border_color(if editing { focus_border } else { clear_border })
            .when(editing, |d| d.bg(focus_bg))
            .when(!editing, |d| d.hover(move |s| s.bg(hover_bg)))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|s, _, window, cx| s.focus_name_input(window, cx)))
            .child(div().w(px(18.)).flex_none())
            .child(div().flex_1().min_w_0().child(sheet.name_input.clone()))
            .child(div().w(px(18.)).flex_none().when(!editing, |d| {
                d.child(Icon::new("pencil").with_size(px(13.)).color(t.subtle))
            }));

        let real_subtitle = format!("{} · {}", sheet.shape.real_name(), sheet.shape.year());
        let name_block = v_flex()
            .w_full()
            .items_center()
            .gap(px(visuals::spacing().micro))
            .mt(px(visuals::spacing().inline))
            .mb(px(visuals::components().launcher.new_machine_gap))
            .child(name_field)
            .child(
                div()
                    .debug_selector(|| "ade-new-machine-real-model".into())
                    .text_size(px(visuals::labels().meta))
                    .text_color(t.muted)
                    .child(real_subtitle),
            );

        // Linux unless chosen otherwise; hidden where only Linux is offered.
        let system_picker = chosen.is_some_and(|org| org.offers_windows).then(|| {
            let option = |label: &'static str, windows: bool| {
                Segment::new(label)
                    .selector(format!("ade-new-machine-system-{}", label.to_lowercase()))
                    .selected(sheet.windows == windows)
                    .on_select({
                        let host = cx.weak_entity();
                        move |_, cx| {
                            let _ = host.update(cx, |s, cx| s.select_windows(windows, cx));
                        }
                    })
            };
            h_flex()
                .w_full()
                .justify_center()
                .mb(px(visuals::components().launcher.new_machine_gap))
                .child(
                    SegmentedControl::new("ade-new-machine-system")
                        .segments([option("Linux", false), option("Windows", true)]),
                )
        });

        let mut color_row = h_flex()
            .w_full()
            .max_w(px(278.))
            .items_center()
            .justify_between();
        for (idx, &hex) in COMPUTER_COLORS.iter().enumerate() {
            let selected = hex == sheet.color;
            let ring_color = if selected {
                t.text
            } else {
                theme::fade(t.text, 0.)
            };
            color_row = color_row.child(
                div()
                    .id(("ade-new-machine-color", idx))
                    .debug_selector(move || format!("ade-new-machine-color-{idx}"))
                    .size(px(28.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border(px(1.5))
                    .border_color(ring_color)
                    .cursor(theme::clickable_cursor())
                    .tooltip(tooltip(tr(computer_color_label_key(hex))))
                    .on_click(cx.listener(move |s, _, _, cx| s.select_color(hex, cx)))
                    .child(
                        div()
                            .size(px(19.))
                            .rounded_full()
                            .bg(theme::computer_mark_body(hex, t.dark)),
                    ),
            );
        }

        let mut owner_section = v_flex()
            .w_full()
            .pt(px(visuals::spacing().block))
            .gap(px(visuals::spacing().compact))
            .border_t_1()
            .border_color(t.divider);
        if let Some(org) = teams.first() {
            let id = org.id.clone();
            owner_section = owner_section.child(
                h_flex()
                    .debug_selector(move || format!("ade-current-organization-{id}"))
                    .w_full()
                    .min_h(px(visuals::bench().field_height))
                    .gap(px(visuals::spacing().section))
                    .items_center()
                    .child(
                        div()
                            .text_size(px(visuals::labels().meta))
                            .text_color(t.muted)
                            .child(tr("ade.newMachine.for")),
                    )
                    .child(div().flex_1())
                    .when(!sheet.invited_emails.is_empty(), |d| {
                        d.child(
                            h_flex()
                                .id("ade-workspace-invites")
                                .debug_selector(|| "ade-workspace-invites".into())
                                .items_center()
                                .gap(px(visuals::spacing().tight))
                                .text_color(t.muted)
                                .text_size(px(visuals::labels().meta))
                                .tooltip(tooltip(tr("ade.newMachine.organizationInvite")))
                                .child(Icon::new("mail").with_size(px(13.)).color(t.muted))
                                .child(sheet.invited_emails.len().to_string()),
                        )
                    })
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap(px(visuals::spacing().control))
                            .items_center()
                            .child(crate::features::cloud::machine_mark(org))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(t.text)
                                    .text_size(px(theme::font_size(13.)))
                                    .child(crate::features::cloud::machine_name(org)),
                            ),
                    ),
            );
        }
        if let Some(org) = chosen {
            owner_section = owner_section.child(self.access_row(sheet, &org.id, t, cx));
        } else {
            owner_section = owner_section.child(tr("ade.newMachine.noSpaceAvailable"));
        }

        v_flex()
            .w_full()
            .items_center()
            .child(name_block)
            .children(system_picker)
            .child(color_row)
            .child(owner_section.mt(px(visuals::spacing().wide)))
            .when_some(sheet.error.clone(), |d, err| {
                d.child(
                    div()
                        .debug_selector(|| "ade-new-machine-error".into())
                        .mt(px(visuals::spacing().normal))
                        .text_size(px(visuals::labels().meta))
                        .text_color(t.danger)
                        .child(err),
                )
            })
            .child(
                Button::new("ade-new-machine-submit")
                    .debug_selector(|| "ade-new-machine-submit".into())
                    .variant(ButtonVariant::Solid)
                    .label(tr("ade.newMachine.create"))
                    .w_full()
                    .h(px(38.))
                    .mt(px(visuals::spacing().panel))
                    .disabled(!can_submit)
                    .on_click(cx.listener(|s, _, window, cx| s.submit(window, cx))),
            )
            .when(self.can_connect_existing(cx), |d| {
                d.child(
                    Button::new("ade-new-machine-guide")
                        .debug_selector(|| "ade-new-machine-guide".into())
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .label(tr("ade.newMachine.connectExisting"))
                        .trailing(Icon::new("chevron-right").with_size(px(12.)).color(t.muted))
                        .mt(px(visuals::spacing().normal))
                        .on_click(cx.listener(|s, _, w, cx| s.open_guide(w, cx))),
                )
            })
            .into_any_element()
    }

    fn access_row(
        &self,
        sheet: &NewMachineSheet,
        team_id: &str,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let email = crate::app::user_account::email(cx).unwrap_or_default();
        let count = sheet.invited_user_ids.len();
        let mut people = h_flex()
            .items_center()
            .when(count == 0, |d| {
                d.child(
                    div()
                        .mr(px(visuals::spacing().normal))
                        .text_size(px(visuals::labels().meta))
                        .text_color(t.muted)
                        .child(tr("ade.newMachine.onlyYou")),
                )
            })
            .child(crate::app::user_account::avatar(&email, 22.));
        let names = self
            .team_members
            .get(team_id)
            .into_iter()
            .flatten()
            .filter(|m| sheet.invited_user_ids.contains(&m.user_id))
            .map(|m| (mark_tone(&m.user_id) as usize, m.label().to_owned()));
        for (i, (tone, label)) in names.take(3).enumerate() {
            people = people.child(
                div()
                    .id(("new-access-avatar", i))
                    .ml(px(-visuals::spacing().mark))
                    .debug_selector(move || format!("ade-new-machine-guest-{i}"))
                    .tooltip(tooltip(label.clone()))
                    .child(PersonMark::new(tone, mark_initial(&label)).side(22.)),
            );
        }
        h_flex()
            .w_full()
            .min_h(px(visuals::bench().field_height))
            .gap(px(visuals::spacing().control))
            .items_center()
            .child(
                div()
                    .text_size(px(visuals::labels().meta))
                    .text_color(t.muted)
                    .child(tr("ade.newMachine.access")),
            )
            .child(div().flex_1())
            .child(people)
            .when(count > 3, |d| {
                d.child(div().text_color(t.muted).child(format!("+{}", count - 3)))
            })
            .child(
                IconButton::new("ade-new-machine-access", "plus")
                    .debug_selector(|| "ade-new-machine-access".into())
                    .label(tr("ade.newMachine.inviteHeading"))
                    .with_size(px(visuals::bench().machine_badge))
                    .color(t.muted)
                    .rounded_full()
                    .border_1()
                    .border_color(t.border_strong)
                    .on_click(cx.listener(|s, _, w, cx| s.open_access(w, cx))),
            )
            .into_any_element()
    }

    /// Sharing applies only to the selected organization's new computer.
    fn render_collaborator_picker(
        &self,
        sheet: &NewMachineSheet,
        team_id: &str,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let members = self.invitable_members(team_id, cx);
        let box_bg = if t.dark {
            theme::alpha(t.text, 0.04)
        } else {
            theme::alpha(t.hover, 0.55)
        };
        let chip_hover = t.hover;
        let sel_bg = t.selected;
        let sel_border = theme::alpha(t.text, 0.35);

        let mut chips = h_flex()
            .w_full()
            .flex_wrap()
            .gap(px(visuals::spacing().inline))
            .items_center();
        for (idx, member) in members.iter().enumerate() {
            let selected = sheet.invited_user_ids.contains(&member.user_id);
            let uid = member.user_id.clone();
            let label = member.label().to_owned();
            let tone = mark_tone(&member.user_id) as usize;
            let initial = mark_initial(&label);
            let selector = format!("ade-new-machine-member-{idx}");
            chips = chips.child(
                h_flex()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .h(px(26.))
                    .pl(px(visuals::spacing().tight))
                    .pr(px(visuals::spacing().normal))
                    .gap(px(visuals::spacing().compact))
                    .items_center()
                    .rounded_full()
                    .bg(if selected { sel_bg } else { t.panel })
                    .border_1()
                    .border_color(if selected { sel_border } else { t.divider })
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(if selected { sel_bg } else { chip_hover }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.toggle_member(uid.clone(), cx);
                    }))
                    .child(PersonMark::new(tone, initial).side(18.))
                    .child(
                        div()
                            .max_w(px(130.))
                            .truncate()
                            .text_size(px(visuals::labels().meta))
                            .text_color(t.text)
                            .child(label),
                    )
                    .when(selected, |d| {
                        d.child(
                            Icon::new("check")
                                .with_size(px(12.))
                                .stroke(2.0)
                                .color(t.text),
                        )
                    }),
            );
        }

        let mut pending = h_flex()
            .w_full()
            .flex_wrap()
            .gap(px(visuals::spacing().inline))
            .items_center();
        for (idx, email) in sheet.invited_emails.iter().enumerate() {
            let email_rm = email.clone();
            let selector = format!("ade-new-machine-email-{idx}");
            pending = pending.child(
                h_flex()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .h(px(26.))
                    .pl(px(visuals::spacing().normal))
                    .pr(px(visuals::spacing().inline))
                    .gap(px(visuals::spacing().compact))
                    .items_center()
                    .rounded_full()
                    .bg(sel_bg)
                    .border_1()
                    .border_color(sel_border)
                    .child(
                        Icon::new("mail")
                            .with_size(px(12.))
                            .stroke(1.6)
                            .color(t.muted),
                    )
                    .child(
                        div()
                            .max_w(px(160.))
                            .truncate()
                            .text_size(px(visuals::labels().meta))
                            .text_color(t.text)
                            .child(email.clone()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "ade-new-machine-email-rm-{idx}"
                            )))
                            .cursor(theme::clickable_cursor())
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.remove_invite_email(email_rm.clone(), cx);
                            }))
                            .child(Icon::new("x").with_size(px(12.)).stroke(1.8).color(t.muted)),
                    ),
            );
        }

        let invite_row = h_flex()
            .w_full()
            .gap(px(visuals::spacing().inline))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .px(px(visuals::spacing().normal))
                    .rounded(px(visuals::corners().field))
                    .bg(t.panel)
                    .border_1()
                    .border_color(t.divider)
                    .flex()
                    .items_center()
                    .child(sheet.invite_input.clone()),
            )
            .child(
                Button::new("ade-new-machine-invite-add")
                    .debug_selector(|| "ade-new-machine-invite-add".into())
                    .variant(ButtonVariant::Outline)
                    .label(tr("ade.newMachine.inviteAdd"))
                    .h(px(28.))
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.add_invite_email(w, cx);
                    })),
            );

        let panel = v_flex()
            .id("ade-new-machine-collaborators")
            .debug_selector(|| "ade-new-machine-collaborators".into())
            .w_full()
            .mt(px(visuals::spacing().tight))
            .p(px(visuals::spacing().content))
            .gap(px(visuals::spacing().normal))
            .rounded(px(visuals::bench().owner_radius))
            .bg(box_bg)
            .border_1()
            .border_color(t.divider)
            .child(
                div()
                    .text_size(px(visuals::labels().note))
                    .text_color(t.muted)
                    .child(tr("ade.newMachine.inviteHeading")),
            );
        panel
            .when(!members.is_empty(), |d| d.child(chips))
            .child(
                div()
                    .text_size(px(visuals::labels().note))
                    .text_color(t.muted)
                    .line_height(relative(1.4))
                    .child(tr("ade.newMachine.organizationInvite")),
            )
            .when(!sheet.invited_emails.is_empty(), |d| d.child(pending))
            .child(invite_row)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_boot_body(
        &self,
        current_step: BootStep,
        current_detail: BootDetail,
        elapsed_secs: u64,
        name: &str,
        shared_count: Option<usize>,
        error: Option<&str>,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let heading = tf(
            "ade.newMachine.turningOn",
            &[("name", Arg::Text(name.to_owned()))],
        );
        let subtitle = match shared_count {
            None => tr("ade.newMachine.justForYou").to_owned(),
            Some(0) => tr("ade.newMachine.bootTeamPrivate").to_owned(),
            Some(n) => tf(
                "ade.newMachine.bootTeamShared",
                &[("count", Arg::Text(n.to_string()))],
            ),
        };
        let elapsed_label = if elapsed_secs >= 60 {
            format!("{}m {:02}s", elapsed_secs / 60, elapsed_secs % 60)
        } else {
            format!("{elapsed_secs}s")
        };

        let active_rank = current_step.rank();
        let steps_spec = [
            (0u8, "getting", tr("ade.newMachine.step.getting")),
            (1, "workspace", tr("ade.newMachine.step.workspace")),
            (2, "connecting", tr("ade.newMachine.step.connecting")),
        ];

        let mut steps_list = v_flex()
            .debug_selector(|| "ade-new-machine-boot-steps".into())
            .w_full()
            .mt(px(visuals::spacing().content))
            .mb(px(visuals::spacing().tight))
            .gap(px(visuals::spacing().micro));
        for (rank, slug, label) in steps_spec {
            let done = rank < active_rank;
            let now = rank == active_rank && error.is_none();
            let indicator: AnyElement = if done {
                Icon::new("check")
                    .with_size(px(14.))
                    .stroke(1.7)
                    .color(t.text)
                    .into_any_element()
            } else if now {
                Spinner::new(
                    SharedString::from(format!("ade-new-machine-step-{slug}")),
                    theme::alpha(t.text, 0.25),
                    t.text,
                )
                .into_any_element()
            } else {
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(t.subtle)
                    .into_any_element()
            };
            let primary_row = h_flex()
                .w_full()
                .min_h(px(24.))
                .gap(px(visuals::spacing().content))
                .items_center()
                .text_size(px(visuals::labels().body))
                .text_color(if done || now { t.text } else { t.muted })
                .child(
                    div()
                        .size(px(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(indicator),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(if now {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .child(label),
                )
                .when(now && elapsed_secs > 0, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_size(px(visuals::labels().note))
                            .text_color(t.muted)
                            .child(elapsed_label.clone()),
                    )
                });
            let mut row_block = v_flex()
                .debug_selector(move || {
                    let st = if done {
                        "done"
                    } else if now {
                        "now"
                    } else {
                        "wait"
                    };
                    format!("ade-new-machine-step-{slug}-{st}")
                })
                .w_full()
                .px(px(visuals::spacing().normal))
                .py(px(visuals::spacing().mark))
                .child(primary_row);
            if now {
                row_block = row_block.child(
                    div()
                        .debug_selector(|| "ade-new-machine-boot-detail".into())
                        .pl(px(visuals::spacing().tree))
                        .pt(px(visuals::spacing().stroke))
                        .text_size(px(visuals::labels().note))
                        .line_height(relative(1.4))
                        .text_color(t.muted)
                        .child(tr(current_detail.label_key())),
                );
            }
            steps_list = steps_list.child(row_block);
        }

        let boot_note = tf(
            "ade.newMachine.bootNote",
            &[("name", Arg::Text(name.to_owned()))],
        );

        v_flex()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap(px(visuals::spacing().micro))
                    .mt(px(visuals::spacing().normal))
                    .child(
                        div()
                            .debug_selector(|| "ade-new-machine-boot-title".into())
                            .text_size(px(visuals::labels().title))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(heading),
                    )
                    .child(
                        div()
                            .text_size(px(visuals::labels().meta))
                            .text_color(t.muted)
                            .child(subtitle),
                    ),
            )
            .child(steps_list)
            .when_some(error.map(str::to_owned), |d, err| {
                d.child(
                    div()
                        .debug_selector(|| "ade-new-machine-boot-error".into())
                        .mt(px(visuals::spacing().inline))
                        .px(px(visuals::spacing().normal))
                        .text_size(px(visuals::labels().meta))
                        .text_color(t.danger)
                        .child(err),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(visuals::spacing().normal))
                    .mt(px(visuals::components().launcher.new_machine_gap))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(visuals::labels().meta))
                            .line_height(relative(1.45))
                            .text_color(t.muted)
                            .child(boot_note),
                    )
                    .when(error.is_some(), |d| {
                        d.child(
                            Button::new("ade-new-machine-retry")
                                .debug_selector(|| "ade-new-machine-retry".into())
                                .variant(ButtonVariant::Solid)
                                .label(tr("ade.newMachine.retry"))
                                .h(px(visuals::bench().field_height))
                                .on_click(
                                    cx.listener(|s, _, window, cx| s.retry_connect(window, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::new("ade-new-machine-keep-working")
                            .debug_selector(|| "ade-new-machine-keep-working".into())
                            .variant(ButtonVariant::Secondary)
                            .label(tr("ade.newMachine.keepWorking"))
                            .h(px(visuals::bench().field_height))
                            .on_click(cx.listener(|s, _, _, cx| s.dismiss(cx))),
                    ),
            )
            .into_any_element()
    }
}
