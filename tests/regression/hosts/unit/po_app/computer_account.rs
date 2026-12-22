use super::*;

#[tokio::test]
async fn cli_restore_and_logout_keep_another_client_signed_in() {
    use po_workspace::cloud::auth::account_fixture;
    let (desktop, _) = account_fixture();
    let (broker, browser) = account_fixture();
    let session = Session {
        broker,
        browser,
        _lock: tempfile::tempfile().unwrap(),
    };
    assert!(session.authorize(Action::List).await.unwrap().is_some());
    assert!(session.authorize(Action::Logout).await.unwrap().is_none());
    assert!(session.authorize(Action::List).await.is_err());
    assert!(desktop.signed_in_binding().is_some());
    session.close().await.unwrap();
}
