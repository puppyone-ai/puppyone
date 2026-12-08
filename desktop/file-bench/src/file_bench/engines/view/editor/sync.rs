//! Decoration layer synchronization, document snapshot sharing, Kit render
//! context caching, and caret blink timer (`TA-11`, `TA-14`).
use super::{BLINK, DocDecoKey, EditorView, RevealDecoKey};
use crate::file_bench::engines::{
    text::buffer::Buffer,
    view::{
        decoration::{Block, LayeredDecorations},
        extension::DecorateInput,
        style,
        widget::BlockId,
    },
};
use gpui::{ClickEvent, Context, HighlightStyle, Hsla, MouseButton, rems, transparent_black};
use gpui_kit::base::text::{TextViewStyle, editor_host::RenderContext};
use std::{collections::HashSet, rc::Rc};

impl EditorView {
    /// Synchronise Document Layer and Reveal Layer decorations (`TA-11`).
    pub(in crate::file_bench::engines::view) fn sync_decorations(&mut self, focused: bool) {
        if focused != self.focused_before {
            self.focused_before = focused;
            self.extensions
                .selection_changed(&self.state, focused, self.pointer.drag.is_some());
        }
        let s = self.state.selection;
        let effective_inset = self.effective_chrome_inset();
        let inset_bits = effective_inset.to_bits();

        if self.extensions.supports_layered_decorations() {
            let doc_key = DocDecoKey {
                revision: self.state.revision,
                dark: self.dark,
                extension: self.extensions.document_decoration_key(),
                chrome_inset: inset_bits,
            };
            if self.caches.doc_deco_key != Some(doc_key) {
                if effective_inset == 0. {
                    // Release our extra Rc handles before calling `decorate_document`
                    // so extensions retaining `Rc<Decorations>` see `strong_count == 1`
                    // and can move `blocks` in O(1) without cloning the whole vector.
                    self.caches.decorations = LayeredDecorations::default();
                    self.caches.doc_layer = Rc::default();
                }
                let raw = self.extensions.decorate_document(&self.state, self.dark);
                let doc_layer = if effective_inset != 0. {
                    let mut adjusted = (*raw).clone();
                    adjusted.surface.content.top += effective_inset;
                    Rc::new(adjusted)
                } else {
                    raw
                };
                // Evict transient widget state for unmounted blocks (`TA-14`).
                {
                    let mut store = self.caches.widget_states.borrow_mut();
                    if !store.is_empty() {
                        if let Some(sp) = &doc_layer.splice {
                            store.remove_ids(&sp.removed_widget_ids);
                        } else {
                            let live: HashSet<BlockId> = doc_layer
                                .blocks
                                .iter()
                                .filter_map(|b| match b.block_id() {
                                    Some(id) => Some(id),
                                    None => match b {
                                        Block::Line { line, style }
                                            if style.embed.is_some()
                                                && *line < self.state.doc.line_count() =>
                                        {
                                            Some(BlockId::for_line_embed(
                                                self.state.doc.line_range(*line).start,
                                                self.state.revision,
                                            ))
                                        }
                                        _ => None,
                                    },
                                })
                                .collect();
                            store.retain_live(&live);
                        }
                    }
                }
                self.caches.doc_layer = doc_layer;
                self.caches.doc_deco_key = Some(doc_key);
                self.caches.reveal_deco_key = None;
                self.caches.doc_layer_rebuilds += 1;
            }

            let reveal_key = RevealDecoKey {
                revision: self.state.revision,
                selection: (s.anchor, s.head),
                focused,
                selecting: self.pointer.drag.is_some(),
                reveal: self.extensions.reveal_decoration_key(),
                legacy_dark: self.dark,
                legacy_ext: doc_key.extension,
                legacy_inset: inset_bits,
            };
            if self.caches.reveal_deco_key != Some(reveal_key) {
                let input = DecorateInput {
                    state: &self.state,
                    focused,
                    pointer_selecting: self.pointer.drag.is_some(),
                    dark: self.dark,
                };
                let reveal = self
                    .extensions
                    .decorate_reveal(&input, &self.caches.doc_layer);
                self.caches.decorations =
                    LayeredDecorations::new(self.caches.doc_layer.clone(), reveal);
                self.caches.reveal_deco_key = Some(reveal_key);
            }
        } else {
            let legacy_ext = self.extensions.document_decoration_key();
            let reveal_key = RevealDecoKey {
                revision: self.state.revision,
                selection: (s.anchor, s.head),
                focused,
                selecting: self.pointer.drag.is_some(),
                reveal: 0,
                legacy_dark: self.dark,
                legacy_ext,
                legacy_inset: inset_bits,
            };
            if self.caches.reveal_deco_key != Some(reveal_key) {
                let input = DecorateInput {
                    state: &self.state,
                    focused,
                    pointer_selecting: self.pointer.drag.is_some(),
                    dark: self.dark,
                };
                let mut decorations = self.extensions.decorate_legacy(&input);
                decorations.surface.content.top += effective_inset;
                let rc = Rc::new(decorations);
                self.caches.doc_layer = rc.clone();
                self.caches.decorations = LayeredDecorations::new(rc, Rc::default());
                self.caches.reveal_deco_key = Some(reveal_key);
                self.caches.doc_layer_rebuilds += 1;
            }
        }
    }

    /// The document as of this revision, shared with the frame being built.
    pub(in crate::file_bench::engines::view) fn doc_snapshot(&mut self) -> Rc<Buffer> {
        match &self.caches.doc_snapshot {
            Some((revision, doc))
                if *revision == self.state.revision && doc.len() == self.state.doc.len() =>
            {
                doc.clone()
            }
            _ => {
                let doc = Rc::new(self.state.doc.clone());
                self.caches.doc_snapshot = Some((self.state.revision, doc.clone()));
                doc
            }
        }
    }

    /// Kit's rendering context: link and inline-code colours of the surface.
    /// Kept while the surface is unchanged so Kit's paragraph caches hold.
    pub(in crate::file_bench::engines::view) fn kit_context(
        &mut self,
        cx: &Context<Self>,
    ) -> Rc<RenderContext> {
        let surface = self.caches.decorations.surface();
        if let Some((s, kit)) = &self.caches.kit
            && s == surface
        {
            return kit.clone();
        }
        let transparent: Hsla = transparent_black();
        let mut style = TextViewStyle::default()
            .with_dark(self.dark)
            .with_link(surface.link.into())
            .with_link_underline(!surface.link_plain)
            .with_code_background(transparent)
            .with_inline_code(HighlightStyle {
                color: surface.inline_code.map(Into::into),
                background_color: Some(
                    surface
                        .inline_code_background
                        .map_or(transparent, Into::into),
                ),
                ..Default::default()
            })
            .with_selection(surface.selection.into())
            .with_paragraph_gap(rems(0.))
            // The platform faces have no inline-code or strong builds: code
            // keeps the text size, strong the product's weight.
            .with_inline_code_scale(1.)
            .with_bold_weight(style::face_weight(style::STRONG_WEIGHT));
        if let Some(padding) = surface.inline_code_padding {
            style = style.with_inline_code_padding(padding);
        }
        let view = cx.entity().downgrade();
        let kit = Rc::new(
            RenderContext::new(style).on_link_click(move |href, event, w, cx| {
                let _ = view.update(cx, |v, cx| match event {
                    // Kit consumes the leaf mouse-up before it reaches the editor.
                    // Finish the editor's existing press/release gesture, including
                    // current-source policy, drag cancellation and selection restore.
                    ClickEvent::Mouse(click) if click.up.button == MouseButton::Left => {
                        v.mouse_up(&click.up, w, cx);
                    }
                    ClickEvent::Keyboard(_) => v.follow_href(href, cx),
                    _ => {}
                });
            }),
        );
        self.caches.kit = Some((surface.clone(), kit.clone()));
        kit
    }

    pub(in crate::file_bench::engines::view) fn ensure_blink(
        &mut self,
        focused: bool,
        cx: &mut Context<Self>,
    ) {
        if !focused {
            self.blink.task = None;
            return;
        }
        if self.blink.task.is_none() {
            self.blink.task = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(BLINK).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    pub(in crate::file_bench::engines::view) fn caret_visible(&self) -> bool {
        (self.blink.epoch.elapsed().as_millis() / BLINK.as_millis()).is_multiple_of(2)
    }
}
