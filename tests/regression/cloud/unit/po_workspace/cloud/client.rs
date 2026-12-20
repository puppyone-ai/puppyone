use super::*;
use std::{path::Path, sync::mpsc, thread};

fn read(cache: &Flights<u32>, path: &str, value: u32) -> u32 {
    cache.run(path.into(), || Ok(()), || Ok(value)).unwrap()
}
#[test]
fn listings_are_cached_only_while_watching_and_are_bounded() {
    let cache = Flights::default();
    assert_eq!(read(&cache, "", 1), 1);
    assert_eq!(read(&cache, "", 2), 2);
    cache.state.lock().unwrap().subscriptions = 1;
    assert_eq!(read(&cache, "", 3), 3);
    assert_eq!(read(&cache, "", 4), 3);
    for i in 0..128 {
        read(&cache, &format!("folder{i}"), i);
    }
    assert_eq!(cache.state.lock().unwrap().cached.len(), 128);
    assert_eq!(read(&cache, "", 5), 5);
    cache.state.lock().unwrap().subscriptions = 0;
    cache.invalidate(|_| true);
    assert_eq!(read(&cache, "", 6), 6);
    assert_eq!(read(&cache, "", 7), 7);
}
#[test]
fn change_scope_drops_the_parent_and_subtree_but_preserves_other_listings() {
    for (changed, removed) in [
        ("docs/guide.md", vec!["docs"]),
        ("docs", vec!["", "docs", "docs/deep"]),
    ] {
        let cache = Flights::default();
        cache.state.lock().unwrap().subscriptions = 1;
        for key in ["", "docs", "docs/deep", "docs2", "other"] {
            read(&cache, key, 1);
        }
        let paths = [RelativePath::new(Path::new(changed)).unwrap()];
        cache.invalidate(|key| affected_path(key, &paths, true));
        for key in ["", "docs", "docs/deep", "docs2", "other"] {
            assert_eq!(
                read(&cache, key, 2),
                if removed.contains(&key) { 2 } else { 1 },
                "{changed}: {key}"
            );
        }
        assert!(!affected_path("other", &paths, false));
        assert_eq!(affected_path("docs", &paths, false), changed == "docs");
    }
}
#[test]
fn a_change_during_a_read_reads_again_without_discarding_unrelated_reads() {
    for changed in ["a.md", "b.md"] {
        let cache = Arc::new(Flights::default());
        cache.state.lock().unwrap().subscriptions = 1;
        let worker = cache.clone();
        let (started, start) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let reads = Arc::new(AtomicU64::new(0));
        let counted = reads.clone();
        let task = thread::spawn(move || {
            worker.run(
                "a.md".into(),
                || Ok(()),
                || {
                    // The first read is held while the change lands; a
                    // second one sees the changed bytes.
                    if counted.fetch_add(1, Ordering::AcqRel) == 0 {
                        started.send(()).unwrap();
                        held.recv_timeout(Duration::from_secs(2)).unwrap();
                        Ok(1)
                    } else {
                        Ok(2)
                    }
                },
            )
        });
        start.recv_timeout(Duration::from_secs(2)).unwrap();
        cache.invalidate(|key| key == changed);
        release.send(()).unwrap();
        let superseded = changed == "a.md";
        assert_eq!(task.join().unwrap(), Ok(if superseded { 2 } else { 1 }));
        assert_eq!(
            reads.load(Ordering::Acquire),
            if superseded { 2 } else { 1 }
        );
        // What was read last is what the cache keeps.
        assert_eq!(read(&cache, "a.md", 3), if superseded { 2 } else { 1 });
    }
}
#[test]
fn a_path_that_keeps_changing_through_every_attempt_reports_the_race() {
    let cache = Flights::<u32>::default();
    let reads = AtomicU64::new(0);
    let result = cache.run(
        "a.md".into(),
        || Ok(()),
        || {
            reads.fetch_add(1, Ordering::AcqRel);
            cache.invalidate(|key| key == "a.md");
            Ok(1)
        },
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Io);
    assert_eq!(reads.load(Ordering::Acquire), READ_ATTEMPTS as u64);
}
#[test]
fn errors_are_not_cached_and_authority_is_checked_even_on_cache_hits() {
    let cache = Flights::<u32>::default();
    cache.state.lock().unwrap().subscriptions = 1;
    assert!(
        cache
            .run("a".into(), || Ok(()), || Err(Error::from("network")))
            .is_err()
    );
    assert_eq!(read(&cache, "a", 2), 2);
    assert!(
        cache
            .run(
                "a".into(),
                || Err(model::stale()),
                || panic!("must not dispatch")
            )
            .is_err()
    );
}

#[test]
fn imports_large_files_in_bounded_chunks_and_verifies_the_final_receipt() {
    use crate::workspace::local::{ImportSource, Workspace};
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("movie");
    let bytes = vec![42; 8 * 1024 * 1024 + 1];
    std::fs::write(&source, &bytes).unwrap();
    let ImportSource::Large(mut file, opened) =
        Workspace::read_import_source(&source, Limits::CLOUD.text_bytes).unwrap()
    else {
        panic!("expected a streaming source")
    };
    let mut seen = vec![];
    let mut id = None;
    send_chunks(&mut file, &opened, |body| {
        assert_eq!(
            id.get_or_insert(body["upload_id"].clone()),
            &body["upload_id"]
        );
        assert_eq!(body["offset"], seen.len());
        assert_eq!(body["total_bytes"], bytes.len());
        let part = STANDARD
            .decode(body["content_base64"].as_str().unwrap())
            .unwrap();
        assert!(part.len() <= 4 * 1024 * 1024);
        seen.extend(part);
        Ok(json!({"size":seen.len(),"revision":model::digest(&seen)}))
    })
    .unwrap();
    assert_eq!(seen, bytes);
    let error = send_chunks(&mut file, &opened, |body| {
        Ok(json!({"size":(body["offset"].as_u64().unwrap() + 4 * 1024 * 1024).min(opened.len()),"revision":"incorrect"}))
    }).unwrap_err();
    assert_eq!(error.kind, ErrorKind::OutcomeUnknown);
}

#[test]
fn imports_enforce_the_decimal_gigabyte_ceiling_without_reading_the_whole_file() {
    use crate::workspace::local::{ImportSource, Workspace};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("movie");
    let file = std::fs::File::create(&source).unwrap();
    file.set_len(1_000_000_000).unwrap();
    assert!(matches!(
        Workspace::read_import_source(&source, Limits::CLOUD.text_bytes),
        Ok(ImportSource::Large(_, _))
    ));
    file.set_len(1_000_000_001).unwrap();
    assert!(Workspace::read_import_source(&source, Limits::CLOUD.text_bytes).is_err());
}
