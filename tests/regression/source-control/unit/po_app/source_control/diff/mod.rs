use super::*;
use crate::platform::git_diff::{DiffLine, LineKind, Side};
use core::prelude::v1::test;

pub(super) fn file(path: &str, binary: bool, lines: &[(LineKind, &str)]) -> FileDiff {
    FileDiff {
        path: path.into(),
        old_path: None,
        status: Status::Modified,
        additions: (!binary).then_some(1),
        deletions: (!binary).then_some(1),
        binary,
        lines: lines
            .iter()
            .map(|(kind, text)| DiffLine {
                kind: *kind,
                text: text.to_string(),
                old_line: Some(1),
                new_line: Some(1),
            })
            .collect(),
        truncated: false,
        omitted_lines: 0,
        revision: binary.then_some((Side::Present(Some(1)), Side::Present(Some(2)))),
        redline: None,
    }
}

#[test]
fn each_file_resolves_to_the_products_renderer() {
    use LineKind::*;
    assert_eq!(
        resolve(&file("src/app.ts", false, &[(Add, "x")])).0.id,
        "text-unified"
    );
    assert_eq!(resolve(&file("logo.png", true, &[])).0.id, "binary-summary");
    // A Word file shows its redline once the diff loaded one; without
    // a revision pair (a Cloud commit) it is summarised.
    assert_eq!(
        resolve(&file("Report.docx", true, &[])).0.id,
        "binary-summary"
    );
    let word = FileDiff {
        redline: Some(Err("unreadable".into())),
        ..file("Report.docx", true, &[])
    };
    assert_eq!(resolve(&word).0.id, "docx-redline");
    // A text-like format with no textual lines still uses the unified view.
    assert_eq!(resolve(&file("notes.md", false, &[])).0.id, "text-unified");
}

#[test]
fn renderer_priority_is_specialized_then_text_then_a_total_fallback() {
    assert_eq!(
        VIEWERS.each_ref().map(|viewer| viewer.id),
        ["docx-redline", "text-unified", "binary-summary"]
    );
    for path in ["unknown.bin", "main.ts", "Report.DOCX", "legacy.doc", ""] {
        for binary in [false, true] {
            let input = file(path, binary, &[]);
            assert!((VIEWERS[2].matches)(&input, formats::of(path)));
        }
    }
    let word = FileDiff {
        // A readable or failed owned revision pair must beat a textual
        // patch; Word parsing runs in the detail worker, before routing.
        redline: Some(Err("Malformed package".into())),
        ..file("Report.DOCX", false, &[(LineKind::Add, "patch")])
    };
    let (viewer, format) = resolve(&word);
    assert_eq!((viewer.id, format.id.as_str()), ("docx-redline", "docx"));
    let renamed = FileDiff {
        path: String::new(),
        old_path: Some("Report.docx".into()),
        ..word
    };
    assert_eq!(resolve(&renamed).0.id, "docx-redline");
}

#[test]
fn unknown_extensions_use_git_text_evidence_and_binary_metadata_honestly() {
    let text = file(
        "README.unknown-extension",
        false,
        &[(LineKind::Add, "hello")],
    );
    assert_eq!(resolve(&text).0.id, "text-unified");
    assert!(
        rows(&[text], Density::Sidebar)
            .iter()
            .any(|row| matches!(row, Row::Line { .. }))
    );
    for path in ["archive.custom", "report.docx", "main.ts"] {
        let binary = file(path, true, &[]);
        assert_eq!(resolve(&binary).0.id, "binary-summary", "{path}");
        assert!(
            rows(&[binary], Density::Page)
                .iter()
                .any(|row| matches!(row, Row::Binary { .. }))
        );
    }
}

#[test]
fn legacy_word_never_enters_the_ooxml_renderer_even_with_a_revision_payload() {
    let legacy = FileDiff {
        redline: Some(Err("must not render as OOXML".into())),
        ..file("legacy.doc", true, &[])
    };
    assert_eq!(resolve(&legacy).0.id, "binary-summary");
    let rows = rows(&[legacy], Density::Sidebar);
    assert!(rows.iter().any(|row| matches!(row, Row::Binary { .. })));
    assert!(!rows.iter().any(|row| matches!(row, Row::Redline { .. })));
}

#[test]
fn the_list_lays_out_cards_with_their_hunks() {
    use LineKind::*;
    let files = vec![
        file(
            "a.ts",
            false,
            &[
                (Hunk, "@@"),
                (Remove, "x"),
                (Add, "y"),
                (Hunk, "@@"),
                (Context, "z"),
            ],
        ),
        file("b.png", true, &[]),
    ];
    let rows = rows(&files, Density::Sidebar);
    assert_eq!(
        rows,
        vec![
            Row::Space(8.),
            Row::Header { file: 0 },
            Row::Line {
                file: 0,
                line: 1,
                last: false
            },
            Row::Line {
                file: 0,
                line: 2,
                last: false
            },
            Row::Separator { file: 0 },
            Row::Line {
                file: 0,
                line: 4,
                last: true
            },
            Row::Space(8.),
            Row::Header { file: 1 },
            Row::Binary {
                file: 1,
                last: true
            },
            Row::Space(PAD_BOTTOM),
        ]
    );
    let renamed = FileDiff {
        old_path: Some("docs/old.txt".into()),
        ..file("docs/new.txt", false, &[])
    };
    assert_eq!(file_name(&renamed), "old.txt → new.txt");
}
#[test]
fn a_redline_lays_out_its_parts_inside_the_card() {
    use crate::platform::docx_redline;
    let p = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let before = docx_redline::test_docx(&[p("One"), p("Two")].concat());
    let after = docx_redline::test_docx(&[p("One"), p("Two more")].concat());
    let word = FileDiff {
        redline: Some(docx_redline::build(Some(&before), Some(&after))),
        ..file("Report.docx", true, &[])
    };
    let parts: Vec<_> = rows(std::slice::from_ref(&word), Density::Page)
        .into_iter()
        .filter_map(|row| match row {
            Row::Redline {
                part, top, last, ..
            } => Some((part, top, last)),
            _ => None,
        })
        .collect();
    use super::docx_redline::Part;
    assert_eq!(
        parts,
        [
            (Part::Summary, 0., false),
            (Part::Change(0), 12., false),
            (Part::Fidelity, 12., true),
        ]
    );
}
