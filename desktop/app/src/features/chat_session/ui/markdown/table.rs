//! Frameless, editorial GFM tables: horizontal hairlines between rows only (no
//! outer box, no vertical rules, no header or zebra fills), content-sized
//! columns, muted small headers, automatic right-alignment for numeric columns,
//! and keyboard-focusable horizontal scroll when a wide table overflows.
use super::*;

/// Content-driven table column layout: columns take their natural width rather
/// than stretching small two-column tables across the whole 680px answer. Very
/// narrow tables gently lift to a calm minimum floor (~48%, capped at 320px) so
/// columns breathe without creating a giant empty gap; wide tables keep their
/// full natural width and scroll horizontally.
pub(super) fn column_widths(maxima: &[f32], available: f32) -> Vec<f32> {
    let total: f32 = maxima.iter().sum();
    if total <= 0. {
        return maxima.to_vec();
    }
    let min_floor = (available * 0.50).min(320.).min(available);
    if total >= min_floor {
        return maxima.to_vec();
    }
    let extra = min_floor - total;
    maxima.iter().map(|m| m + extra * m / total).collect()
}

/// The arrows scroll a focused table this far (Chromium's line step).
const ARROW_STEP: f32 = 40.;

/// The viewport's own keyboard focus and axis-locked horizontal scroll state.
struct Viewport {
    focus: FocusHandle,
    scroll: crate::ui::scroll_axis::HorizontalScrollState,
}

/// `style="text-align: …"` of a column.
pub(super) fn text_align(align: Align) -> Option<TextAlign> {
    match align {
        Align::None => None,
        Align::Left => Some(TextAlign::Left),
        Align::Center => Some(TextAlign::Center),
        Align::Right => Some(TextAlign::Right),
    }
}

/// Returns true when a trimmed table cell reads as a numeric value (`9`, `35`,
/// `$12.50`, `+42%`, `-3.4`, `1,024`) so unaligned numeric columns automatically
/// right-align.
pub(super) fn is_numeric_cell(raw: &str) -> bool {
    let text = raw.trim();
    if text.is_empty() {
        return false;
    }
    let mut has_digit = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            has_digit = true;
        } else if !matches!(
            ch,
            ',' | '.' | '%' | '+' | '-' | '−' | '$' | '€' | '£' | '¥' | '~' | '≈' | ' ' | '×'
        ) {
            return false;
        }
    }
    has_digit
}

pub(super) fn table(
    head: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    align: &[Align],
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let t = cx.t;
    let a = super::super::theme::AgentTheme::new(&t);
    let body_size = theme::ty().left.content;
    let body_line = body_size * 1.5;
    let header_size = theme::ty().right.code;
    let header_line = header_size * 1.45;
    let columns = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));

    // Auto right-align columns whose body cells are purely numeric when the
    // author did not set an explicit Markdown alignment (`Align::None`).
    let mut resolved_align: Vec<Option<TextAlign>> = (0..columns)
        .map(|c| align.get(c).copied().and_then(text_align))
        .collect();
    for (c, slot) in resolved_align.iter_mut().enumerate() {
        if slot.is_some() || rows.is_empty() {
            continue;
        }
        let mut saw_non_empty = false;
        let mut all_numeric = true;
        for row in rows {
            if let Some(cell) = row.get(c) {
                let text = plain(cell);
                if !text.trim().is_empty() {
                    saw_non_empty = true;
                    if !is_numeric_cell(&text) {
                        all_numeric = false;
                        break;
                    }
                }
            }
        }
        if saw_non_empty && all_numeric {
            *slot = Some(TextAlign::Right);
        }
    }

    // Measure natural column widths once per table/typography tier via the L2
    // cache so scrolling and redraws skip per-cell CoreText `shape_line`.
    let font_family = crate::theme::sans();
    let scale_factor = cx.window.scale_factor();
    let maxima = cache::cached_table_maxima(
        head,
        rows,
        columns,
        font_family,
        header_size,
        body_size,
        scale_factor,
        cx.streaming_ephemeral,
        |head_plain, rows_plain| {
            let fallbacks = Some(crate::ui::fonts::fallbacks(
                crate::typography::fonts::Category::Sans,
            ));
            let header_font = Font {
                family: font_family.into(),
                weight: FontWeight::MEDIUM,
                fallbacks: fallbacks.clone(),
                ..Font::default()
            };
            let body_font = Font {
                family: font_family.into(),
                weight: FontWeight::NORMAL,
                fallbacks,
                ..Font::default()
            };
            let measure = |text: &str, size: f32, font: &Font, window: &mut Window| -> f32 {
                let run = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                f32::from(
                    window
                        .text_system()
                        .shape_line(text.to_owned().into(), px(size), &[run], None)
                        .width,
                )
            };
            let mut maxima = vec![0f32; columns];
            for (c, cell) in head_plain.iter().enumerate() {
                let gutter = if c + 1 == columns { 4. } else { 22. };
                maxima[c] = maxima[c].max(
                    measure(cell, header_size, &header_font, cx.window).clamp(44., 280.) + gutter,
                );
            }
            for row in rows_plain {
                for (c, cell) in row.iter().enumerate() {
                    let gutter = if c + 1 == columns { 4. } else { 22. };
                    maxima[c] = maxima[c].max(
                        measure(cell, body_size, &body_font, cx.window).clamp(44., 280.) + gutter,
                    );
                }
            }
            maxima
        },
    );

    let widths = column_widths(&maxima, cx.width);
    let cell = |content: AnyElement, width: f32, last_col: bool, last_row: bool, header: bool| {
        div()
            .w(px(width))
            .flex_shrink_0()
            .pr(px(if last_col { 0. } else { 18. }))
            .pt(px(if header { 0. } else { 7. }))
            .pb(px(if header { 6. } else { 7. }))
            .when(!last_row, |d| d.border_b_1().border_color(a.border_subtle))
            .child(content)
    };

    let mut all_rows: Vec<(Vec<Vec<Inline>>, bool)> = vec![];
    if !head.is_empty() {
        all_rows.push((head.to_vec(), true));
    }
    all_rows.extend(rows.iter().map(|r| (r.clone(), false)));
    let row_count = all_rows.len();

    let total_width = widths.iter().take(columns).sum::<f32>();
    let overflows = total_width > cx.width + 0.5;
    let mut grid = div()
        .debug_selector(|| "agent-markdown-table-grid".into())
        .flex_none()
        .w(px(total_width))
        .flex()
        .flex_col();
    for (r, (cells, header)) in all_rows.iter().enumerate() {
        let mut row = div().flex().items_start();
        for (c, &width) in widths.iter().enumerate().take(columns) {
            let inlines = cells.get(c).cloned().unwrap_or_default();
            let (size, line, weight) = if *header {
                (header_size, header_line, FontWeight::MEDIUM)
            } else {
                (body_size, body_line, FontWeight::NORMAL)
            };
            let prev_ink = cx.ink_override;
            if *header {
                cx.ink_override = Some(a.text_subtle);
            }
            cx.align = resolved_align.get(c).copied().flatten();
            cx.join_before = if c == 0 { "\n" } else { "\t" };
            let content = rich(
                &inlines,
                false,
                weight,
                size,
                line,
                cx,
                &format!("{path}.{r}.{c}"),
            );
            cx.align = None;
            cx.ink_override = prev_ink;
            cx.join_before = "\n";
            row = row.child(cell(
                content,
                width,
                c + 1 == columns,
                r + 1 == row_count,
                *header,
            ));
        }
        grid = grid.child(row);
    }

    let id = SharedString::from(format!("{}:{path}:table", cx.key));
    let viewport = cx
        .window
        .use_keyed_state(id.clone(), cx.app, |_, cx| Viewport {
            focus: cx.focus_handle().tab_stop(true),
            scroll: crate::ui::scroll_axis::HorizontalScrollState::new(),
        })
        .read(cx.app);
    let (focus, scroll) = (viewport.focus.clone(), viewport.scroll.clone());
    scroll.set_known_widths(cx.width, total_width);
    let offset_x = if overflows {
        scroll.offset_x()
    } else {
        scroll.reset();
        0.
    };
    let scroll_for_keys = scroll.clone();
    let on_hscroll_keys = cx.on_horizontal_scroll.clone();
    let on_hscroll_wheel = cx.on_horizontal_scroll.clone();
    let scroll_latch = cx.scroll_latch.clone();
    let scrollbar = overflows
        .then(|| {
            crate::ui::scroll_axis::horizontal_scrollbar_overlay(
                SharedString::from(format!("{}:{path}:table-scrollbar", cx.key)),
                scroll.clone(),
            )
        })
        .flatten();

    // Only wide overflowing tables participate in keyboard + axis-locked
    // horizontal scroll; vertical gestures stay 100% with the transcript.
    div()
        .id(id)
        .debug_selector(|| "agent-markdown-table-scroll".into())
        .relative()
        .w_full()
        .overflow_hidden()
        .when(overflows, |d| {
            d.track_focus(&focus)
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    let delta = match e.keystroke.key.as_str() {
                        "left" => -ARROW_STEP,
                        "right" => ARROW_STEP,
                        _ => return,
                    };
                    cx.stop_propagation();
                    if scroll_for_keys.set_offset_x(scroll_for_keys.offset_x() + delta) {
                        if let Some(cb) = &on_hscroll_keys {
                            cb(window, cx);
                        } else {
                            window.refresh();
                        }
                    }
                })
        })
        .child(div().relative().left(px(-offset_x)).child(grid))
        .when(overflows, |d| {
            d.child(crate::ui::scroll_axis::horizontal_wheel_overlay(
                scroll,
                scroll_latch,
                move |window, cx| {
                    if let Some(cb) = &on_hscroll_wheel {
                        cb(window, cx);
                    } else {
                        window.refresh();
                    }
                },
            ))
        })
        .children(scrollbar)
        .into_any_element()
}
