use super::*;
use core::prelude::v1::test;

/// The list the product publishes (v0.4.4 5e87974ef
/// `createFileModeExtensions` over `shared/fileFormats.json`).
#[test]
fn a_file_window_opens_the_products_extensions() {
    assert_eq!(
        file_mode_extensions(),
        [
            ".copilotmd",
            ".csv",
            ".htm",
            ".html",
            ".jmd",
            ".litcoffee",
            ".markdn",
            ".markdown",
            ".md",
            ".mdown",
            ".mdtext",
            ".mdtxt",
            ".mdwn",
            ".mdx",
            ".mkd",
            ".mkdn",
            ".ron",
            ".ronn",
            ".workbook",
        ]
    );
}

#[test]
fn markdown_csv_and_html_pages_open_on_their_own() {
    for (name, opens) in [
        ("notes.md", true),
        ("Notes.MARKDOWN", true),
        ("table.csv", true),
        ("page.html", true),
        ("page.htm", true),
        ("view.php", false),
        ("photo.png", false),
        ("main.rs", false),
    ] {
        assert_eq!(is_file_mode_file(Path::new(name)), opens, "{name}");
    }
    let target = FileTarget::of(PathBuf::from("/a/b/notes.md")).unwrap();
    assert_eq!(target.root, PathBuf::from("/a/b"));
    assert_eq!(target.name, "notes.md");
    assert_eq!(target.admission, Admission::Unavailable);
}

#[test]
fn file_mode_admission_matches_the_published_extensions_and_requires_a_stem() {
    for name in [
        "a.md",
        "a.markdown",
        "A.MD",
        "/x/y/a.mdx",
        "a.csv",
        "A.CSV",
        "a.html",
        "a.htm",
        "/x/y/A.HTML",
        "/x/review.agent.md",
    ] {
        assert!(is_file_mode_file(Path::new(name)), "{name}");
    }
    for name in [
        "a.pdf", "a.yaml", "a.png", "a", "a.xlsx", "a.tsv", "a.ejs", "a.jsp", "a.php", ".md",
        "/x/.csv", "", "/",
    ] {
        assert!(!is_file_mode_file(Path::new(name)), "{name}");
    }
    let extensions = file_mode_extensions();
    for extension in &extensions {
        assert_eq!(extension, &extension.to_lowercase());
        assert!(extension.starts_with('.'));
        assert!(
            !extensions
                .iter()
                .any(|other| other != extension && extension.ends_with(other))
        );
        assert!(is_file_mode_file(Path::new(&format!("note{extension}"))));
        assert!(
            !is_file_mode_file(Path::new(extension)),
            "bare extension: {extension}"
        );
    }
    assert!(
        !extensions
            .iter()
            .any(|extension| extension == ".agent.md" || extension == ".ejs")
    );
}

#[test]
fn a_file_over_the_editor_limit_is_never_read() {
    let temp = tempfile::tempdir().unwrap();
    let (small, large) = (temp.path().join("small.md"), temp.path().join("large.md"));
    std::fs::write(&small, "# Small\n").unwrap();
    std::fs::write(&large, vec![b'x'; MAX_EDITOR_BYTES as usize + 1]).unwrap();
    assert_eq!(
        FileTarget::of(small.clone()).unwrap().admission,
        Admission::Readable
    );
    assert_eq!(
        FileTarget::of(large).unwrap().admission,
        Admission::TooLarge
    );
    std::fs::File::create(&small)
        .unwrap()
        .set_len(MAX_EDITOR_BYTES)
        .unwrap();
    assert_eq!(
        FileTarget::of(small).unwrap().admission,
        Admission::Readable
    );
    assert_eq!(
        FileTarget::of(temp.path().join("missing.md"))
            .unwrap()
            .admission,
        Admission::Unavailable
    );
    let folder = FileTarget::of(temp.path().to_path_buf()).unwrap();
    assert_eq!(folder.admission, Admission::Unavailable);
}
