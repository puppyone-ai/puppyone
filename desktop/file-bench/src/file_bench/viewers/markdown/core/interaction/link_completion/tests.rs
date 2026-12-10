//! Link completion's rules without a view: where a target is being typed,
//! which files and headings it offers in which order, and what accepting
//! one writes.
use super::{
    rank, target,
    trigger::{Form, detect},
    *,
};
use crate::file_bench::{
    engines::text::{selection::Selection, state::EditorState},
    navigation::{BacklinkIndex, Document, ReferenceIndex, backlinks},
    viewers::markdown::composition::FEATURES,
};
use core::prelude::v1::test;
use std::{collections::HashMap, sync::Arc};

fn documents(paths: &[&str]) -> Vec<Document> {
    paths
        .iter()
        .map(|p| Document {
            path: (*p).into(),
            name: p.rsplit('/').next().unwrap().into(),
        })
        .collect()
}

fn references(source: &str, paths: &[&str]) -> ReferenceContext {
    ReferenceContext {
        source: source.into(),
        index: Arc::new(ReferenceIndex::complete(documents(paths))),
    }
}

/// `text` with the caret at `‸`.
fn state(text: &str) -> EditorState {
    let caret = text.find('‸').expect("a caret");
    let mut state = EditorState::new(&text.replacen('‸', "", 1));
    state.selection = Selection::cursor(caret);
    state
}

fn suggest(text: &str, sources: Sources<'_>) -> Option<Model> {
    let state = state(text);
    let syntax = Syntax::parse_with(&state.doc, FEATURES);
    model(&state, &syntax, sources)
}

fn labels(model: &Option<Model>) -> Vec<&str> {
    model
        .iter()
        .flat_map(|m| &m.suggestions)
        .map(|s| s.label.as_str())
        .collect()
}

/// The text after accepting suggestion `index`, the caret marked `‸`.
fn accepted(text: &str, sources: Sources<'_>, index: usize) -> String {
    let state = state(text);
    let syntax = Syntax::parse_with(&state.doc, FEATURES);
    let model = model(&state, &syntax, sources).expect("suggestions");
    let edit = accept(&state.doc, &model.trigger, &model.suggestions[index]);
    let mut out = state.doc.slice_cow(0..state.doc.len()).into_owned();
    out.replace_range(edit.range.clone(), &edit.text);
    out.insert(edit.caret, '‸');
    out
}

#[test]
fn a_target_is_typed_after_double_brackets_and_link_parentheses() {
    let trigger = |text: &str| {
        let state = state(text);
        detect(&state.doc, state.selection.head).map(|t| (t.form, t.typed))
    };
    assert_eq!(trigger("See [[‸"), Some((Form::Wiki, String::new())));
    assert_eq!(trigger("See [[No‸"), Some((Form::Wiki, "No".into())));
    assert_eq!(trigger("See ![[im‸"), Some((Form::Wiki, "im".into())));
    assert_eq!(
        trigger("[[Note#Int‸"),
        Some((Form::Wiki, "Note#Int".into()))
    );
    assert_eq!(trigger("a [label](no‸"), Some((Form::Link, "no".into())));
    assert_eq!(trigger("![alt](img/a‸"), Some((Form::Link, "img/a".into())));
    for none in [
        "plain ‸",
        "[[Note]] ‸",
        "[[Note|alias‸",
        "[[a\nb‸",
        "\\[[esc‸",
        "[label](https://ex‸",
        "[label](a b‸",
        "[label](a.md) ‸",
        "(paren‸",
    ] {
        assert_eq!(trigger(none), None, "{none:?}");
    }
}

#[test]
fn no_suggestions_in_code_front_matter_or_math() {
    let refs = references("a.md", &["Note.md"]);
    let sources = Sources {
        references: Some(&refs),
        completion: None,
    };
    assert_eq!(labels(&suggest("x [[‸", sources)), ["Note.md"]);
    for code in [
        "```\n[[‸\n```",
        "```\n[[‸",
        "`x [[‸` y",
        "    [[‸",
        "---\ntitle: [[‸\n---\n",
        "<!-- [[‸ -->",
        "$x [[‸$",
    ] {
        assert!(suggest(code, sources).is_none(), "{code:?}");
    }
}

#[test]
fn files_rank_name_prefixes_and_word_starts_before_other_matches() {
    let docs = documents(&[
        "zeta/Plan.md",
        "Area.csv",
        "notes/Team plan.md",
        "plans/x.md",
        "explanation.png",
        "Planet.csv",
        "notes/Plan.md",
    ]);
    let ranked = |source: &str, query: &str| -> Vec<String> {
        rank::files(&docs, source, query, LIMIT)
            .into_iter()
            .map(|d| d.path.clone())
            .collect()
    };
    assert_eq!(
        ranked("notes/today.md", "pla"),
        [
            // Prefixes: Markdown, then tables; the closer folder first.
            "notes/Plan.md",
            "zeta/Plan.md",
            "Planet.csv",
            // A word start, then anywhere in the name, then the path.
            "notes/Team plan.md",
            "explanation.png",
            "plans/x.md",
        ]
    );
    // Scattered letters match, and nothing else does.
    assert_eq!(ranked("a.md", "acv"), ["Area.csv", "Planet.csv"]);
    assert!(ranked("a.md", "qqq").is_empty());
    // Every file for an empty query: Markdown, tables, the rest; the
    // document being edited left out.
    assert_eq!(
        ranked("notes/Plan.md", ""),
        [
            "notes/Team plan.md",
            // Two folders away each: the shorter name first.
            "plans/x.md",
            "zeta/Plan.md",
            "Area.csv",
            "Planet.csv",
            "explanation.png"
        ]
    );
}

#[test]
fn matching_ignores_case_and_works_for_cjk_names() {
    let docs = documents(&[
        "笔记/项目计划.md",
        "笔记/计划.md",
        "日本語メモ.md",
        "ÉTÉ.md",
        "Straße.md",
    ]);
    let ranked = |query: &str| -> Vec<String> {
        rank::files(&docs, "index.md", query, LIMIT)
            .into_iter()
            .map(|d| d.path.clone())
            .collect()
    };
    assert_eq!(ranked("计划"), ["笔记/计划.md", "笔记/项目计划.md"]);
    assert_eq!(ranked("メモ"), ["日本語メモ.md"]);
    assert_eq!(ranked("笔记"), ["笔记/计划.md", "笔记/项目计划.md"]);
    assert_eq!(ranked("été"), ["ÉTÉ.md"]);
    assert_eq!(ranked("STRASSE"), Vec::<String>::new());
    assert_eq!(ranked("STRAß"), ["Straße.md"]);
}

#[test]
fn accepting_a_file_writes_the_shortest_target_that_opens_it() {
    let refs = references(
        "notes/today.md",
        &[
            "notes/today.md",
            "projects/Roadmap.md",
            "a/Plan.md",
            "b/Plan.md",
            "data/budget.csv",
            "budget.md",
            "img/logo.png",
        ],
    );
    let sources = Sources {
        references: Some(&refs),
        completion: None,
    };
    // A unique name: bare, without `.md`; the link is closed.
    assert_eq!(accepted("[[Road‸", sources, 0), "[[Roadmap]]‸");
    // A shared name: the workspace path, without `.md`.
    let model = suggest("[[Plan‸", sources).unwrap();
    let inserts: Vec<&str> = model
        .suggestions
        .iter()
        .map(|s| s.insert.as_str())
        .collect();
    assert_eq!(inserts, ["a/Plan", "b/Plan"]);
    // Other files keep their extension; `budget.csv` shares its name with
    // `budget.md`, so it needs its path.
    let model = suggest("[[budget‸", sources).unwrap();
    let inserts: Vec<&str> = model
        .suggestions
        .iter()
        .map(|s| s.insert.as_str())
        .collect();
    assert_eq!(inserts, ["budget", "data/budget.csv"]);
    assert_eq!(accepted("[[logo‸", sources, 0), "[[logo.png]]‸");
    // Each target opens its file.
    for suggestion in suggest("[[‸", sources).unwrap().suggestions {
        let Kind::File { name, folder } = &suggestion.kind else {
            unreachable!()
        };
        let path = if folder.is_empty() {
            name.clone()
        } else {
            format!("{folder}/{name}")
        };
        let resolution = refs.resolve(&suggestion.insert);
        assert!(resolution.exists && !resolution.ambiguous, "{suggestion:?}");
        assert_eq!(resolution.path.as_deref(), Some(path.as_str()));
    }
}

#[test]
fn accepting_completes_or_keeps_the_closing_and_what_follows() {
    let refs = references("a.md", &["Roadmap.md", "Notes.md"]);
    let sources = Sources {
        references: Some(&refs),
        completion: None,
    };
    assert_eq!(accepted("x [[Ro‸]] y", sources, 0), "x [[Roadmap]]‸ y");
    assert_eq!(accepted("x [[Ro‸ad]] y", sources, 0), "x [[Roadmap]]‸ y");
    // A fragment and an alias that follow stay.
    assert_eq!(
        accepted("[[No‸tes#Intro|see]]", sources, 0),
        "[[Notes#Intro|see]]‸"
    );
    // Another link later on the line is not this one's closing.
    assert_eq!(
        accepted("[[Ro‸ and [[x]]", sources, 0),
        "[[Roadmap]]‸ and [[x]]"
    );
    assert_eq!(accepted("[a](Ro‸", sources, 0), "[a](Roadmap.md)‸");
    assert_eq!(accepted("[a](Ro‸) b", sources, 0), "[a](Roadmap.md)‸ b");
}

#[test]
fn link_destinations_are_relative_and_escaped() {
    assert_eq!(target::relative_href("notes/a.md", "notes/b.md"), "b.md");
    assert_eq!(target::relative_href("a.md", "x/y z.md"), "x/y%20z.md");
    assert_eq!(
        target::relative_href("notes/deep/a.md", "other/(1) 50%.md"),
        "../../other/%281%29%2050%25.md"
    );
    assert_eq!(target::relative_href("notes/a.md", "笔记.md"), "../笔记.md");
    let refs = references("notes/a.md", &["notes/a.md", "My Plan.md"]);
    let sources = Sources {
        references: Some(&refs),
        completion: None,
    };
    let written = accepted("[p](pl‸", sources, 0);
    assert_eq!(written, "[p](../My%20Plan.md)‸");
    // What it writes resolves back to the file.
    let href = written.trim_start_matches("[p](").trim_end_matches(")‸");
    assert_eq!(
        refs.markdown(href).unwrap().path.as_deref(),
        Some("My Plan.md")
    );
}

fn outline_index(files: &[(&str, &str)]) -> BacklinkIndex {
    let paths: Vec<&str> = files.iter().map(|(p, _)| *p).collect();
    let index = Arc::new(ReferenceIndex::complete(documents(&paths)));
    let sources: backlinks::SourceCache = files
        .iter()
        .filter_map(|(path, text)| {
            let parsed = backlinks::parse_source(path, text)?;
            Some((
                (*path).to_owned(),
                backlinks::CachedSource {
                    stamp: Default::default(),
                    hash: 0,
                    parsed: Arc::new(parsed),
                },
            ))
        })
        .collect::<HashMap<_, _>>();
    BacklinkIndex::resolve(Arc::new(sources), &index, false)
}

#[test]
fn headings_of_another_document_come_from_the_index() {
    let files = [
        ("a.md", "# A\n"),
        (
            "Guide.md",
            "# Guide\n\n## Getting **Started**\n\n### Install [it](x.md)\n\n## FAQ\n\n## FAQ\n\n## 100% done\n",
        ),
        ("data.csv", "Name,Unit Price,a|b\nx,1,2\n"),
    ];
    let refs = references("a.md", &["a.md", "Guide.md", "data.csv"]);
    let completion = CompletionContext {
        outlines: Some(Arc::new(outline_index(&files))),
        icon_theme: String::new(),
    };
    let sources = Sources {
        references: Some(&refs),
        completion: Some(&completion),
    };
    let model = suggest("[[Guide#‸", sources).unwrap();
    let rows: Vec<(&str, &Kind, &str)> = model
        .suggestions
        .iter()
        .map(|s| (s.label.as_str(), &s.kind, s.insert.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Guide", &Kind::Heading { level: 1 }, "Guide"),
            (
                "Getting Started",
                &Kind::Heading { level: 2 },
                "Getting Started"
            ),
            ("Install it", &Kind::Heading { level: 3 }, "Install it"),
            ("FAQ", &Kind::Heading { level: 2 }, "FAQ"),
            // The second `FAQ` is reached by its numbered slug only.
            ("FAQ", &Kind::Heading { level: 2 }, "faq-1"),
            // `%` would be read as an escape: the slug.
            ("100% done", &Kind::Heading { level: 2 }, "100-done"),
        ]
    );
    // Fuzzy: a word start before scattered letters.
    assert_eq!(
        labels(&suggest("[[Guide#inst‸", sources)),
        ["Install it", "Getting Started"]
    );
    assert_eq!(
        accepted("[[Guide#get‸", sources, 0),
        "[[Guide#Getting Started]]‸"
    );
    // Markdown links name headings by slug.
    assert_eq!(
        accepted("[x](Guide.md#get‸", sources, 0),
        "[x](Guide.md#getting-started)‸"
    );
    // A table offers its columns on the first record.
    let model = suggest("[[data.csv#‸", sources).unwrap();
    let inserts: Vec<&str> = model
        .suggestions
        .iter()
        .map(|s| s.insert.as_str())
        .collect();
    assert_eq!(
        inserts,
        ["row=1&col=Name", "row=1&col=Unit Price", "row=1&col=a%7Cb"]
    );
    assert_eq!(
        accepted("[x](data.csv#unit‸", sources, 0),
        "[x](data.csv#row=1&col=Unit%20Price)‸"
    );
    // A missing document, or one not indexed yet, offers nothing.
    assert!(suggest("[[Nope#‸", sources).is_none());
    let unindexed = Sources {
        references: Some(&refs),
        completion: None,
    };
    assert!(suggest("[[Guide#‸", unindexed).is_none());
}

#[test]
fn headings_of_this_document_are_its_live_headings() {
    let refs = references("a.md", &["a.md", "b.md"]);
    let sources = Sources {
        references: Some(&refs),
        completion: None,
    };
    let text = "# Title\n\n## Fresh *heading*\n\n```\n# not a heading\n```\n\nSee [[#‸";
    assert_eq!(labels(&suggest(text, sources)), ["Title", "Fresh heading"]);
    assert_eq!(
        accepted("# Title\n\n## Next\n\n[[#ne‸", sources, 0),
        "# Title\n\n## Next\n\n[[#Next]]‸"
    );
    // Naming this document is the same as naming none.
    assert_eq!(labels(&suggest("# One\n[[a#‸", sources)), ["One"]);
    assert_eq!(
        accepted("# Big Idea\n[x](#bi‸", sources, 0),
        "# Big Idea\n[x](#big-idea)‸"
    );
    // A lone document (no workspace) still offers its own headings.
    assert_eq!(
        labels(&suggest("# Solo\n[[#‸", Sources::default())),
        ["Solo"]
    );
    assert!(suggest("[[‸", Sources::default()).is_none());
}

#[test]
fn the_list_hangs_under_the_caret_inside_the_pane() {
    // Room below: under the row, from the caret.
    assert_eq!(
        place((100., 20., 40.), (800., 600.), 3),
        Some((96., 44., WIDTH, height(3)))
    );
    // Near the bottom: over the row, as tall as the room above allows.
    let (_, top, _, h) = place((100., 500., 520.), (800., 600.), 50).unwrap();
    assert_eq!(h, MAX_HEIGHT);
    assert_eq!(top + h, 496.);
    // Near the right edge: pulled inside.
    let (left, ..) = place((780., 20., 40.), (800., 600.), 1).unwrap();
    assert_eq!(left, 800. - WIDTH - 6.);
    // No room for a row.
    assert_eq!(place((0., 0., 20.), (800., 40.), 1), None);
}
