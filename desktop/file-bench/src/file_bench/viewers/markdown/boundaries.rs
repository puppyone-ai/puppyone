//! The add-ons' boundary ports (`R8` `ADDON_CORE_PORTS`) over the pipeline's
//! parse.
use super::{
    core::{
        features::Features,
        syntax::{
            Syntax,
            block_boundaries::{BlockBoundaries, BoundaryProvider},
            insert_boundaries::{InsertBoundaries, InsertBoundaryProvider},
        },
    },
    pipeline::PipelineCache,
};
use crate::file_bench::engines::text::buffer::Buffer;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// The add-ons' boundary ports over the pipeline's own parse of a revision
/// (a fresh parse when the cache holds another one): block moves and image
/// insertion read the same syntax the view shows.
pub(super) fn providers(
    cache: Weak<RefCell<PipelineCache>>,
    features: Features,
    live: Rc<Cell<bool>>,
) -> (BoundaryProvider, InsertBoundaryProvider) {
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
    let insert_provider: InsertBoundaryProvider = Rc::new(move |doc, revision| {
        let mut out = InsertBoundaries::default();
        read(doc, revision, &mut |s| {
            out = InsertBoundaries::of(doc, s, revision)
        });
        out
    });
    (block_provider, insert_provider)
}
