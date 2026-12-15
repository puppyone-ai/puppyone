use super::*;
use core::prelude::v1::test;

#[test]
fn dedup_local_roots_keeps_ancestors_and_includes_uncovered_current() {
    let home = PathBuf::from("/Users/test");
    let repo = PathBuf::from("/Users/test/project/puppyone-qubits");
    let sub = repo.join("puppy-one-rust");
    let downloads = PathBuf::from("/Users/test/Downloads");
    let other = PathBuf::from("/Users/test/Documents/notes");

    let roots = dedup_local_roots(
        vec![
            (sub.clone(), "puppy-one-rust".into()),
            (repo.clone(), "puppyone-qubits".into()),
            (downloads.clone(), "Downloads".into()),
        ],
        Some(&sub),
        &home,
    );
    assert_eq!(
        roots,
        vec![
            (repo.clone(), "puppyone-qubits".into()),
            (downloads.clone(), "Downloads".into()),
        ],
        "nested subfolder is deduplicated under its ancestor root"
    );

    let with_other = dedup_local_roots(roots, Some(&other), &home);
    assert_eq!(with_other[0], (other, "notes".into()));
}

#[test]
fn breadcrumb_segments_and_auto_expand_ancestors_follow_root_hierarchy() {
    let repo = PathBuf::from("/Users/test/project/puppyone-qubits");
    let rust = repo.join("puppy-one-rust");
    let src = rust.join("src");
    let app = src.join("app");
    let roots = vec![(repo.clone(), "puppyone-qubits".into())];

    assert_eq!(
        breadcrumb_segments(&rust, &roots),
        vec![
            ("puppyone-qubits".into(), repo.clone()),
            ("puppy-one-rust".into(), rust.clone()),
        ]
    );
    assert_eq!(ancestors_to_expand(&repo, &roots), Vec::<PathBuf>::new());
    assert_eq!(ancestors_to_expand(&rust, &roots), vec![repo.clone()]);
    assert_eq!(
        ancestors_to_expand(&app, &roots),
        vec![repo.clone(), rust.clone(), src.clone()]
    );

    assert_eq!(
        visible_breadcrumb_slots(2),
        vec![BreadcrumbSlot::Segment(0), BreadcrumbSlot::Segment(1)]
    );
    assert_eq!(
        visible_breadcrumb_slots(3),
        vec![
            BreadcrumbSlot::Segment(0),
            BreadcrumbSlot::Segment(1),
            BreadcrumbSlot::Segment(2),
        ]
    );
    assert_eq!(
        visible_breadcrumb_slots(4),
        vec![
            BreadcrumbSlot::Segment(0),
            BreadcrumbSlot::Ellipsis,
            BreadcrumbSlot::Segment(2),
            BreadcrumbSlot::Segment(3),
        ]
    );
}
