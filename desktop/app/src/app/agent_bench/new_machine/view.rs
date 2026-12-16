//! Rendering for ADE View's "New cloud machine" modal sheet:
//! calm hero computer logo with a bottom-right pencil badge that toggles an
//! on-demand appearance picker (shape + color), inline editable name + real
//! model/year, "For" Private/Team ownership cards with per-computer collaborator
//! invites, and in-place 3-step live boot card.
use super::{BootDetail, BootStep, NewCloudMachine, NewMachineSheet, OwnerChoice, Phase};
use crate::app::dialogs::DialogKey;
use crate::localization::{Arg, t as tr, tf};
use crate::theme::visuals;
use crate::theme::{self, Theme};
use crate::ui::{
    appearance::ActiveAppearance,
    components::{
        Button, ButtonVariant, COMPUTER_COLORS, ComputerMark, ComputerShape, Icon, IconButton,
        MenuItem, MenuVariant, PersonMark, PopoverMenu, Spinner, SurfaceFrame,
        computer_color_label_key, tooltip,
    },
};
use crate::workspace::cloud::machines::{CloudMachine, mark_initial, mark_tone};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Button as KitButton, Dialog as BaseDialog, Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};
use std::time::Duration;

use po_ui_templates::surface::{Region, Slot};
const HERO_MARK_SIZE: f32 = 72.;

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
        let (personal, teams) = self.creatable_spaces(cx);
        let selected_team = sheet
            .selected_team_id
            .as_deref()
            .and_then(|id| teams.iter().find(|m| m.id == id))
            .or_else(|| teams.first())
            .cloned();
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
            Phase::Pick => self.render_pick_body(
                sheet,
                personal.as_ref(),
                selected_team.as_ref(),
                &teams,
                &t,
                cx,
            ),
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
                    .w_full()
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
        BaseDialog::new(cx)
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
            .popup(surface)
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
                    .text_size(px(visuals::labels().meta))
                    .text_color(t.muted)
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

    /// Clean hero stage: centered 72px computer logo with a small bottom-right
    /// pencil badge that opens/closes the appearance customizer (no banner strip).
    fn render_hero(
        &self,
        sheet: &NewMachineSheet,
        booting: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mark = ComputerMark::new(sheet.shape, sheet.color)
            .size(HERO_MARK_SIZE)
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

        let editing = sheet.customizing_appearance;
        let badge_bg = if editing { t.selected } else { t.panel };
        let badge_hover = t.hover;
        let badge_border = if editing { t.text } else { t.border };
        let badge_fg = if editing { t.text } else { t.muted };
        let pencil_badge = (!booting).then(|| {
            div()
                .id("ade-new-machine-customize")
                .debug_selector(|| "ade-new-machine-customize".into())
                .absolute()
                .right(px(-2.))
                .bottom(px(-2.))
                .size(px(visuals::bench().machine_badge))
                .rounded_full()
                .bg(badge_bg)
                .border_1()
                .border_color(badge_border)
                .flex()
                .items_center()
                .justify_center()
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(badge_hover))
                .tooltip(tooltip(tr("puppytwo.computer.customize")))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|s, _, _, cx| s.toggle_customize_appearance(cx)))
                .child(
                    Icon::new(if editing { "check" } else { "pencil" })
                        .with_size(px(12.))
                        .stroke(1.8)
                        .color(badge_fg),
                )
        });

        let logo_slot = div()
            .id("ade-new-machine-hero-logo")
            .relative()
            .size(px(visuals::bench().machine_icon))
            .flex()
            .items_center()
            .justify_center()
            .when(!booting, |d| {
                d.cursor(theme::clickable_cursor())
                    .on_click(cx.listener(|s, _, _, cx| s.toggle_customize_appearance(cx)))
            })
            .child(animated_mark)
            .children(pencil_badge);

        div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .child(logo_slot)
            .into_any_element()
    }

    fn render_pick_body(
        &self,
        sheet: &NewMachineSheet,
        personal: Option<&CloudMachine>,
        selected_team: Option<&CloudMachine>,
        teams: &[CloudMachine],
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let name = self.display_name(cx);
        let display_or_ellipsis = if name.is_empty() {
            "…".to_owned()
        } else {
            name.clone()
        };
        let can_submit = !name.trim().is_empty()
            && match &sheet.owner {
                OwnerChoice::Personal => personal.is_some(),
                OwnerChoice::Team(_) => selected_team.is_some(),
            };

        // Seamless inline-editable centered title: one always-mounted centered
        // Semibold 15/20 `TextInput` so clicking, typing, and blurring keep the
        // exact same typography, alignment, and box height with zero jump.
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
            .child(sheet.name_input.clone());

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

        // On-demand appearance customizer (compact 6×2 retro logos + 8 icon colors),
        // shown only after clicking the small pencil badge on the hero logo.
        let appearance_panel: Option<AnyElement> = sheet.customizing_appearance.then(|| {
            let panel_bg = if t.dark {
                theme::alpha(t.text, 0.04)
            } else {
                theme::alpha(t.hover, 0.55)
            };
            let tile_bg = if t.dark {
                theme::alpha(t.text, 0.05)
            } else {
                theme::mix(t.sidebar, t.canvas, 0.55)
            };
            let hover_bg = t.hover;
            let sel_bg = t.selected;
            let mut shape_grid = v_flex().w_full().gap(px(visuals::spacing().compact));
            for chunk in ComputerShape::CLOUD_PICKER_ORDER.chunks(6) {
                let mut row = h_flex().w_full().gap(px(visuals::spacing().compact));
                for &shape in chunk {
                    let selected = shape == sheet.shape;
                    let tip = tr(shape.label_key()).to_owned();
                    row = row.child(
                        div()
                            .id(SharedString::from(format!(
                                "ade-new-machine-shape-{}",
                                shape.id()
                            )))
                            .debug_selector(move || format!("ade-new-machine-shape-{}", shape.id()))
                            .flex_1()
                            .min_w_0()
                            .h(px(visuals::bench().choice_height))
                            .rounded(px(visuals::corners().field))
                            .bg(if selected { sel_bg } else { tile_bg })
                            .border(px(if selected { 1.5 } else { 1. }))
                            .border_color(if selected {
                                t.text
                            } else {
                                theme::fade(t.border, 0.)
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(if selected { sel_bg } else { hover_bg }))
                            .tooltip(tooltip(tip))
                            .on_click(cx.listener(move |s, _, _, cx| s.select_shape(shape, cx)))
                            .child(ComputerMark::new(shape, sheet.color).size(21.).still(true)),
                    );
                }
                for _ in chunk.len()..6 {
                    row = row.child(div().flex_1().min_w_0());
                }
                shape_grid = shape_grid.child(row);
            }

            let mut color_row = h_flex()
                .w_full()
                .justify_center()
                .gap(px(visuals::spacing().normal))
                .items_center();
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
                        .size(px(22.))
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
                                .size(px(15.))
                                .rounded_full()
                                .bg(theme::computer_mark_body(hex, t.dark)),
                        ),
                );
            }

            v_flex()
                .id("ade-new-machine-appearance-panel")
                .debug_selector(|| "ade-new-machine-appearance-panel".into())
                .w_full()
                .mb(px(visuals::components().launcher.new_machine_gap))
                .p(px(visuals::spacing().content))
                .gap(px(visuals::spacing().content))
                .rounded(px(visuals::bench().hero_radius))
                .bg(panel_bg)
                .border_1()
                .border_color(t.divider)
                .child(shape_grid)
                .child(color_row)
                .into_any_element()
        });

        // Full-bleed horizontal divider.
        let divider = div()
            .mx(px(-visuals::spacing().dialog))
            .h(px(1.))
            .bg(t.divider)
            .mb(px(visuals::spacing().content));

        // "For" ownership radio cards.
        let mut owner_section = v_flex().w_full().gap(px(visuals::spacing().micro)).child(
            div()
                .text_size(px(visuals::labels().meta))
                .text_color(t.muted)
                .mx(px(visuals::spacing().micro))
                .mt(px(visuals::spacing().micro))
                .mb(px(visuals::spacing().tight))
                .child(tr("ade.newMachine.for")),
        );

        if personal.is_some() || selected_team.is_none() {
            let is_me = sheet.owner == OwnerChoice::Personal;
            owner_section = owner_section.child(
                self.render_owner_option(
                    "ade-new-machine-owner-me",
                    is_me,
                    Icon::new("user-round")
                        .with_size(px(16.))
                        .stroke(1.5)
                        .color(t.muted)
                        .into_any_element(),
                    div()
                        .text_size(px(visuals::labels().body))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child(tr("ade.newMachine.justMe"))
                        .into_any_element(),
                    tr("ade.newMachine.justMeDetail").into(),
                    t,
                    cx.listener(|s, _, _, cx| s.select_owner(OwnerChoice::Personal, cx)),
                ),
            );
        }

        if let Some(team) = selected_team {
            let is_team = matches!(&sheet.owner, OwnerChoice::Team(_));
            let team_id = team.id.clone();
            let team_icon = Icon::new("users")
                .with_size(px(16.))
                .stroke(1.5)
                .color(t.muted)
                .into_any_element();
            let title_row = self.render_team_title_row(sheet, team, teams, t, cx);
            let total_invited = sheet.invited_user_ids.len() + sheet.invited_emails.len();
            let detail: SharedString = match total_invited {
                0 => tr("ade.newMachine.teamPrivateDetail").into(),
                1 => tr("ade.newMachine.teamSharedOneDetail").into(),
                n => tf(
                    "ade.newMachine.teamSharedManyDetail",
                    &[("count", Arg::Text(n.to_string()))],
                )
                .into(),
            };
            owner_section = owner_section.child(self.render_owner_option(
                "ade-new-machine-owner-team",
                is_team,
                team_icon,
                title_row,
                detail,
                t,
                cx.listener(move |s, _, _, cx| {
                    s.select_owner(OwnerChoice::Team(team_id.clone()), cx);
                }),
            ));
            if is_team {
                owner_section =
                    owner_section.child(self.render_collaborator_picker(sheet, &team.id, t, cx));
            }
        }

        // Footer: clean right-aligned Cancel + "Turn on {name}".
        let turn_on_label = tf(
            "ade.newMachine.turnOn",
            &[("name", Arg::Text(display_or_ellipsis))],
        );
        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_end()
            .gap(px(visuals::spacing().normal))
            .mt(px(visuals::spacing().panel))
            .child(
                Button::new("ade-new-machine-cancel")
                    .debug_selector(|| "ade-new-machine-cancel".into())
                    .variant(ButtonVariant::Secondary)
                    .label(tr("ade.newMachine.cancel"))
                    .h(px(visuals::bench().field_height))
                    .on_click(cx.listener(|s, _, _, cx| s.dismiss(cx))),
            )
            .child(
                Button::new("ade-new-machine-submit")
                    .debug_selector(|| "ade-new-machine-submit".into())
                    .variant(ButtonVariant::Solid)
                    .label(turn_on_label)
                    .h(px(visuals::bench().field_height))
                    .disabled(!can_submit)
                    .on_click(cx.listener(|s, _, window, cx| s.submit(window, cx))),
            );

        v_flex()
            .w_full()
            .child(name_block)
            .children(appearance_panel)
            .child(divider)
            .child(owner_section)
            .when_some(sheet.error.clone(), |d, err| {
                d.child(
                    div()
                        .debug_selector(|| "ade-new-machine-error".into())
                        .mt(px(visuals::spacing().normal))
                        .px(px(visuals::spacing().normal))
                        .text_size(px(visuals::labels().meta))
                        .text_color(t.danger)
                        .child(err),
                )
            })
            .child(footer)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_owner_option(
        &self,
        id: &'static str,
        selected: bool,
        icon: AnyElement,
        title: AnyElement,
        detail: SharedString,
        t: &Theme,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let hover_bg = t.hover;
        let sel_bg = t.selected;
        let radio = div()
            .size(px(16.))
            .flex_none()
            .rounded_full()
            .when(selected, |d| d.border(px(5.)).border_color(t.text))
            .when(!selected, |d| d.border(px(1.5)).border_color(t.subtle));

        h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .w_full()
            .items_center()
            .gap(px(visuals::spacing().content))
            .px(px(visuals::spacing().normal))
            .py(px(visuals::spacing().control))
            .rounded(px(visuals::bench().owner_radius))
            .cursor(theme::clickable_cursor())
            .when(selected, |d| d.bg(sel_bg))
            .when(!selected, |d| d.hover(move |s| s.bg(hover_bg)))
            .on_click(on_click)
            .child(
                div()
                    .w(px(20.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(visuals::spacing().micro))
                    .child(title)
                    .child(
                        div()
                            .text_size(px(visuals::labels().meta))
                            .line_height(relative(1.45))
                            .text_color(t.muted)
                            .child(detail),
                    ),
            )
            .child(radio)
            .into_any_element()
    }

    fn render_team_title_row(
        &self,
        sheet: &NewMachineSheet,
        team: &CloudMachine,
        teams: &[CloudMachine],
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let heading = div()
            .text_size(px(visuals::labels().body))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .truncate()
            .child(tr("ade.newMachine.teamTitle"));

        let team_switcher: Option<AnyElement> = (teams.len() > 1).then(|| {
            let host = cx.weak_entity();
            let open = sheet.team_menu_open;
            let teams_list = teams.to_vec();
            let active_id = team.id.clone();
            let trigger = KitButton::new("ade-new-machine-team-picker")
                .debug_selector(|| "ade-new-machine-team-picker".into())
                .flex()
                .flex_row()
                .items_center()
                .gap(px(visuals::spacing().mark))
                .rounded(px(visuals::corners().control))
                .px(px(visuals::spacing().compact))
                .py(px(visuals::spacing().stroke))
                .bg(theme::alpha(t.text, 0.06))
                .cursor(theme::clickable_cursor())
                .hover({
                    let bg = theme::alpha(t.text, 0.11);
                    move |s| s.bg(bg)
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .text_size(px(visuals::labels().note))
                        .text_color(t.muted)
                        .max_w(px(110.))
                        .truncate()
                        .child(team.name.clone()),
                )
                .child(
                    Icon::new("chevron-down")
                        .with_size(px(12.))
                        .stroke(1.5)
                        .color(t.muted),
                );
            let mut popover = PopoverMenu::new("ade-new-machine-team-menu")
                .anchor(Anchor::TopLeft)
                .offset(px(4.))
                .open(open)
                .on_open_change({
                    let host = host.clone();
                    move |opened, _, cx| {
                        let _ = host.update(cx, |s, cx| {
                            if let Some(sheet) = s.sheet.as_mut() {
                                sheet.team_menu_open = *opened;
                                cx.notify();
                            }
                        });
                    }
                })
                .trigger(trigger);
            if open {
                popover = popover.menu(move |menu, _, _| {
                    let mut menu = menu.variant(MenuVariant::SidebarAction).w(px(210.));
                    for entry in &teams_list {
                        let id = entry.id.clone();
                        let host = host.clone();
                        let mut item = MenuItem::new(entry.name.clone()).icon("users").on_click(
                            move |_, cx| {
                                let _ = host.update(cx, |s, cx| {
                                    s.select_owner(OwnerChoice::Team(id.clone()), cx);
                                });
                            },
                        );
                        if entry.id == active_id {
                            item = item.selected(true);
                        }
                        menu = menu.item(item);
                    }
                    menu
                });
            }
            popover.into_any_element()
        });

        h_flex()
            .items_center()
            .gap(px(visuals::spacing().inline))
            .min_w_0()
            .child(heading)
            .when_some(team_switcher, |d, el| d.child(el))
            .into_any_element()
    }

    /// Per-computer collaborator picker shown under `Team computer`: lets the
    /// creator check specific teammates or enter emails to invite onto this
    /// private computer instead of exposing it to the whole organization.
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

        for (idx, email) in sheet.invited_emails.iter().enumerate() {
            let email_rm = email.clone();
            let selector = format!("ade-new-machine-email-{idx}");
            chips = chips.child(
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

        let has_chips = !members.is_empty() || !sheet.invited_emails.is_empty();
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
                    .on_click(cx.listener(|s, _, _, cx| s.add_invite_email(cx))),
            );

        let mut panel = v_flex()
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
        if has_chips {
            panel = panel.child(chips);
        } else {
            panel = panel.child(
                div()
                    .text_size(px(visuals::labels().note))
                    .line_height(relative(1.4))
                    .text_color(t.subtle)
                    .child(tr("ade.newMachine.noTeammatesYet")),
            );
        }
        panel.child(invite_row).into_any_element()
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
