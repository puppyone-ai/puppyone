//! The native surface remains the single owner of grid geometry, selection,
//! input and the process. A wallpaper sits below the cell paint pass.
use super::*;
use crate::features::ui_templates as parts;
use crate::theme::visuals;
use crate::ui::components::Icon;
use gpui_kit::component::Sizable as _;
use po_ui_templates::surface::Slot;
use std::sync::Arc;

impl TerminalView {
    pub(in crate::features::terminal) fn editing(&self) -> bool {
        !self.marked.is_empty() || self.selecting || self.thumb_drag.is_some()
    }
    pub(in crate::features::terminal) fn apply_skin(
        &mut self,
        skin: Arc<Skin>,
        title: &str,
        allow: bool,
        cx: &mut Context<Self>,
    ) {
        if Arc::ptr_eq(&self.skin, &skin) && self.item_title == title && self.allow_new == allow {
            return;
        }
        self.skin = skin;
        self.item_title = title.to_owned();
        self.allow_new = allow;
        cx.notify();
    }
    pub(super) fn terminal_palette(&self, mut theme: Theme) -> Theme {
        let layout = self.skin.layout(Region::TerminalTheme);
        if let Some(c) = self.skin.root(Region::Terminal).paint.background.map(rgba) {
            // Cell inverse and input method text always need an opaque ground.
            if c.a == 1. {
                theme.canvas = c;
                theme.terminal_bg = c;
            }
        }
        if let Some(c) = layout.root.paint.ink().map(rgba) {
            theme.terminal_fg = c
        }
        if let Some(opts) = layout.metrics.terminal.as_ref() {
            if let Some(c) = opts.selection.map(rgba) {
                theme.terminal_selection = c;
                theme.terminal_selection_inactive = crate::theme::alpha(c, c.a * 0.6);
            }
            if let Some(palette) = opts.ansi {
                theme.ansi = palette.map(rgba);
            }
            if let Some(c) = opts.cursor.map(rgba) {
                theme.terminal_cursor = c
            }
        }
        theme
    }

    pub(super) fn render_terminal_page(
        &self,
        frame: Div,
        surface: AnyElement,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let root = self.skin.root(Region::Terminal);
        let frame = root
            .paint
            .without_background()
            .apply(frame, false)
            .when(root.slot == Slot::Row, |d| d.flex_row())
            .gap(px(root.gap_px() as f32))
            .bg(ground(t))
            .children(self.skin.background(Region::Terminal));
        let new_terminal = |cx: &Context<Self>| {
            gpui_kit::base::Button::new("template-add-terminal")
                .debug_selector(|| "template-add-terminal".into())
                .accessibility_label(tr("terminal.launcher.shell.name"))
                .size(px(visuals::terminal().add_button))
                .flex()
                .items_center()
                .justify_center()
                .child("+")
                .cursor_pointer()
                .on_click(cx.listener(|s, _, _, cx| {
                    cx.stop_propagation();
                    let view = cx.entity_id();
                    if let Some(bench) = s.bench.as_ref() {
                        let _ = bench.update(cx, |b, cx| b.request_terminal_beside(view, cx));
                    }
                }))
        };
        if let Some(render) = self.skin.regions.terminal {
            let (rows, columns) = self.parser.screen().size();
            let mut ui = po_ui_templates::native::TerminalUi {
                inks: parts::inks(t),
                rows,
                columns,
                title: if self.title.is_empty() {
                    self.item_title.clone()
                } else {
                    self.title.clone()
                }
                .into(),
                status: tr(self.status().label_key()).into(),
                grid: Some(surface),
                new_terminal: (self.allow_new && self.bench.is_some())
                    .then(|| new_terminal(cx).into_any_element()),
            };
            return frame.child(render(&mut ui)).children(ui.grid);
        }
        let mut grid = Some(surface);
        let children = parts::children(root, |n| {
            Some(match n.slot {
                Slot::TerminalGrid => {
                    let surface = grid.take()?;
                    if n.paint == Default::default() {
                        surface
                    } else {
                        n.paint
                            .apply(
                                v_flex().flex_1().min_w_0().min_h_0().overflow_hidden(),
                                false,
                            )
                            .child(surface)
                            .into_any_element()
                    }
                }
                Slot::TerminalTitle => parts::label(
                    n,
                    if self.title.is_empty() {
                        self.item_title.clone()
                    } else {
                        self.title.clone()
                    },
                ),
                Slot::ShellIcon => parts::decorate(
                    n,
                    Icon::new("terminal")
                        .with_size(px(n
                            .paint
                            .width_px()
                            .map(f32::from)
                            .unwrap_or(visuals::terminal().icon)))
                        .color(n.paint.ink().map(rgba).unwrap_or(t.terminal_fg))
                        .into_any_element(),
                ),
                Slot::TerminalStatus => parts::label(n, tr(self.status().label_key())),
                Slot::Dimensions => {
                    let (rows, cols) = self.parser.screen().size();
                    parts::label(n, format!("{cols} × {rows}"))
                }
                Slot::NewTerminal if self.allow_new && self.bench.is_some() => {
                    let add = new_terminal(cx);
                    n.paint.apply(add, false).into_any_element()
                }
                _ => return None,
            })
        });
        frame.children(children)
    }
}
