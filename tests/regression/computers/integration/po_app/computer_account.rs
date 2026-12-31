use super::*;
use po_client::cloud_access::account::account_fixture;

async fn client(path: &Path) -> Session {
    let (broker, browser) = account_fixture();
    Session {
        broker,
        capabilities: |_| DeploymentCapabilities::LEGACY,
        browser,
        lock: Some(acquire(path).await.unwrap()),
        generation: Generation(path.join("login.id")),
        id: None,
    }
}

#[tokio::test]
async fn login_lock_is_released_before_command_and_logout_revokes_all_generations() {
    let dir = tempfile::tempdir().unwrap();
    let (desktop, _) = account_fixture();
    let action = Action::Execute {
        scope: Default::default(),
        computer: "Studio Mac",
        script: "pwd",
    };
    let mut first = client(dir.path()).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(80), acquire(dir.path()))
            .await
            .is_err()
    );
    let _first_hosts = first.authorize(&action).await.unwrap().unwrap();
    let mut second = client(dir.path()).await;
    let _second_hosts = second.authorize(&action).await.unwrap().unwrap();
    assert!(first.current() && second.current());
    let mut logout = client(dir.path()).await;
    assert!(logout.authorize(&Action::Logout).await.unwrap().is_none());
    assert!(!first.current() && !second.current());
    assert!(logout.authorize(&action).await.is_err());
    logout.generation.current().unwrap();
    assert!(!first.current());
    assert!(desktop.signed_in_binding().is_some());
    first.close().await.unwrap();
    second.close().await.unwrap();
    logout.close().await.unwrap();
}

#[tokio::test]
async fn deployment_must_allow_personal_computers_before_cli_access() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = client(dir.path()).await;
    session.capabilities = |_| DeploymentCapabilities::LOCAL;
    let result = session
        .authorize(&Action::Execute {
            scope: Default::default(),
            computer: "Studio",
            script: "pwd",
        })
        .await;
    assert!(matches!(result, Err(reason) if reason.contains("unavailable on this deployment")));
    assert!(session.id.is_none());
    session.close().await.unwrap();
}
