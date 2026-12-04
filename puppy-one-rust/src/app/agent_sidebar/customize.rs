//! Right-click computer customization sheet (`ade-computer-identity/v2.html`):
//! live 44px preview, editable display name, 4×2 shape grid, and 8 color swatches.
//! Changes apply immediately to the sidebar and persist in `Sessions::Library`.
use super::*;
use crate::app::command::Escape;
use crate::ui::components::{
    COMPUTER_COLORS, ComputerIdentity, ComputerMark, ComputerShape, SurfaceFrame, tooltip,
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
        sheet.identity.color = color;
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
            theme::alpha(t.text, 0.05)
        } else {
            theme::mix(t.sidebar, t.canvas, 0.55)
        };
        let tile_hover = t.hover;
        let tile_selected = t.selected;

        // 4×3 Hall-of-Fame unified flat shape grid (`v1.html` Direction B).
        let mut shape_rows = v_flex().w_full().gap(px(6.));
        for chunk in ComputerShape::ALL.chunks(4) {
            let mut row = h_flex().w_full().gap(px(6.));
            for &shape in chunk {
                let selected = shape == current_shape;
                let border_color = if selected {
                    t.text
                } else {
                    theme::fade(t.border, 0.)
                };
                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "computer-shape-{}",
                            shape.id()
                        )))
                        .debug_selector(move || format!("computer-shape-{}", shape.id()))
                        .flex_1()
                        .h(px(38.))
                        .rounded(px(8.))
                        .bg(if selected { tile_selected } else { tile_bg })
                        .border(px(if selected { 1.5 } else { 1. }))
                        .border_color(border_color)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| {
                            s.bg(if selected { tile_selected } else { tile_hover })
                        })
                        .tooltip(tooltip(tr(shape.label_key())))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.set_customize_shape(shape, cx);
                        }))
                        .child(
                            ComputerMark::new(shape, current_color)
                                .size(24.)
                                .still(true),
                        ),
                );
            }
            shape_rows = shape_rows.child(row);
        }

        // 8 color swatches matching `v2.html`.
        let mut swatches = h_flex().w_full().gap(px(8.)).items_center();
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
                    .size(px(26.))
                    .rounded_full()
                    .p(px(2.))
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
                            .size(px(19.))
                            .rounded_full()
                            .bg(theme::computer_mark_body(hex, t.dark)),
                    ),
            );
        }

        let card = SurfaceFrame::menu("agent-sidebar-customize-sheet")
            .debug_selector(|| "agent-sidebar-customize-sheet".into())
            .radius(12.)
            .w(px(292.))
            .p(px(14.))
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
                    .gap(px(12.))
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(12.))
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
                            .gap(px(6.))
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
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(theme::ty().left.meta))
                                    .text_color(t.muted)
                                    .child(tr("puppytwo.computer.color")),
                            )
                            .child(swatches),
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
