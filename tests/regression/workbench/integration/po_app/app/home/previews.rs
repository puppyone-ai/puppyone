use super::*;
use core::prelude::v1::test;

#[test]
fn cloud_previews_rank_html_md_csv_other_and_skip_dotfiles_and_folders() {
    let entries = vec![
        TreeEntry {
            name: ".env".into(),
            kind: "file".into(),
        },
        TreeEntry {
            name: "docs".into(),
            kind: "folder".into(),
        },
        TreeEntry {
            name: "notes.txt".into(),
            kind: "file".into(),
        },
        TreeEntry {
            name: "revenue.tsv".into(),
            kind: "file".into(),
        },
        TreeEntry {
            name: "README.md".into(),
            kind: "markdown".into(),
        },
        TreeEntry {
            name: "dashboard.html".into(),
            kind: "html".into(),
        },
    ];
    let previews = select_cloud_previews(&entries);
    assert_eq!(
        previews,
        vec![
            ProjectAssetPreview {
                name: "dashboard.html".into(),
                kind: PreviewKind::Html,
            },
            ProjectAssetPreview {
                name: "README.md".into(),
                kind: PreviewKind::Md,
            },
            ProjectAssetPreview {
                name: "revenue.tsv".into(),
                kind: PreviewKind::Csv,
            },
        ]
    );
}

#[test]
fn local_previews_read_only_visible_top_level_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("subdir")).unwrap();
    std::fs::write(dir.path().join(".hidden.md"), "secret").unwrap();
    std::fs::write(dir.path().join("zeta.md"), "# Zeta").unwrap();
    std::fs::write(dir.path().join("alpha.md"), "# Alpha").unwrap();
    std::fs::write(dir.path().join("index.htm"), "<h1>Hi</h1>").unwrap();
    let previews = select_local_previews(dir.path());
    assert_eq!(
        previews,
        vec![
            ProjectAssetPreview {
                name: "index.htm".into(),
                kind: PreviewKind::Html,
            },
            ProjectAssetPreview {
                name: "alpha.md".into(),
                kind: PreviewKind::Md,
            },
            ProjectAssetPreview {
                name: "zeta.md".into(),
                kind: PreviewKind::Md,
            },
        ]
    );
}
