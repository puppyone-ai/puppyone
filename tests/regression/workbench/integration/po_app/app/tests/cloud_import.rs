//! A drop into a hosted Project says how many files came in, once; a local
//! workspace keeps its quiet behaviour.
use super::*;
use crate::app::explorer::SessionEvent;
use core::prelude::v1::test;
use gpui::TestAppContext;
use std::time::Duration;

fn emit(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    imported: usize,
    failed: usize,
    cloud: bool,
) {
    let session = view.read_with(cx, |s, _| s.explorer.session.clone());
    session.update(cx, |_, cx| {
        let cloud = cloud.then(|| {
            let authority = crate::features::cloud::account::broker_and_binding(cx)
                .map(|(_, b)| crate::documents::AuthorityKey::from_binding(&b))
                .unwrap_or_else(|| crate::documents::AuthorityKey {
                    environment: "fixture".into(),
                    user: "test".into(),
                    instance: uuid::Uuid::nil(),
                    epoch: 1,
                });
            ("project-a".into(), authority)
        });
        cx.emit(SessionEvent::FilesImported {
            imported,
            failed,
            cloud,
        })
    });
    draw(cx);
}
fn added(n: usize) -> String {
    crate::localization::tf("native.cloudImport.added", &[("count", n.into())])
}
fn failed(n: usize) -> String {
    crate::localization::tf("native.cloudImport.failed", &[("count", n.into())])
}
fn shows(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.debug_bounds(Box::leak(
        format!("floating-notice-message:{text}").into_boxed_str(),
    ))
    .is_some()
}
fn open_folder(view: &Entity<Shell>, cx: &mut VisualTestContext) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("a.md"), "a").unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    view.update(cx, |s, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(root.clone())))
    });
    settle_cloud(view, cx, "the folder", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(root.as_path())
    });
    temp
}

#[gpui::test]
fn a_cloud_drop_shows_its_count_once_and_goes_after_four_seconds(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let _dir = open_folder(&view, cx);
    emit(&view, cx, 3, 0, true);
    assert!(shows(cx, &added(3)));
    cx.executor().advance_clock(Duration::from_millis(3900));
    draw(cx);
    assert!(shows(cx, &added(3)));
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    draw(cx);
    assert!(!shows(cx, &added(3)));
}

#[gpui::test]
fn a_partial_drop_says_what_could_not_be_added(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let _dir = open_folder(&view, cx);
    emit(&view, cx, 2, 1, true);
    assert!(shows(cx, &format!("{} {}", added(2), failed(1))));
    emit(&view, cx, 0, 2, true);
    assert!(shows(cx, &failed(2)));
}

#[gpui::test]
fn a_failed_cloud_import_offers_storage_only_on_a_fresh_owner_read_without_auto_checkout(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{account, owner_of};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let (view, cx) = setup(cx);
    let reads = Arc::new(AtomicUsize::new(0));
    let usage = reads.clone();
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new(move |request| {
        let path = request.path.as_str();
        if path.ends_with("/projects/") {
            return Ok(serde_json::json!({"code":0,"data":[{
                "id":"project-a", "org_id":"org-personal", "name":"Cloud", "updated_at":"2026-10-01T00:00:00Z"
            }]}));
        }
        if path.ends_with("/organizations/org-personal/access") {
            return Ok(
                serde_json::json!({"org_id":"org-personal","user_id":"alice","role":"owner","can_manage_billing":true}),
            );
        }
        if path.ends_with("/billing/organizations/org-personal/usage") {
            let used = if usage.fetch_add(1, Ordering::SeqCst) == 0 {
                99
            } else {
                100
            };
            return Ok(
                serde_json::json!({"runtime":{"org_id":"org-personal"},"storage":{"logical_bytes":used, "limit_bytes":100}}),
            );
        }
        assert!(!path.contains("/checkout"));
        base(request)
    });
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.experimental.cloud_workspace = true)
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "project catalog", &|_, cx| {
        owner_of("project-a", cx).is_some()
    });
    view.update(cx, |s, cx| s.open_cloud("project-a".into(), cx));
    settle_cloud(&view, cx, "hosted files", &|s, cx| {
        s.cloud.read(cx).hosted().as_deref() == Some("project-a")
    });
    let label = crate::localization::t("native.billing.storageFull");
    let selector: &'static str =
        Box::leak(format!("floating-notice-action:{label}").into_boxed_str());
    emit(&view, cx, 2, 1, true);
    settle_cloud(&view, cx, "independent usage read", &|_, _| {
        reads.load(Ordering::SeqCst) == 1
    });
    assert!(cx.debug_bounds(selector).is_none());
    emit(&view, cx, 0, 1, true);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let button = loop {
        cx.run_until_parked();
        draw(cx);
        if let Some(button) = cx.debug_bounds(selector) {
            break button;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "storage reading never arrived"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(shows(cx, &failed(1)));
    view.read_with(cx, |s, cx| assert!(!s.modal(cx)));
    cx.simulate_click(button.center(), Modifiers::none());
    settle_cloud(&view, cx, "explicit storage review", &|s, cx| {
        s.top_dialog(cx).as_deref() == Some("Billing")
    });
}

#[gpui::test]
fn the_notice_waits_while_the_pointer_is_on_it(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let _dir = open_folder(&view, cx);
    emit(&view, cx, 1, 0, true);
    let cloud = view.read_with(cx, |s, _| s.cloud.clone());
    cloud.update(cx, |c, cx| c.import_notice_hover(true, cx));
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    draw(cx);
    assert!(shows(cx, &added(1)));
    cloud.update(cx, |c, cx| c.import_notice_hover(false, cx));
    draw(cx);
    assert!(!shows(cx, &added(1)));
}

#[gpui::test]
fn a_local_drop_shows_no_notice(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let _dir = open_folder(&view, cx);
    emit(&view, cx, 3, 1, false);
    assert!(!shows(cx, &added(3)));
    assert!(!shows(cx, &format!("{} {}", added(3), failed(1))));
}
