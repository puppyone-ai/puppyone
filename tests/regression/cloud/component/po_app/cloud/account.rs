use super::*;
use core::prelude::v1::test;
#[gpui::test]
fn public_account_projection_observes_restore_and_logout_without_a_native_vault(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        install(false, cx);
        assert!(cx.try_global::<CloudAccountService>().is_none());
    });
    let (broker, browser) = po_client::cloud_access::account::account_fixture();
    // Explicit renewal exercises the same asynchronous startup path even
    // though the fixture already owns an authenticated in-memory login.
    broker.restore();
    let account = cx.new(|cx| CloudAccount::attach(broker, browser, DeploymentMonitor::fixture(DeploymentCapabilities::LEGACY), cx));
    cx.update(|cx| cx.set_global(CloudAccountService(account.clone())));
    for expected in [Status::Authenticated, Status::SignedOut] {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        loop {
            cx.run_until_parked();
            if account.read_with(cx, |s, _| {
                s.snapshot.as_ref().is_some_and(|v| v.status == expected)
            }) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        account.read_with(cx, |s, _| {
            let snapshot = s.snapshot.as_ref().unwrap();
            if expected == Status::Authenticated {
                assert_eq!(
                    snapshot.account.as_ref().unwrap().email,
                    "alice@example.test"
                );
            } else {
                assert!(snapshot.account.is_none());
            }
        });
        cx.update(|cx| assert_eq!(has_account(cx), expected == Status::Authenticated));
        if expected == Status::Authenticated {
            account.update(cx, |s, _| s.sign_out());
        }
    }
    account.update(cx, |s, cx| assert!(!s.prepare_close(cx).unwrap()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while !account.read_with(cx, |s, _| s.close_ready) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    account.update(cx, |s, cx| {
        assert!(s.prepare_close(cx).unwrap());
        assert!(s.admitted().is_none());
    });
}

#[test]
fn localized_cloud_auth_error_messages_give_actionable_os_guidance() {
    use crate::platform::os::Os;
    let prev = crate::localization::current_code();
    crate::localization::set_current("zh-Hans");
    let mac_zh = error_message_for_os(Error::SecureStorage, Some(Status::SignedOut), Os::Macos);
    assert!(mac_zh.contains("钥匙串访问"), "{mac_zh}");
    let win_zh = error_message_for_os(Error::Unsupported, Some(Status::SignedOut), Os::Windows);
    assert!(win_zh.contains("Windows 凭据管理器"), "{win_zh}");
    let linux_zh = error_message_for_os(Error::SecureStorage, Some(Status::SignedOut), Os::Linux);
    assert!(linux_zh.contains("GNOME Keyring"), "{linux_zh}");
    assert!(!linux_zh.contains("重启"), "{linux_zh}");
    let locked = error_message_for_os(Error::SecureStorageLocked, Some(Status::SignedOut), Os::Linux);
    assert!(locked.contains("已锁定") && !locked.contains("安装"), "{locked}");
    let signout_zh = error_message_for_os(
        Error::SecureStorage,
        Some(Status::StorageBlocked),
        Os::Macos,
    );
    assert!(signout_zh.contains("退出登录"), "{signout_zh}");

    crate::localization::set_current("en");
    let mac_en = error_message_for_os(Error::SecureStorage, Some(Status::SignedOut), Os::Macos);
    assert!(mac_en.contains("Keychain Access"), "{mac_en}");
    crate::localization::set_current(&prev);
}

#[gpui::test]
fn displayed_account_does_not_mean_the_directory_or_picker_is_ready(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_signed_in_fixture(cx);
        let service = account(cx).unwrap();
        for (phase, ready) in [
            (Status::Restoring, false),
            (Status::SigningIn, false),
            (Status::Authenticated, true),
            (Status::Refreshing, true),
            (Status::Offline, true),
            (Status::SigningOut, false),
            (Status::StorageBlocked, false),
            (Status::SignedOut, false),
        ] {
            service.update(cx, |account, _| {
                account.snapshot.as_mut().unwrap().status = phase
            });
            assert!(snapshot(cx).unwrap().account.is_some());
            assert_eq!(has_account(cx), ready, "{phase:?}");
            assert_eq!(broker_and_binding(cx).is_some(), ready, "{phase:?}");
        }
    });
}
