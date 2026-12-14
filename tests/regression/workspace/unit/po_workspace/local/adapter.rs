use super::*;
use notify::{
    Event, EventKind,
    event::{Flag, ModifyKind, RenameMode},
};

#[test]
fn root_notifications_keep_both_rename_paths_and_ignore_git_internals() {
    let root = Path::new("/project");
    let event = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
        .add_path(root.join("old/image.png"))
        .add_path(root.join("new/image.png"))
        .add_path(root.join(".git/index"));
    let Some(WatchEvent::Changed(paths)) = change_hint(root, Ok(event)) else {
        panic!("scoped paths required")
    };
    assert_eq!(
        paths.iter().map(|p| p.as_path()).collect::<Vec<_>>(),
        [Path::new("old/image.png"), Path::new("new/image.png")]
    );
    let event = Event::new(EventKind::Any).add_path(root.join(".git/objects/abc"));
    assert!(change_hint(root, Ok(event)).is_none());
}

/// `workspaceMutationPipeline`: a save's rename/change burst with its
/// staging file names its target once; a large edit coalesces into one
/// lossless, deduplicated batch; past 256 paths, or with any unknown
/// path, the batch becomes a scoped full refresh of this root.
#[test]
fn bursts_coalesce_losslessly_and_degrade_to_a_scoped_refresh() {
    let root = Path::new("/project");
    let event = |kind, path: &str| {
        change_hint(root, Ok(Event::new(kind).add_path(root.join(path)))).unwrap_or(
            // A burst of staging files alone names nothing.
            WatchEvent::Changed(Vec::new()),
        )
    };
    let rename = EventKind::Modify(ModifyKind::Name(RenameMode::Any));
    let change = EventKind::Modify(ModifyKind::Any);
    let save = [
        event(rename, ".note.md.puppyone-123-a1b2.tmp"),
        event(rename, ".puppyone-rust-5f1c.tmp"),
        event(rename, "note.md"),
        event(change, "note.md"),
        event(rename, "note.md"),
    ]
    .into_iter()
    .reduce(WatchEvent::coalesce)
    .unwrap();
    assert!(
        matches!(&save, WatchEvent::Changed(paths) if paths.iter().map(|p| p.as_path()).eq([Path::new("note.md")])),
        "{save:?}"
    );

    let paths: Vec<String> = (0..200).map(|n| format!("generated/file-{n}.ts")).collect();
    let batch = paths
        .iter()
        .map(|path| event(change, path))
        .chain([event(rename, &paths[0]), event(change, &paths[0])])
        .reduce(WatchEvent::coalesce)
        .unwrap();
    let WatchEvent::Changed(batch) = batch else {
        panic!("a 200-file edit stays scoped")
    };
    assert!(
        batch
            .iter()
            .map(|p| p.as_path())
            .eq(paths.iter().map(Path::new))
    );

    let storm = (0..=256)
        .map(|n| event(change, &format!("generated/file-{n}.ts")))
        .reduce(WatchEvent::coalesce)
        .unwrap();
    assert!(matches!(storm, WatchEvent::Invalidated));
    let mixed = event(change, "known.md").coalesce(WatchEvent::Invalidated);
    assert!(matches!(mixed, WatchEvent::Invalidated));
}

#[test]
fn overflow_unknown_and_outside_root_changes_force_revalidation() {
    let root = Path::new("/project");
    for event in [
        Event::new(EventKind::Any),
        Event::new(EventKind::Any).add_path(Path::new("/outside/image.png").into()),
        Event::new(EventKind::Any)
            .add_path(root.join("image.png"))
            .set_flag(Flag::Rescan),
    ] {
        assert!(matches!(
            change_hint(root, Ok(event)),
            Some(WatchEvent::Invalidated)
        ));
    }
    let mut event = Event::new(EventKind::Any);
    for n in 0..257 {
        event = event.add_path(root.join(format!("{n}.png")));
    }
    assert!(matches!(
        change_hint(root, Ok(event)),
        Some(WatchEvent::Invalidated)
    ));
    assert!(matches!(
        change_hint(root, Err(notify::Error::generic("watch unavailable"))),
        Some(WatchEvent::Failed(_))
    ));
}
