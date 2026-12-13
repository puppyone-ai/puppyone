//! The add-ons' boundary ports (`R8` `ADDON_CORE_PORTS`) over the pipeline's
//! parse.
use super::{
    config::{SetCompletion, SetReferences},
    core::{
        features::Features,
        interaction::{
            link_completion::{self, CompletionProvider, Model, Sources},
            link_drop::{self, LinkDropPorts},
            selection_toolbar::{self, ToolbarProvider},
        },
        syntax::{
            Syntax,
            block_boundaries::{BlockBoundaries, BoundaryProvider},
            insert_boundaries::{InsertBoundaries, InsertBoundaryProvider},
        },
    },
    pipeline::PipelineCache,
};
use crate::file_bench::{
    engines::text::{
        buffer::Buffer,
        state::{EditorState, StateEffect},
    },
    navigation::{CompletionContext, ReferenceContext},
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// The add-ons' boundary ports over the pipeline's own parse of a revision
/// (a fresh parse when the cache holds another one): block moves, image
/// insertion and a dropped file's link read the same syntax the view shows;
/// the link's text reads the references link completion has.
pub(super) fn providers(
    cache: Weak<RefCell<PipelineCache>>,
    features: Features,
    live: Rc<Cell<bool>>,
    inputs: Rc<RefCell<CompletionInputs>>,
) -> (BoundaryProvider, InsertBoundaryProvider, LinkDropPorts) {
    let read = Rc::new(
        move |doc: &Buffer, revision: u64, f: &mut dyn FnMut(&Syntax)| {
            if let Some(rc) = cache.upgrade()
                && let Ok(mut borrow) = rc.try_borrow_mut()
                && let Some(p) = borrow.parsed.as_mut()
                && p.revision == revision
                && p.len == doc.len()
            {
                p.materialize_tail();
                return f(&p.syntax);
            }
            f(&Syntax::parse_with(doc, features));
        },
    );
    let blocks = read.clone();
    let block_provider: BoundaryProvider = Rc::new(move |doc, revision| {
        let mut out = BlockBoundaries::default();
        blocks(doc, revision, &mut |s| {
            out = BlockBoundaries::of(s, revision, live.get())
        });
        out
    });
    let inserts = read.clone();
    let insert_provider: InsertBoundaryProvider = Rc::new(move |doc, revision| {
        let mut out = InsertBoundaries::default();
        inserts(doc, revision, &mut |s| {
            out = InsertBoundaries::of(doc, s, revision)
        });
        out
    });
    let links = LinkDropPorts {
        position: Rc::new(move |doc, revision, offset| {
            let mut out = None;
            read(doc, revision, &mut |s| {
                out = link_drop::position(doc, s, offset)
            });
            out
        }),
        snippet: Rc::new(move |document, path| {
            let inputs = inputs.try_borrow().ok();
            let references = inputs.as_ref().and_then(|i| i.references.as_ref());
            link_drop::snippet(references, document, path)
        }),
    };
    (block_provider, insert_provider, links)
}

/// The selection toolbar's port: its model over the pipeline's parse of
/// the shown revision (none while that parse is behind, for at most a frame).
pub(super) fn selection_toolbar(cache: Weak<RefCell<PipelineCache>>) -> ToolbarProvider {
    Rc::new(move |state, read_only| {
        let rc = cache.upgrade()?;
        let mut borrow = rc.try_borrow_mut().ok()?;
        let parsed = borrow
            .parsed
            .as_mut()
            .filter(|p| p.revision == state.revision && p.len == state.doc.len())?;
        parsed.materialize_tail();
        selection_toolbar::model(state, &parsed.syntax, &parsed.plans, read_only)
    })
}

/// What link completion reads, kept by the extension as configuration
/// arrives (`SetReferences`, `SetCompletion`).
#[derive(Default)]
pub(super) struct CompletionInputs {
    references: Option<ReferenceContext>,
    context: Option<CompletionContext>,
    /// Bumped on every change, so a cached model is not reused.
    epoch: u64,
}

impl CompletionInputs {
    pub(super) fn apply(&mut self, effect: &StateEffect) {
        if let Some(references) = effect.downcast_ref::<SetReferences>() {
            self.references = references.0.clone();
            self.epoch += 1;
        }
        if let Some(completion) = effect.downcast_ref::<SetCompletion>() {
            self.context = completion.0.clone();
            self.epoch += 1;
        }
    }
}

/// Link completion's port: the model for a state over the pipeline's parse
/// of that revision (none while the parse is behind, for at most a frame),
/// computed once per revision, caret and configuration.
pub(super) fn link_completion(
    cache: Weak<RefCell<PipelineCache>>,
    inputs: Rc<RefCell<CompletionInputs>>,
) -> CompletionProvider {
    type Key = (u64, usize, usize, u64);
    let last: RefCell<Option<(Key, Option<Rc<Model>>)>> = RefCell::default();
    Rc::new(move |state: &EditorState| {
        let inputs = inputs.try_borrow().ok()?;
        let selection = state.selection;
        let key = (
            state.revision,
            selection.anchor,
            selection.head,
            inputs.epoch,
        );
        if let Some((seen, model)) = last.borrow().as_ref()
            && *seen == key
        {
            return model.clone();
        }
        let model = {
            let rc = cache.upgrade()?;
            let mut borrow = rc.try_borrow_mut().ok()?;
            let parsed = borrow
                .parsed
                .as_mut()
                .filter(|p| p.revision == state.revision && p.len == state.doc.len())?;
            parsed.materialize_tail();
            let sources = Sources {
                references: inputs.references.as_ref(),
                completion: inputs.context.as_ref(),
            };
            link_completion::model(state, &parsed.syntax, sources).map(Rc::new)
        };
        *last.borrow_mut() = Some((key, model.clone()));
        model
    })
}
