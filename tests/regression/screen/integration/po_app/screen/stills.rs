use super::super::{
    MachineScreen, PreferencesStore, StreamPhase,
    component_tests::{install_screen_account, wait_for_account},
};
use crate::platform::screen::FramePayload;
use gpui::{AppContext, TestAppContext};
use po_client::{cloud_access::account::Status, server_access::screen::stream::ScreenFrame};

/// What a computer last showed survives a restart, for the account that saw it.
#[gpui::test]
async fn the_last_picture_is_kept_for_the_next_launch_and_goes_with_access(
    cx: &mut TestAppContext,
) {
    use po_client::application::computers::ConnectionTarget;
    let (broker, binding) = install_screen_account(cx).await;
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("screen-stills");
    let launch = |cx: &mut TestAppContext| {
        let root = root.clone();
        let binding = binding.clone();
        cx.add_window(move |window, cx| {
            let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
            let mut screen = MachineScreen::new(preferences, window, cx);
            screen.stills.keep_in(root);
            screen.restore_stills_of(binding, cx);
            screen
        })
    };
    let key = |id: &str| ConnectionTarget::Remote(id.into());
    let files = || {
        std::fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|account| std::fs::read_dir(account.path()).into_iter().flatten())
            .count()
    };
    let settle = |cx: &mut TestAppContext, expected: usize| {
        for _ in 0..200 {
            cx.run_until_parked();
            if files() == expected {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("expected {expected} files, found {}", files());
    };
    let see = |s: &mut MachineScreen, id: &str, cx: &mut gpui::Context<MachineScreen>| {
        s.bind_personal_account(Some((id.into(), binding.clone())), cx);
        s.shown = true;
        s.display_id = Some("internal".into());
        s.phase = StreamPhase::Connecting;
        s.present_payload(
            FramePayload::Cpu(ScreenFrame {
                width: 2,
                height: 1,
                bgra: vec![1, 2, 3, 255, 4, 5, 6, 255],
            }),
            cx,
        );
    };

    let first = launch(cx);
    first
        .update(cx, |s, _, cx| {
            see(s, "mac", cx);
            see(s, "pc", cx);
            s.close(cx);
            assert!(s.last_picture(&key("mac"), 0., false, cx).is_some());
        })
        .unwrap();
    settle(cx, 2);
    #[cfg(unix)]
    for account in std::fs::read_dir(&root).unwrap().flatten() {
        use std::os::unix::fs::PermissionsExt;
        for file in std::fs::read_dir(account.path()).unwrap().flatten() {
            let mode = file.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "only this user may read it");
        }
    }

    let second = launch(cx);
    settle(cx, 2);
    second
        .update(cx, |s, _, cx| {
            for id in ["mac", "pc"] {
                let (_, seen) = s.last_picture(&key(id), 0., false, cx).unwrap();
                assert!(seen.is_some_and(|at| at > 0));
            }
            assert!(s.last_picture(&key("other"), 0., false, cx).is_none());
            // The same monitor as in the picture is opened again.
            s.bind_personal_account(Some(("pc".into(), binding.clone())), cx);
            assert_eq!(s.display_id.as_deref(), Some("internal"));
            // The computer left this account: nothing of it stays.
            s.retire_home_monitor(&key("pc"), cx);
            assert!(s.last_picture(&key("pc"), 0., false, cx).is_none());
        })
        .unwrap();
    settle(cx, 1);

    // Another account finds nothing, and what was there is gone.
    let mut stranger = binding.clone();
    stranger.user = "someone-else".into();
    second
        .update(cx, |s, _, cx| s.restore_stills_of(stranger, cx))
        .unwrap();
    settle(cx, 0);

    first
        .update(cx, |s, _, cx| {
            s.restore_stills_of(binding.clone(), cx);
            see(s, "mac", cx);
            s.close(cx);
        })
        .unwrap();
    settle(cx, 1);
    broker.sign_out();
    wait_for_account(cx, Status::SignedOut).await;
    first
        .update(cx, |s, _, cx| {
            s.forget_home_account(cx);
            assert!(s.last_picture(&key("mac"), 0., false, cx).is_none());
        })
        .unwrap();
    assert!(!root.exists(), "signing out leaves no picture behind");
}
