use super::*;
use core::prelude::v1::test;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

fn settle(cx: &mut gpui::TestAppContext, mut done: impl FnMut(&mut gpui::TestAppContext) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the association did not settle"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `repositoryContextRecovery.test.ts`: `defers hidden-window retries
/// until visible and removes listeners on disposal`. Cloud answers 503
/// throughout: the retry that comes due while the window is hidden does
/// not run, nor does a focus probe; showing the window reads once more;
/// after the context is gone nothing reads again.
#[gpui::test]
fn a_hidden_window_defers_its_retries_until_it_is_visible(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let asked = Arc::new(AtomicUsize::new(0));
    let responder: po_client::cloud_access::account::Responder = Arc::new({
        let asked = asked.clone();
        move |request| {
            if request.path.ends_with("/repository-context") {
                asked.fetch_add(1, Ordering::SeqCst);
            }
            Err(po_client::cloud_access::account::Error::Http(503))
        }
    });
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    cx.update(|cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle(cx, |cx| {
        cx.update(|cx| crate::features::cloud::account::has_account(cx))
    });
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    for args in [
        &["init", "-q"][..],
        &[
            "remote",
            "add",
            "origin",
            "http://127.0.0.1:18080/git/project-a.git",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
    }
    let reads = || asked.load(Ordering::SeqCst);
    let cloud = cx.new(|_| RepositoryCloud::new());
    cloud.update(cx, |c, cx| {
        c.set_visible(false, cx);
        c.sync(Some(&root), true, cx);
    });
    let settled = |cx: &mut gpui::TestAppContext| {
        !matches!(
            cloud.read_with(cx, |c, _| c.context.clone()),
            Association::Resolving
        )
    };
    settle(cx, |cx| reads() == 1 && settled(cx));
    // The retry comes due while hidden; a focus probe waits too.
    cx.executor().advance_clock(Duration::from_secs(60));
    cloud.update(cx, |c, cx| c.probe(cx));
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(reads(), 1, "a hidden window does not read again");
    cloud.update(cx, |c, cx| c.set_visible(true, cx));
    cx.executor().advance_clock(Duration::ZERO);
    settle(cx, |cx| reads() == 2 && settled(cx));
    // The context goes away: its pending retry and probes go with it.
    cloud.update(cx, |c, cx| c.sync(None, true, cx));
    cloud.update(cx, |c, cx| c.probe(cx));
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(reads(), 2);
}
