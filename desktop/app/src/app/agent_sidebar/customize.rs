//! Right-click computer customization sheet (`ade-computer-identity/v2.html`):
//! live 44px preview, editable display name, 4×2 shape grid, and 8 color swatches.
//! Changes apply immediately to the sidebar and persist in `Sessions::Library`.
use super::*;
use crate::app::command::Escape;
use crate::theme::visuals;
use crate::ui::components::{
    COMPUTER_COLORS, ComputerBanner, ComputerIdentity, ComputerMark, ComputerShape, SurfaceFrame,
    tooltip,
};
use crate::ui::livery::LiverySurface;
use crate::workspace::cloud::livery::{
    LiveryFamily, LiverySpec, format_livery_serial, reroll_livery_seed, resolve_machine_livery,
};
use gpui_kit::base::{POPUP_PRIORITY, Positioner};

pub(super) struct ComputerCustomize {
    pub key: String,
    pub default_name: String,
    pub identity: ComputerIdentity,
    pub at: Point<Pixels>,
    pub name_input: Entity<TextInput>,
    pub focus: FocusHandle,
}

impl AgentSidebar {
    /// Opens the floating "Customize…" sheet for `"local"` (`This Mac`) or a
    /// Cloud Computer (`project_id`).
    pub(super) fn begin_customize(
        &mut self,
        key: String,
        default_name: String,
        identity: ComputerIdentity,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.renaming = None;
        let current_name = identity
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| default_name.clone());
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(
                tr("puppytwo.computer.namePlaceholder"),
                false,
                60,
                window,
                cx,
            );
            input.submit_on_enter = true;
            input.set_text(&current_name, cx);
            input
        });
        cx.subscribe_in(&name_input, window, |s, _, event, _, cx| match event {
            InputEvent::Changed => s.sync_customize_name(cx),
            InputEvent::Submit => {
                s.sync_customize_name(cx);
                s.customizing = None;
                cx.notify();
            }
        })
        .detach();
        let focus = cx.focus_handle();
        let input_focus = name_input.read(cx).focus_handle(cx);
        input_focus.focus(window, cx);
        self.customizing = Some(ComputerCustomize {
            key,
            default_name,
            identity,
            at,
            name_input,
            focus,
        });
        cx.notify();
    }

    fn sync_customize_name(&mut self, cx: &mut Context<Self>) {
        let Some(sheet) = self.customizing.as_mut() else {
            return;
        };
        let typed = sheet.name_input.read(cx).text().trim().to_owned();
        let custom_name = if typed.is_empty() || typed == sheet.default_name {
            None
        } else {
            Some(typed)
        };
        if sheet.identity.name != custom_name {
            sheet.identity.name = custom_name;
            let key = sheet.key.clone();
            let identity = sheet.identity.clone();
            self.sessions
                .update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        }
    }

    fn set_customize_shape(&mut self, shape: ComputerShape, cx: &mut Context<Self>) {
        let Some(sheet) = self.customizing.as_mut() else {
            return;
        };
        if sheet.identity.shape == shape {
            return;
        }
        sheet.identity.shape = shape;
        let key = sheet.key.clone();
        let identity = sheet.identity.clone();
        self.sessions
            .update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    fn set_customize_color(&mut self, color: u32, cx: &mut Context<Self>) {
        let Some(sheet) = self.customizing.as_mut() else {
            return;
        };
        if sheet.identity.color == color {
            return;
        }
        if sheet.identity.banner
            == Some(crate::ui::components::ComputerBanner::Color {
                color: sheet.identity.color,
            })
        {
            sheet.identity.banner = Some(crate::ui::components::ComputerBanner::Color { color });
        }
        if sheet.identity.banner_color == Some(sheet.identity.color) {
            sheet.identity.banner_color = None;
        }
        sheet.identity.color = color;
        let key = sheet.key.clone();
        let identity = sheet.identity.clone();
        self.sessions
            .update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    fn set_customize_banner(&mut self, banner: ComputerBanner, cx: &mut Context<Self>) {
        let Some(sheet) = self.customizing.as_mut() else {
            return;
        };
        if sheet.identity.banner == Some(banner) && sheet.identity.banner_color.is_none() {
            return;
        }
        sheet.identity.set_banner(banner);
        let key = sheet.key.clone();
        let identity = sheet.identity.clone();
        self.sessions
            .update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    pub(super) fn render_customize_sheet(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let sheet = self.customizing.as_ref()?;
        let t = cx.palette();
        let current_shape = sheet.identity.shape;
        let current_color = sheet.identity.color;
        let tile_bg = if t.dark {
            theme::alpha(t.text, visuals::tints().mark_preview)
        } else {
            theme::mix(t.sidebar, t.canvas, visuals::tints().mark_preview_surface)
        };
        let tile_hover = t.hover;
        let tile_selected = t.selected;

        // Compact 6×2 Hall-of-Fame unified flat shape grid (`v1.html` Direction B).
        let mut shape_rows = v_flex().w_full().gap(px(visuals::spacing().compact));
        for chunk in ComputerShape::ALL.chunks(6) {
            let mut row = h_flex().w_full().gap(px(visuals::spacing().compact));
            for &shape in chunk {
                let selected = shape == current_shape;
                let border_color = if selected {
                    t.text
                } else {
                    theme::fade(t.border, 0.)
                };
                row = row.child(
                    div()
                        .id(SharedString::from(format!("computer-shape-{}", shape.id())))
                        .debug_selector(move || format!("computer-shape-{}", shape.id()))
                        .flex_1()
                        .h(px(34.))
                        .rounded(px(visuals::corners().field))
                        .bg(if selected { tile_selected } else { tile_bg })
                        .border(px(if selected { 1.5 } else { 1. }))
                        .border_color(border_color)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(if selected { tile_selected } else { tile_hover }))
                        .tooltip(tooltip(tr(shape.label_key())))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.set_customize_shape(shape, cx);
                        }))
                        .child(
                            ComputerMark::new(shape, current_color)
                                .size(20.)
                                .still(true),
                        ),
                );
            }
            shape_rows = shape_rows.child(row);
        }

        // 8 color swatches matching `v2.html`.
        let mut swatches = h_flex()
            .w_full()
            .gap(px(visuals::spacing().normal))
            .items_center();
        for (idx, &hex) in COMPUTER_COLORS.iter().enumerate() {
            let selected = hex == current_color;
            let ring_color = if selected {
                t.text
            } else {
                theme::fade(t.text, 0.)
            };
            swatches = swatches.child(
                div()
                    .id(("computer-color", idx))
                    .debug_selector(move || format!("computer-color-{idx}"))
                    .size(px(visuals::sidebar().swatch))
                    .rounded_full()
                    .p(px(visuals::spacing().micro))
                    .border(px(1.5))
                    .border_color(ring_color)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(theme::clickable_cursor())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.set_customize_color(hex, cx);
                    }))
                    .child(
                        div()
                            .size(px(visuals::sidebar().swatch_fill))
                            .rounded_full()
                            .bg(theme::computer_mark_body(hex, t.dark)),
                    ),
            );
        }

        let hosted = sheet.key != "local";
        let resolved_banner = sheet.identity.resolved_banner(&sheet.key, hosted);
        let active_livery = resolved_banner.livery_spec();
        let preview_seed = active_livery
            .map(|s| s.seed)
            .unwrap_or_else(|| resolve_machine_livery(&sheet.key, None, None).seed);

        let hover_ring = theme::alpha(t.text, visuals::tints().mark_hover);
        let neutral_tile_bg = theme::mix(t.text, t.canvas, visuals::tints().neutral_tile);
        let banner_options: [Option<LiveryFamily>; 7] = [
            None,
            Some(LiveryFamily::Camo),
            Some(LiveryFamily::Stars),
            Some(LiveryFamily::Tartan),
            Some(LiveryFamily::Topo),
            Some(LiveryFamily::Crackle),
            Some(LiveryFamily::Signal),
        ];
        let mut livery_rows = v_flex().w_full().gap(px(visuals::spacing().inline));
        for chunk in banner_options.chunks(4) {
            let mut row = h_flex().w_full().gap(px(visuals::spacing().inline));
            for &opt in chunk {
                let (id, sel, label, selected, target, swatch_inner): (
                    SharedString,
                    SharedString,
                    &'static str,
                    bool,
                    ComputerBanner,
                    AnyElement,
                ) = match opt {
                    None => (
                        "computer-livery-none".into(),
                        "computer-livery-none".into(),
                        tr("puppytwo.computer.bannerColorNone"),
                        resolved_banner == ComputerBanner::Neutral,
                        ComputerBanner::Neutral,
                        div()
                            .w_full()
                            .h(px(24.))
                            .rounded(px(visuals::corners().control))
                            .bg(neutral_tile_bg)
                            .into_any_element(),
                    ),
                    Some(family) => {
                        let fk = family.key();
                        let s = SharedString::from(format!("computer-livery-{fk}"));
                        (
                            s.clone(),
                            s,
                            tr(family.label_key()),
                            active_livery.is_some_and(|spec| spec.family == family),
                            ComputerBanner::Livery {
                                family,
                                seed: preview_seed,
                            },
                            div()
                                .w_full()
                                .h(px(24.))
                                .rounded(px(visuals::corners().control))
                                .overflow_hidden()
                                .child(
                                    LiverySurface::new(LiverySpec {
                                        family,
                                        seed: preview_seed,
                                    })
                                    .rounded(5.)
                                    .preview_mode(true),
                                )
                                .into_any_element(),
                        )
                    }
                };
                let ring_color = if selected {
                    t.text
                } else {
                    theme::fade(t.border, 0.0)
                };
                row = row.child(
                    v_flex()
                        .id(id)
                        .debug_selector(move || sel.to_string())
                        .flex_1()
                        .min_w_0()
                        .gap(px(visuals::spacing().mark))
                        .items_center()
                        .cursor(theme::clickable_cursor())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.set_customize_banner(target, cx);
                        }))
                        .child(
                            div()
                                .w_full()
                                .p(px(visuals::spacing().micro))
                                .rounded(px(visuals::corners().field))
                                .border(px(1.5))
                                .border_color(ring_color)
                                .when(!selected, |d| d.hover(move |s| s.border_color(hover_ring)))
                                .child(swatch_inner),
                        )
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_size(px(visuals::labels().micro))
                                .line_height(px(visuals::lines().meta))
                                .font_weight(if selected {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if selected { t.text } else { t.muted })
                                .child(label),
                        ),
                );
            }
            for _ in chunk.len()..4 {
                row = row.child(div().flex_1().min_w_0());
            }
            livery_rows = livery_rows.child(row);
        }

        let reroll_button = active_livery.map(|spec| {
            let next_seed = reroll_livery_seed(spec.seed);
            h_flex()
                .id("computer-livery-reroll")
                .debug_selector(|| "computer-livery-reroll".into())
                .h(px(20.))
                .px(px(visuals::spacing().inline))
                .gap(px(visuals::spacing().tight))
                .items_center()
                .rounded(px(visuals::corners().control))
                .border_1()
                .border_color(t.border_subtle)
                .text_size(px(visuals::labels().detail))
                .text_color(t.muted)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.set_customize_banner(
                        ComputerBanner::Livery {
                            family: spec.family,
                            seed: next_seed,
                        },
                        cx,
                    );
                }))
                .child(
                    Icon::new("refresh-cw")
                        .with_size(px(visuals::sidebar().refresh_icon))
                        .stroke(visuals::sidebar().action_stroke),
                )
                .child(tr("puppytwo.computer.bannerReroll"))
        });

        let card = SurfaceFrame::menu("agent-sidebar-customize-sheet")
            .debug_selector(|| "agent-sidebar-customize-sheet".into())
            .radius(12.)
            .w(px(292.))
            .p(px(visuals::components().sidebar.customization))
            .absorb_mouse_down()
            .track_focus(&sheet.focus)
            .on_action(cx.listener(|s, _: &Escape, _, cx| {
                s.customizing = None;
                cx.notify();
            }))
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.customizing = None;
                cx.notify();
            }))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(visuals::spacing().section))
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(visuals::spacing().section))
                            .items_center()
                            .child(
                                ComputerMark::from_identity(&sheet.identity)
                                    .size(42.)
                                    .still(true),
                            )
                            .child(div().flex_1().min_w_0().child(sheet.name_input.clone())),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(visuals::spacing().inline))
                            .child(
                                div()
                                    .text_size(px(theme::ty().left.meta))
                                    .text_color(t.muted)
                                    .child(tr("puppytwo.computer.looksLike")),
                            )
                            .child(shape_rows),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(visuals::spacing().inline))
                            .child(
                                div()
                                    .text_size(px(theme::ty().left.meta))
                                    .text_color(t.muted)
                                    .child(tr("puppytwo.computer.color")),
                            )
                            .child(swatches),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(visuals::spacing().inline))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(visuals::spacing().inline))
                                    .child(
                                        h_flex()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(visuals::spacing().inline))
                                            .child(
                                                div()
                                                    .text_size(px(theme::ty().left.meta))
                                                    .text_color(t.muted)
                                                    .child(tr("puppytwo.computer.bannerColor")),
                                            )
                                            .children(active_livery.map(|spec| {
                                                div()
                                                    .font_family(theme::mono())
                                                    .text_size(px(visuals::labels().detail))
                                                    .text_color(t.subtle)
                                                    .child(format_livery_serial(spec.seed))
                                            })),
                                    )
                                    .children(reroll_button),
                            )
                            .child(livery_rows),
                    ),
            );

        Some(
            deferred(
                Positioner::corner(Anchor::TopLeft, point(sheet.at.x + px(8.), sheet.at.y))
                    .margin(px(12.))
                    .child(card),
            )
            .with_priority(POPUP_PRIORITY)
            .into_any_element(),
        )
    }
}
