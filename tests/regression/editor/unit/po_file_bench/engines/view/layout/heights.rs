use super::*;
use crate::file_bench::engines::view::{
    decoration::{BlockSplice, RevealLayer, RevealPatch},
    style::LineStyle,
};

#[test]
fn incremental_splice_and_reveal_overlay_avoid_full_plan_rebuilds() {
    let style = Rc::new(LineStyle::default());
    let mut doc = Buffer::new(
        (0..500)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let base_decos = Rc::new(Decorations {
        blocks: (0..doc.line_count())
            .map(|line| Block::Line {
                line,
                style: style.clone(),
            })
            .collect(),
        ..Default::default()
    });
    let layered = LayeredDecorations::new(base_decos.clone(), Rc::default());
    let mut hm = HeightMap::default();
    hm.prepare(&layered, &doc, 600., 16.);
    assert_eq!(hm.stats(), (1, 500));

    // Cursor-only reveal patch on line 250 rebuilds 0 base plans and hashes 0 base blocks!
    let mut tall_style = LineStyle::default();
    tall_style.padding.top = 20.;
    let reveal = Rc::new(RevealLayer {
        patches: vec![RevealPatch {
            lines: 250..251,
            byte_range: doc.line_range(250),
            blocks: vec![Block::Line {
                line: 250,
                style: Rc::new(tall_style),
            }],
            ..Default::default()
        }],
    });
    let before_bottom = hm.bottom();
    let with_reveal = LayeredDecorations::new(base_decos.clone(), reveal);
    hm.prepare(&with_reveal, &doc, 600., 16.);
    assert_eq!(hm.stats(), (1, 500));
    assert!((hm.bottom() - (before_bottom + 20.)).abs() < 0.01);

    // Localized edit on line 100 with `BlockSplice` hashes ONLY 1 block, 0 full rebuilds!
    let r100 = doc.line_range(100);
    doc.replace(r100, "edited line 100 with extra text");
    let mut next_blocks = base_decos.blocks.clone();
    next_blocks[100] = Block::Line {
        line: 100,
        style: style.clone(),
    };
    let next_decos = Rc::new(Decorations {
        blocks: next_blocks,
        splice: Some(BlockSplice {
            base_ptr: base_decos.id as usize,
            old_blocks: 100..101,
            new_blocks: 100..101,
            removed_widget_ids: Vec::new(),
        }),
        ..Default::default()
    });
    let next_layered = LayeredDecorations::new(next_decos, Rc::default());
    hm.prepare(&next_layered, &doc, 600., 16.);
    assert_eq!(hm.stats(), (1, 501));
    assert!(!doc.has_materialized_flat());
}

/// T4 (`TA-13`): width-only resize on 1,600 sections (~38,400 blocks) performs
/// zero full rebuilds and zero block re-hashes (O(1) base update); exact
/// `(block_hash, width)` measurements take priority over cross-width estimates;
/// chunk-level Fenwick `top`/`index_at`/`measured` remain strictly consistent.
#[test]
fn width_resize_is_o1_with_zero_rehashes_and_width_keyed_known_cache() {
    let style = Rc::new(LineStyle::default());
    let line_text = "A wrapping paragraph line long enough to span multiple rows when the viewport narrows significantly during a drag resize.";
    let blocks_n = 1_600 * 24;
    let doc = Buffer::new(
        (0..blocks_n)
            .map(|i| format!("{i}: {line_text}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let base_decos = Rc::new(Decorations {
        blocks: (0..doc.line_count())
            .map(|line| Block::Line {
                line,
                style: style.clone(),
            })
            .collect(),
        ..Default::default()
    });
    let layered = LayeredDecorations::new(base_decos.clone(), Rc::default());
    let mut hm = HeightMap::default();
    hm.prepare(&layered, &doc, 724.0, 48.0);
    assert_eq!(hm.stats(), (1, blocks_n as u64));

    // Record an exact measured height for block 500 at 724px.
    let exact_724 = 52.5;
    let _ = hm.measured(500, exact_724);
    assert_eq!(hm.height(500), exact_724);

    // Resize across 6 widths: O(1) — ZERO full rebuilds and ZERO blocks re-hashed.
    for width in [680.0, 560.0, 480.0, 360.0, 620.0, 724.0] {
        hm.prepare(&layered, &doc, width, 48.0);
        assert_eq!(
            hm.stats(),
            (1, blocks_n as u64),
            "width resize to {width}px must not trigger full rebuild or re-hashing"
        );
        // Measure a visible block at the new width and verify Fenwick consistency.
        if (width - 360.0).abs() < 0.1 {
            let _ = hm.measured(500, 105.0);
        }
        for probe in [0usize, 127, 128, 255, 256, 500, blocks_n - 1] {
            let top = hm.top(probe);
            let h = hm.height(probe);
            let next_top = hm.top(probe + 1);
            assert!(
                (next_top - (top + h)).abs() < 0.05,
                "top({probe}+1)={next_top} must equal top({probe})+height={}",
                top + h
            );
            assert_eq!(
                hm.index_at(top + h * 0.5),
                probe,
                "index_at must invert top() for block {probe} at width {width}"
            );
        }
    }

    // Verify `(key, width)` exact lookup vs cross-width estimate on a fresh doc_id.
    let fresh_decos = Rc::new(Decorations {
        id: base_decos.id + 1,
        blocks: base_decos.blocks.clone(),
        ..Default::default()
    });
    let fresh_layered = LayeredDecorations::new(fresh_decos.clone(), Rc::default());
    // Exact match at 724px returns exact_724 (52.5).
    hm.prepare(&fresh_layered, &doc, 724.0, 48.0);
    assert_eq!(
        hm.height(500),
        exact_724,
        "exact (key, 724px) measurement must be reused"
    );
    // Exact match at 360px returns 105.0.
    let fresh_decos_2 = Rc::new(Decorations {
        id: fresh_decos.id + 1,
        blocks: base_decos.blocks.clone(),
        ..Default::default()
    });
    hm.prepare(
        &LayeredDecorations::new(fresh_decos_2.clone(), Rc::default()),
        &doc,
        360.0,
        48.0,
    );
    assert_eq!(
        hm.height(500),
        105.0,
        "exact (key, 360px) measurement must be reused"
    );
    // Unmeasured intermediate width 500px falls back to scaled estimate, not 52.5 or 105.0 verbatim.
    let fresh_decos_3 = Rc::new(Decorations {
        id: fresh_decos_2.id + 1,
        blocks: base_decos.blocks.clone(),
        ..Default::default()
    });
    hm.prepare(
        &LayeredDecorations::new(fresh_decos_3, Rc::default()),
        &doc,
        500.0,
        48.0,
    );
    let est_500 = hm.height(500);
    assert!(
        est_500 > exact_724 && est_500 < 105.0,
        "unmeasured width 500px must use scaled cross-width estimate between 52.5 and 105.0 (got {est_500})"
    );
}
