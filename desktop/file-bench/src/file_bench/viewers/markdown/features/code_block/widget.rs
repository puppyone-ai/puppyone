//! The code block widget (features/code-block/codeBlockWidget.ts,
//! markdown-code-widgets.css): `.cm-md-code-widget` keeps the block rhythm
//! as padding (gap before / after); `.cm-md-code-panel` is the rounded
//! surface; the code text (`white-space: pre`, panel padding, code line
//! height, `min-height: 44px`) is a Kit code leaf over the fence's code
//! lines, so the source stays the one document.
//!
//! Horizontal overflow uses [`crate::ui::scroll_axis::HorizontalScrollState`]
//! paired with the document's shared [`crate::ui::scroll_axis::ScrollGestureLatch`]
//! instead of bare `.overflow_x_scroll()`, guaranteeing vertical document
//! scrolls and macOS momentum NEVER slide wide code blocks sideways.
use super::{CodeBlock, highlight, layout, style::CodeBlockStyle};
use crate::{
    file_bench::{
        engines::view::{
            style::TextStyle,
            widget::{BlockWidget, WidgetCx},
        },
        viewers::markdown::{shared::widgets::ring, style::BlockStyle},
    },
    ui::scroll_axis::{
        HorizontalScrollState, horizontal_scrollbar_overlay, horizontal_wheel_overlay,
    },
};
use gpui::{prelude::*, *};
use std::ops::Range;

pub struct CodeBlockWidget {
    block: CodeBlock,
    style: CodeBlockStyle,
    chrome: BlockStyle,
    text: TextStyle,
}

impl CodeBlockWidget {
    pub fn new(block: &CodeBlock, style: &CodeBlockStyle, chrome: &BlockStyle) -> Self {
        Self {
            block: block.clone(),
            style: style.clone(),
            chrome: chrome.clone(),
            text: style.text(),
        }
    }
}

impl BlockWidget for CodeBlockWidget {
    fn surface_inset(&self) -> f32 {
        self.style.gap_before
    }

    fn estimate_height(&self, _lines: Range<usize>, _width: f32) -> f32 {
        let s = &self.style;
        let p = s.padding;
        let code_height = self.block.code_lines.max(1) as f32 * self.text.line_height_px();
        layout::heights(p.top, p.bottom, code_height, s.gap_before, s.gap_after).1
    }

    fn render(&self, cx: &mut WidgetCx) -> crate::file_bench::engines::view::widget::BlockLayout {
        let (top, width) = (cx.top, cx.width);
        let s = &self.style;
        let p = s.padding;
        let panel_top = top + s.gap_before;
        let inner = (width - p.left - p.right).max(0.);
        let longest_line = cx
            .render
            .doc
            .slice_cow(self.block.code.clone())
            .split('\n')
            .max_by_key(|line| line.chars().count())
            .unwrap_or("")
            .to_owned();
        let line_w = if (longest_line.chars().count() as f32 * self.text.size) > inner {
            cx.render.plain_extent(&longest_line, &self.text, None).1
        } else {
            0.
        };
        let content_width = (p.left + line_w.ceil() + p.right).max(width);
        let code_inner = (content_width - p.left - p.right).max(inner);
        let (language, syntax) = (self.block.language.clone(), &s.syntax);
        let (code, code_height) = cx.render.code(
            self.block.code.clone(),
            &self.text,
            layout::tab_size(&self.block.language),
            panel_top,
            p.left,
            p.top,
            code_inner,
            |text| highlight::highlight(text, &language, syntax),
        );
        let (panel_height, height) =
            layout::heights(p.top, p.bottom, code_height, s.gap_before, s.gap_after);

        let scroll_state = cx.with_widget_state::<HorizontalScrollState, _>(|st| {
            st.set_known_widths(width, content_width);
            st.clone()
        });
        let overflows_x = content_width > width + 0.5;
        let offset_x = if overflows_x {
            scroll_state.offset_x()
        } else {
            scroll_state.reset();
            0.
        };
        let view_for_scroll = cx.render.view.clone();
        let scroll_latch = cx.render.scroll_latch.clone();
        let scrollbar = overflows_x
            .then(|| horizontal_scrollbar_overlay(cx.id("code-scrollbar"), scroll_state.clone()))
            .flatten();

        let scroller = div()
            .id(cx.id("code-scroll"))
            .debug_selector(|| "md-code-scroll".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .debug_selector(|| "md-code-scroll-content".into())
                    .relative()
                    .left(px(-offset_x))
                    .w(px(content_width))
                    .h(px(panel_height))
                    .child(code),
            )
            .when(overflows_x, |d| {
                d.child(horizontal_wheel_overlay(
                    scroll_state.clone(),
                    scroll_latch,
                    move |_, cx| {
                        let _ = view_for_scroll.update(cx, |_, cx| cx.notify());
                    },
                ))
            })
            .children(scrollbar);

        let focused = cx.state.focus_within();
        let panel_state = if focused {
            "md-code-panel:focused"
        } else {
            "md-code-panel:resting"
        };
        let panel = div()
            .debug_selector(move || panel_state.into())
            .absolute()
            .left_0()
            .top_0()
            .w(px(width))
            .h(px(panel_height))
            .rounded(px(s.radius))
            .bg(if focused {
                crate::file_bench::tokens::over(s.focus_background, s.background)
            } else {
                s.background
            })
            .overflow_hidden()
            .child(scroller);
        // `box-shadow: 0 0 0 2px var(--cm-md-block-current-ring)`: the
        // selected ring when the selection covers the block, the hover ring
        // while hovered or focused within.
        let c = &self.chrome;
        let size = (width, panel_height);
        let current = if cx.state.selected {
            Some(c.selected_ring)
        } else if cx.state.focus_within() {
            Some(c.hover_ring)
        } else {
            None
        };
        let frame = match current {
            Some(color) => ring::ring(size, s.radius, c.ring_width, color),
            None => {
                let hover = c.hover_ring;
                ring::outline(size, s.radius, c.ring_width)
                    .group_hover("md-code-panel", move |st| st.border_color(hover))
            }
        };
        // The panel clips its code; the ring sits outside it, both in the
        // hover group.
        let surface = div()
            .absolute()
            .left_0()
            .top(px(s.gap_before))
            .w(px(width))
            .h(px(panel_height))
            .group("md-code-panel")
            .child(panel)
            .child(frame);
        crate::file_bench::engines::view::widget::BlockLayout::fixed(
            cx.block_box(height).child(surface).into_any_element(),
            height,
        )
    }
}
