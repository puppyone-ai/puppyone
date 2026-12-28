use super::*;
use crate::cloud_access::account::responding_account_fixture;
use crate::server_access::connections::runtime;

#[test]
fn same_user_and_generation_in_a_new_login_cannot_inherit_routes() {
    let login = || responding_account_fixture(Arc::new(|_| panic!("no network"))).0;
    let first = login();
    let second = login();
    let a = first.signed_in_binding().unwrap();
    let b = second.signed_in_binding().unwrap();
    assert_eq!(a.user, b.user);
    assert_eq!(a.environment, b.environment);
    assert_eq!(a.epoch, b.epoch);
    assert_ne!(a.instance, b.instance);
    let mut access = ComputerAccess::default();
    let old = access.connections(&first, &a).unwrap();
    assert!(Arc::ptr_eq(&old, &access.connections(&first, &a).unwrap()));
    let current = access.connections(&second, &b).unwrap();
    assert!(!Arc::ptr_eq(&old, &current));
    assert!(access.connections(&second, &a).is_none());
    assert_eq!(access.binding(), Some(&b));
    assert!(Arc::ptr_eq(
        &current,
        &access.connections(&second, &b).unwrap()
    ));
    assert_eq!(
        runtime().block_on(old.catalog()).unwrap_err().code,
        "cancelled"
    );
    drop(access);
    assert_eq!(
        runtime().block_on(current.catalog()).unwrap_err().code,
        "cancelled"
    );
}

#[test]
fn signing_out_cancels_a_pending_catalog_even_if_the_adapter_answers_late() {
    let (started, notified) = std::sync::mpsc::channel();
    let (finish, gate) = std::sync::mpsc::channel();
    let gate = std::sync::Mutex::new(gate);
    let (broker, _) = responding_account_fixture(Arc::new(move |_| {
        started.send(()).unwrap();
        let _ = gate
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10));
        Ok(serde_json::json!({"devices":[]}))
    }));
    let mut access = ComputerAccess::default();
    let owner = broker.signed_in_binding().unwrap();
    let servers = access.connections(&broker, &owner).unwrap();
    let pending = runtime().spawn(async move { servers.catalog().await });
    notified
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    access.clear();
    let result = runtime()
        .block_on(async { tokio::time::timeout(std::time::Duration::from_secs(2), pending).await });
    finish.send(()).unwrap();
    assert_eq!(result.unwrap().unwrap().unwrap_err().code, "cancelled");
}
