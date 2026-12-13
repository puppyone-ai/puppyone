//! `MarkdownExtension`: assembles `core`, `composition`, `platform`, and
//! optional `addons` into an [`EditorExtension`] (product `markdownCodeMirrorExtensions.ts`).
use super::{
    addons, boundaries,
    composition::{FEATURES, MDX_FEATURES},
    config::{
        KEY_CONTEXT, SetAssets, SetDialect, SetLivePreview, SetReferences, ToggleLivePreview,
        bind_markdown_actions, filter_table_cell_paste, parse_format_command,
        references_fingerprint, register_markdown_keymap,
    },
    core::{
        commands,
        features::{self as contract, CommandCx, Features},
        interaction::outline::OutlineProvider,
        plans::Plan,
        state::PreviewState,
        syntax::Syntax,
    },
    features,
    pipeline::{PipelineCache, PipelineInput},
    platform::sessions::{self, Sessions},
    style::MarkdownTheme,
    widget_source,
};
use crate::{
    file_bench::{
        navigation::ReferenceContext,
        registry::DocumentAssets,
        engines::text::{
            change::Assoc,
            selection::Selection,
            state::{Applied, EditorState, StateEffect, Transaction, UserEvent},
        },
        engines::view::{
            EditorView,
            command::Command,
            decoration::{Decorations, LayeredDecorations, RevealLayer},
            extension::{
                DecorateInput, EditIntent, EditorExtension, LinkAction, LinkActivation,
                SetAppearance, SetReadOnly,
            },
            plugins::ViewPlugin,
        },
    },
    formats::markdown::MarkdownDialect,
    typography::Scale,
};
use gpui::{App, Context, Div};
use std::{
    cell::{Cell, RefCell},
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    rc::Rc,
};

pub struct MarkdownExtension {
    theme: MarkdownTheme,
    scale: Scale,
    /// Live preview (`false`: source mode).
    pub live: bool,
    live_flag: Rc<Cell<bool>>,
    pub read_only: bool,
    pub(super) preview: PreviewState,
    pub references: Option<ReferenceContext>,
    /// Where the document's media resolve and load from.
    pub assets: Option<DocumentAssets>,
    dialect: MarkdownDialect,
    /// Fault injection for the existing feature panic-containment tests.
    #[cfg(test)]
    pub(super) test_features: Option<Features>,
    /// The Sub Theme the theme was resolved under (`tokens::theme_key`).
    theme_key: u64,
    pub(super) cache: Rc<RefCell<PipelineCache>>,
    /// What link completion reads (`boundaries::link_completion`).
    completion: Rc<RefCell<boundaries::CompletionInputs>>,
}

impl MarkdownExtension {
    pub fn new(dark: bool, scale: Scale) -> Self {
        let mut preview = PreviewState::default();
        sessions::install(&mut preview.features);
        Self {
            theme: MarkdownTheme::resolve(dark, scale),
            scale,
            live: true,
            live_flag: Rc::new(Cell::new(true)),
            read_only: false,
            preview,
            references: None,
            assets: None,
            dialect: MarkdownDialect::default(),
            #[cfg(test)]
            test_features: None,
            theme_key: crate::file_bench::tokens::theme_key(),
            cache: Rc::new(RefCell::new(PipelineCache::default())),
            completion: Rc::default(),
        }
    }

    /// The view's table viewport and column layout sessions.
    pub fn sessions(&self) -> Option<&Sessions> {
        self.preview.features.get::<Sessions>(sessions::SLOT)
    }

    /// The OpenKnowledge MDX dialect (project metadata or `.mdx` documents).
    pub fn mdx(mut self) -> Self {
        self.set_dialect(MarkdownDialect::OpenKnowledgeMdx);
        self
    }

    pub(super) fn features(&self) -> Features {
        #[cfg(test)]
        if let Some(features) = self.test_features {
            return features;
        }
        match self.dialect {
            MarkdownDialect::PuppyGfm => FEATURES,
            MarkdownDialect::OpenKnowledgeMdx => MDX_FEATURES,
        }
    }

    fn pipeline_input(&self) -> PipelineInput<'_> {
        PipelineInput {
            theme: &self.theme,
            scale: self.scale,
            theme_key: self.theme_key,
            live: self.live,
            preview: &self.preview,
            features: self.features(),
            assets: self.assets.as_ref(),
            references: self.references.as_ref(),
        }
    }

    /// Reconfigure presentation while retaining the editor's text and history.
    pub fn set_dialect(&mut self, dialect: MarkdownDialect) -> bool {
        if self.dialect == dialect {
            return false;
        }
        self.dialect = dialect;
        *self.cache.borrow_mut() = PipelineCache::default();
        self.preview.features = Default::default();
        self.preview.revealed_source = None;
        true
    }

    /// Follow the app appearance; returns whether anything changed.
    pub fn set_appearance(&mut self, dark: bool, scale: Scale) -> bool {
        let theme_key = crate::file_bench::tokens::theme_key();
        if self.theme.dark == dark && self.scale == scale && self.theme_key == theme_key {
            return false;
        }
        self.theme_key = theme_key;
        self.theme = MarkdownTheme::resolve(dark, scale);
        self.scale = scale;
        true
    }

    pub(super) fn parse(&mut self, state: &EditorState) -> (Rc<Syntax>, Rc<Vec<Plan>>) {
        let mut cache = self.cache.borrow_mut();
        cache.ensure_parsed_in(state, &self.preview.features, self.features())
    }

    pub(super) fn heading_position(&self, state: &EditorState, key: &str) -> Option<usize> {
        let mut cache = self.cache.borrow_mut();
        cache.heading_position(state, &self.preview.features, self.features(), key)
    }

    /// The link a click (or ⌘/Ctrl-Enter) at `offset` follows. Editable
    /// documents require the `command` gesture (⌘/Ctrl-click) in both live
    /// preview and source text so a plain click always places the caret to
    /// edit the link; read-only documents follow a plain click in live preview.
    pub(crate) fn link_activation(
        &mut self,
        state: &EditorState,
        offset: usize,
        release: bool,
        command: bool,
    ) -> Option<LinkActivation> {
        if (!self.read_only || !self.live) && !command {
            return None;
        }
        let release = release || command;
        let (syntax, _) = self.parse(state);
        let reveal = self.preview.reveal.clone();
        let references = self.references.clone();
        super::core::links::interaction::link_activation(
            &state.doc,
            &syntax,
            reveal.as_ref(),
            references.as_ref(),
            offset,
            release,
            |key| self.heading_position(state, key),
        )
    }

    pub(crate) fn link_action(
        &mut self,
        state: &EditorState,
        target: &str,
        wiki: bool,
    ) -> Option<LinkAction> {
        let references = self.references.clone();
        super::core::links::interaction::resolve_link_action(
            references.as_ref(),
            target,
            wiki,
            |key| self.heading_position(state, key),
        )
    }
}

impl EditorExtension for MarkdownExtension {
    fn key_context(&self) -> Option<&'static str> {
        Some(KEY_CONTEXT)
    }

    fn register_keymap(&self, cx: &mut App) {
        register_markdown_keymap(cx);
    }

    fn bind_actions(&self, root: Div, cx: &mut Context<EditorView>) -> Div {
        bind_markdown_actions(root, cx)
    }

    fn install_plugins(&mut self, plugins: &mut Vec<Box<dyn ViewPlugin>>) {
        let (blocks, inserts, links) = boundaries::providers(
            Rc::downgrade(&self.cache),
            self.features(),
            Rc::clone(&self.live_flag),
            Rc::clone(&self.completion),
        );
        plugins.push(addons::block_drag::BlockDragAddon::install(blocks));
        plugins.push(addons::image_drop::ImageDropAddon::install(inserts, links));
        let cache = Rc::downgrade(&self.cache);
        let outline: OutlineProvider = Rc::new(move |doc, revision| {
            let rc = cache.upgrade()?;
            let mut cache = rc.try_borrow_mut().ok()?;
            cache.outline(doc, revision)
        });
        let live = Rc::clone(&self.live_flag);
        plugins.push(addons::heading_outline::HeadingOutlineAddon::install(
            outline,
            Rc::clone(&live),
        ));
        let toolbar = boundaries::selection_toolbar(Rc::downgrade(&self.cache));
        plugins.push(addons::selection_toolbar::SelectionToolbarAddon::install(
            toolbar, live,
        ));
        let inputs = Rc::clone(&self.completion);
        let completion = boundaries::link_completion(Rc::downgrade(&self.cache), inputs);
        plugins.push(addons::link_completion::install(completion));
    }

    fn apply_effects(
        &mut self,
        effects: &[StateEffect],
        state: &EditorState,
        read_only: bool,
    ) -> bool {
        let mut changed = false;
        if self.read_only != read_only {
            self.read_only = read_only;
            changed = true;
        }
        for eff in effects {
            self.completion.borrow_mut().apply(eff);
            if let Some(dialect) = eff.downcast_ref::<SetDialect>() {
                changed |= self.set_dialect(dialect.0);
            }
            if let Some(ro) = eff.downcast_ref::<SetReadOnly>()
                && self.read_only != ro.0
            {
                self.read_only = ro.0;
                changed = true;
            }
            if let Some(app) = eff.downcast_ref::<SetAppearance>()
                && self.set_appearance(app.dark, app.scale)
            {
                changed = true;
            }
            if let Some(lp) = eff.downcast_ref::<SetLivePreview>()
                && self.live != lp.0
            {
                self.live = lp.0;
                self.live_flag.set(self.live);
                changed = true;
            }
            if eff.is::<ToggleLivePreview>() {
                self.live = !self.live;
                self.live_flag.set(self.live);
                changed = true;
            }
            if let Some(refs) = eff.downcast_ref::<SetReferences>() {
                let (syntax, plans) = self.parse(state);
                let before =
                    references_fingerprint(&state.doc, &syntax, &plans, self.references.as_ref());
                let after = references_fingerprint(&state.doc, &syntax, &plans, refs.0.as_ref());
                self.references = refs.0.clone();
                if before != after {
                    let next_epoch = self.cache.borrow().config_epoch.wrapping_add(1);
                    self.cache.borrow_mut().config_epoch = next_epoch;
                    changed = true;
                }
            }
            if let Some(assets) = eff.downcast_ref::<SetAssets>() {
                self.assets = assets.0.clone();
                let next_epoch = self.cache.borrow().config_epoch.wrapping_add(1);
                self.cache.borrow_mut().config_epoch = next_epoch;
                changed = true;
            }
        }
        if changed && !self.live {
            self.preview.reveal = None;
            self.preview.composing = None;
            self.preview.reveal_line = None;
            self.preview.revealed_source = None;
        } else if changed && self.live {
            let (syntax, _) = self.parse(state);
            self.preview
                .selection_changed(state, &syntax, true, false, self.read_only);
        }
        changed
    }

    fn filter_transaction(&self, tr: &mut Transaction, state: &EditorState, read_only: bool) {
        if !self.live || read_only || tr.event != UserEvent::Paste {
            return;
        }
        let changes = tr.changes.changes();
        if changes.len() != 1 || !changes[0].insert.contains(['\n', '\r', '|']) {
            return;
        }
        let mut cache = self.cache.borrow_mut();
        let (_, plans) = cache.ensure_parsed_in(state, &self.preview.features, self.features());
        filter_table_cell_paste(tr, state, &plans);
    }

    fn link_at(
        &mut self,
        state: &EditorState,
        offset: usize,
        release: bool,
        command: bool,
    ) -> Option<LinkActivation> {
        self.link_activation(state, offset, release, command)
    }

    fn link_target(&mut self, state: &EditorState, href: &str) -> Option<LinkAction> {
        if !self.live {
            return None;
        }
        self.parse(state);
        self.link_action(state, href.trim(), false)
    }

    fn supports_layered_decorations(&self) -> bool {
        true
    }

    fn document_decoration_key(&self) -> u64 {
        let cache = self.cache.borrow();
        let mut h = DefaultHasher::new();
        (
            &self.preview.features,
            self.live,
            self.dialect,
            self.scale as u8,
            crate::file_bench::tokens::theme_key(),
            crate::localization::current().code,
            cache.config_epoch,
            cache.pending_async.is_some(),
        )
            .hash(&mut h);
        h.finish()
    }

    fn reveal_decoration_key(&self) -> u64 {
        if !self.live {
            return 0;
        }
        self.preview.reveal_key()
    }

    fn decorate_document(&self, state: &EditorState, dark: bool) -> Rc<Decorations> {
        let cfg = self.pipeline_input();
        self.cache.borrow_mut().decorate_document(state, dark, &cfg)
    }

    fn decorate_reveal(&self, input: &DecorateInput, doc_layer: &Decorations) -> Rc<RevealLayer> {
        if !self.live || !self.preview.has_reveal_overrides() {
            return Rc::new(RevealLayer::empty());
        }
        let cfg = self.pipeline_input();
        self.cache
            .borrow_mut()
            .decorate_reveal(input, doc_layer, &cfg)
    }

    fn decorate(&mut self, input: &DecorateInput) -> Decorations {
        let doc_layer = self.decorate_document(input.state, input.dark);
        let reveal_layer = self.decorate_reveal(input, &doc_layer);
        if reveal_layer.is_empty() {
            let mut plain = (*doc_layer).clone();
            plain.materialize();
            plain.splice = None;
            return plain;
        }
        let layered = LayeredDecorations::new(doc_layer, reveal_layer);
        layered.as_decorations().into_owned()
    }

    fn decoration_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (self.document_decoration_key(), self.reveal_decoration_key()).hash(&mut h);
        h.finish()
    }

    fn prepare_applied(&mut self, applied: &Applied, state: &EditorState) {
        if let Some(sessions) = self.sessions() {
            sessions.map(applied, state.revision);
        }
        self.preview
            .features
            .map(&applied.changes, &state.doc, state.revision);
        let features = self.features();
        self.cache
            .borrow_mut()
            .prepare_applied(applied, state, &self.preview.features, features);
    }

    fn applied(&mut self, applied: &Applied, state: &EditorState, focused: bool) {
        self.prepare_applied(applied, state);
        let features = self.features();
        let syntax = {
            let mut cache = self.cache.borrow_mut();
            if cache.pending_async.is_some()
                && !cache.adopt_pending_async(state, &self.preview.features, features, false)
            {
                return;
            }
            let head_line = state.doc.line_index(state.selection.head);
            let mut req = state.doc.line_range(head_line).end.saturating_add(1);
            if let Some(r) = &self.preview.reveal {
                let mapped_end = applied.changes.map(r.end, Assoc::After);
                req = req.max(mapped_end.saturating_add(1));
            }
            cache
                .ensure_parsed_covering(state, &self.preview.features, features, Some(req))
                .0
        };
        self.preview
            .applied(applied, state, &syntax, focused, self.read_only);
    }

    fn selection_changed(&mut self, state: &EditorState, focused: bool, pointer_selecting: bool) {
        let head_line = state.doc.line_index(state.selection.head);
        let req = state.doc.line_range(head_line).end.saturating_add(1);
        let features = self.features();
        let syntax = {
            let mut cache = self.cache.borrow_mut();
            cache
                .ensure_parsed_covering(state, &self.preview.features, features, Some(req))
                .0
        };
        self.preview
            .selection_changed(state, &syntax, focused, pointer_selecting, self.read_only);
    }

    fn normalize_selection(&mut self, state: &EditorState) -> Option<Selection> {
        if !self.live {
            return None;
        }
        let features = self.features();
        let syntax = {
            let mut cache = self.cache.borrow_mut();
            if cache.pending_async.is_some()
                && !cache.adopt_pending_async(state, &self.preview.features, features, false)
            {
                return None;
            }
            let head_line = state.doc.line_index(state.selection.head);
            let req = state.doc.line_range(head_line).end.saturating_add(1);
            cache
                .ensure_parsed_covering(state, &self.preview.features, features, Some(req))
                .0
        };
        self.preview.normalize(&state.doc, &syntax, state.selection)
    }

    /// `markdownEditingKeymap`: Markdown-aware Enter, deletion, indentation,
    /// and caret rules; `None` falls back to the default command.
    fn intercept(&mut self, intent: EditIntent, state: &EditorState) -> Option<Transaction> {
        if !self.live {
            return None;
        }
        if intent == EditIntent::Escape
            && let Some(range) = self.preview.revealed_source.take()
        {
            return Some(Transaction::select(Selection::cursor(
                state.doc.clamp(range.end),
            )));
        }
        let (syntax, plans) = self.parse(state);
        if intent == EditIntent::Enter
            && !self.read_only
            && let Some(tr) =
                widget_source::reveal_selected(&mut self.preview, state, &syntax, &plans)
        {
            return Some(tr);
        }
        if intent == EditIntent::Escape {
            let from = state.selection.from();
            let to = state.selection.to();
            if let Some(block) = plans.iter().find_map(|p| {
                let code = p.embed()?.model::<features::code_block::CodeBlock>()?;
                (from <= code.range.end && to >= code.range.start).then_some(code)
            }) {
                let exit = if block.range.end < state.doc.len() {
                    let end_line = state.doc.line_index(block.range.end);
                    if end_line + 1 < state.doc.line_count() {
                        state.doc.line_range(end_line + 1).start
                    } else {
                        state.doc.len()
                    }
                } else {
                    block.range.start.saturating_sub(1)
                };
                return Some(Transaction::select(Selection::cursor(
                    state.doc.clamp(exit),
                )));
            }
        }
        let feature_cx = CommandCx {
            state,
            syntax: &syntax,
            plans: &plans,
        };
        if let Some(tr) = contract::intercept(self.features(), intent, &feature_cx) {
            return Some(tr);
        }
        commands::intercept(
            intent,
            &commands::Cx {
                state,
                syntax: &syntax,
                plans: &plans,
                preview: &self.preview,
                read_only: self.read_only,
            },
        )
    }

    /// Commands of Markdown formatting shortcuts, feature widgets, and hotspots,
    /// isolated with `catch_feature_panic` (`TA-10`, `TA-33`).
    fn command(&mut self, command: &Command, state: &EditorState) -> Option<Transaction> {
        if let Some(fmt_cmd) = parse_format_command(command) {
            let (syntax, plans) = self.parse(state);
            return commands::run_format(
                fmt_cmd,
                &commands::Cx {
                    state,
                    syntax: &syntax,
                    plans: &plans,
                    preview: &self.preview,
                    read_only: self.read_only,
                },
            );
        }

        let feature = contract::find(self.features(), command.feature())?;
        let mut preview_snapshot = self.preview.clone();
        if let Some(view_res) = contract::catch_feature_panic(feature.id(), "view_command", || {
            feature.view_command(command, &mut preview_snapshot, state)
        }) {
            self.preview = preview_snapshot;
            if let Some(tr) = view_res {
                return Some(tr);
            }
        }
        let features = self.features();
        let (syntax, plans) = self.cache.borrow_mut().refresh_shifted_plans_if_needed(
            state,
            &self.preview.features,
            features,
        );
        contract::catch_feature_panic(feature.id(), "command", || {
            feature.command(
                command,
                &CommandCx {
                    state,
                    syntax: &syntax,
                    plans: &plans,
                },
            )
        })
        .flatten()
    }
}
