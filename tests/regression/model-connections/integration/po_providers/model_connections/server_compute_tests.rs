//! A PuppyOne Server spends PuppyOne compute with model tokens, never a
//! person's credential: it keeps one token until shortly before it
//! expires, replaces one the Cloud refuses, reads its directory and the
//! balance its token spends, and streams a turn on the token route.
use super::*;
use std::sync::{Arc, Mutex};
use crate::agent::model_connections::fake_managed_cloud::{
    self, MODEL, REPLY, RESERVATION, SharedCloud,
};
use crate::agent::model_connections::{
    ComputeAccount, ModelConnectionService, ServiceComputeAccount,
};
use crate::agent::runtimes::puppyone_agent::model_client;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

const OWNER: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";

/// Whom a Server bills, in memory: one account on `api`, issuing tokens
/// through `cloud` the way a cloud computer asks for its own.
struct Owner {
    session: Mutex<Option<ServerModelSession>>,
    issued: AtomicU64,
    api: String,
}
impl Owner {
    fn new(api: &str, payments: bool) -> Arc<Self> {
        let binding = server_binding(api, OWNER, uuid::Uuid::nil(), 0).unwrap();
        Arc::new(Self {
            session: Mutex::new(Some(ServerModelSession { binding, payments })),
            issued: AtomicU64::new(0),
            api: api.to_owned(),
        })
    }
}
impl ModelTokenSource for Owner {
    fn session(&self) -> Option<ServerModelSession> {
        self.session.lock().unwrap().clone()
    }
    fn issue(&self, _session: &ServerModelSession) -> Issuing {
        self.issued.fetch_add(1, Ordering::SeqCst);
        let url = format!(
            "{}/hosts/devices/0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f/model-token",
            self.api
        );
        Box::pin(async move {
            let response = reqwest::Client::new()
                .post(url)
                .header(
                    "X-PuppyOne-Device-Id",
                    "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f",
                )
                .header("X-PuppyOne-Device-Signature", "signed")
                .header("X-PuppyOne-Device-Owner", OWNER)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let value: Value = response.json().await.map_err(|e| e.to_string())?;
            ModelToken::from_answer(value).ok_or_else(|| "no token".to_owned())
        })
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

/// The fake Cloud on loopback, and its API base.
fn cloud(rt: &tokio::runtime::Runtime) -> (SharedCloud, String) {
    let cloud: SharedCloud = Arc::default();
    let origin = rt.block_on(fake_managed_cloud::serve(cloud.clone()));
    (cloud, format!("{origin}/api/v1"))
}

#[test]
fn a_token_is_kept_until_a_minute_before_it_expires_then_replaced() {
    let rt = runtime();
    let (cloud, api) = cloud(&rt);
    cloud.lock().unwrap().now = Some(1_000);
    let owner = Owner::new(&api, true);
    let now = Arc::new(AtomicU64::new(1_000));
    let clock = now.clone();
    let access = ServerModelAccess::with_clock(
        owner.clone(),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    );
    let binding = access.reload().unwrap().binding;

    rt.block_on(async {
        let first = access.token(&binding).await.unwrap();
        assert_eq!(access.token(&binding).await.unwrap(), first);
        // Issued at 1000 for 900 s: kept until a minute before 1900.
        now.store(1_839, Ordering::SeqCst);
        assert_eq!(access.token(&binding).await.unwrap(), first);
        now.store(1_840, Ordering::SeqCst);
        cloud.lock().unwrap().now = Some(1_840);
        let second = access.token(&binding).await.unwrap();
        assert_ne!(second, first);
        assert_eq!(owner.issued.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn a_refused_token_is_forgotten_and_the_next_ask_gets_a_new_one() {
    let rt = runtime();
    let (_cloud, api) = cloud(&rt);
    let owner = Owner::new(&api, true);
    let access = ServerModelAccess::with_clock(owner.clone(), Arc::new(|| 1_000));
    let binding = access.reload().unwrap().binding;
    rt.block_on(async {
        let first = access.token(&binding).await.unwrap();
        // Forgetting another token changes nothing.
        access.forget("pmt1.someone-elses").await;
        assert_eq!(access.token(&binding).await.unwrap(), first);
        access.forget(&first).await;
        assert_ne!(access.token(&binding).await.unwrap(), first);
    });
    assert_eq!(owner.issued.load(Ordering::SeqCst), 2);
}

#[test]
fn no_token_without_someone_to_bill_who_lets_it() {
    let rt = runtime();
    let (cloud, api) = cloud(&rt);
    // Payments off: nothing is asked for.
    let owner = Owner::new(&api, false);
    let access = ServerModelAccess::new(owner.clone());
    let binding = access.reload().unwrap().binding;
    assert!(rt.block_on(access.token(&binding)).is_err());
    // No one at all.
    *owner.session.lock().unwrap() = None;
    assert!(access.reload().is_none());
    assert!(rt.block_on(access.token(&binding)).is_err());
    // Another account's binding is never billed to this one.
    let other = server_binding(&api, "someone-else", uuid::Uuid::nil(), 0).unwrap();
    *owner.session.lock().unwrap() = Some(ServerModelSession {
        binding,
        payments: true,
    });
    access.reload();
    assert!(rt.block_on(access.token(&other)).is_err());
    assert_eq!(owner.issued.load(Ordering::SeqCst), 0);
    assert!(cloud.lock().unwrap().issued.is_empty());
}

/// A Server's model service, reading whom it bills and its wallet from the fake Cloud.
fn server_service(
    rt: &tokio::runtime::Runtime,
    api: &str,
) -> (Arc<ModelConnectionService>, Arc<Owner>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let owner = Owner::new(api, true);
    let service = ModelConnectionService::for_server(
        dir.path().to_path_buf(),
        ServerModelAccess::new(owner.clone()),
    );
    rt.block_on(async {
        service.reload_server().await;
        service.refresh_managed_now(true).await;
    });
    (service, owner, dir)
}

#[test]
fn a_servers_wallet_reads_the_directory_and_the_balance_its_token_spends() {
    let rt = runtime();
    let (cloud, api) = cloud(&rt);
    let (service, _owner, _dir) = server_service(&rt, &api);

    let snapshot = service.snapshot();
    assert!(snapshot.payments_enabled);
    assert!(snapshot.managed.available, "{:?}", snapshot.managed.reason);
    assert_eq!(
        snapshot.managed.balance.unwrap().available_micro_usd,
        5_000_000
    );
    let offered: Vec<_> = snapshot
        .managed_connections
        .iter()
        .map(|c| c.model.clone())
        .collect();
    assert_eq!(offered, vec![MODEL.to_owned()]);
    assert_eq!(
        snapshot.managed_connections[0].endpoint,
        format!("{api}/ai")
    );

    let cloud = cloud.lock().unwrap();
    assert_eq!(cloud.to("GET", "/api/v1/ai/catalog").len(), 1);
    // Adopting the owner reads the wallet, and so does the forced refresh:
    // both with the one token.
    let balance = cloud.to("GET", "/api/v1/ai/host/balance");
    assert_eq!(balance.len(), 2);
    assert!(
        balance
            .iter()
            .all(|r| r.header("authorization") == Some("Bearer pmt1.fake-1"))
    );
    assert_eq!(cloud.issued.len(), 1);
    // Never the person's routes: no balance, trial or checkout as a person.
    for path in [
        "/api/v1/ai/balance",
        "/api/v1/ai/trial",
        "/api/v1/ai/checkouts",
    ] {
        assert!(
            cloud.requests.iter().all(|r| !r.target.starts_with(path)),
            "{path}"
        );
    }
}

#[test]
fn a_servers_turn_streams_puppyone_compute_with_its_token() {
    let rt = runtime();
    let (cloud, api) = cloud(&rt);
    let (service, _owner, _dir) = server_service(&rt, &api);
    let connection = service.snapshot().managed_connections[0].clone();
    let account = ServiceComputeAccount(service.clone());
    assert!(
        account.current().is_none(),
        "no person's broker in a Server"
    );
    assert!(account.server_model_access().is_some());

    let mut streamed = String::new();
    let completion = rt
        .block_on(model_client::complete(
            &connection,
            &account,
            &[json!({"role": "user", "content": "Say hello"})],
            json!([]),
            |kind, text| {
                if kind == "text" {
                    streamed.push_str(text);
                }
            },
        ))
        .unwrap();
    assert_eq!(completion.text, REPLY);

    let cloud = cloud.lock().unwrap();
    let sent = cloud.to("POST", "/api/v1/ai/host/chat/completions");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].header("authorization"), Some("Bearer pmt1.fake-1"));
    let key = sent[0].header("idempotency-key").unwrap();
    assert_eq!(sent[0].header("x-request-id"), Some(key));
    assert_eq!(sent[0].body["model"], MODEL);
    assert!(sent[0].body.to_string().contains("Say hello"));
    // One token served the wallet and the turn.
    assert_eq!(cloud.issued.len(), 1);
    drop(cloud);
    let usage = service.snapshot().managed.last_usage.clone().unwrap();
    assert_eq!(usage.reservation_id, RESERVATION);
}

#[test]
fn a_refused_token_is_replaced_once_and_the_turn_goes_through() {
    let rt = runtime();
    let (cloud, api) = cloud(&rt);
    let (service, owner, _dir) = server_service(&rt, &api);
    let connection = service.snapshot().managed_connections[0].clone();
    // The Cloud stops accepting the token the wallet was read with.
    cloud.lock().unwrap().refused.push("pmt1.fake-1".into());

    let account = ServiceComputeAccount(service.clone());
    let completion = rt
        .block_on(model_client::complete(
            &connection,
            &account,
            &[json!({"role": "user", "content": "Say hello"})],
            json!([]),
            |_, _| {},
        ))
        .unwrap();
    assert_eq!(completion.text, REPLY);
    let cloud = cloud.lock().unwrap();
    let sent = cloud.to("POST", "/api/v1/ai/host/chat/completions");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].header("authorization"), Some("Bearer pmt1.fake-2"));
    // The same request, not a new one: the refused one was never charged.
    assert_eq!(
        sent[0].header("idempotency-key"),
        sent[1].header("idempotency-key")
    );
    assert_eq!(owner.issued.load(Ordering::SeqCst), 2);
}

#[test]
fn a_refused_turn_reads_as_the_products_words() {
    let rt = runtime();
    let (cloud, api) = cloud(&rt);
    let (service, _owner, _dir) = server_service(&rt, &api);
    let connection = service.snapshot().managed_connections[0].clone();
    cloud.lock().unwrap().available_micro_usd = 0;

    let account = ServiceComputeAccount(service.clone());
    let refused = rt.block_on(model_client::complete(
        &connection,
        &account,
        &[json!({"role": "user", "content": "Say hello"})],
        json!([]),
        |_, _| {},
    ));
    assert_eq!(
        refused.err().unwrap(),
        "Add credit to use this model. Reference: req-fake"
    );
}

#[test]
fn turning_payments_off_takes_puppyone_compute_away_from_the_server() {
    let rt = runtime();
    let (_cloud, api) = cloud(&rt);
    let (service, owner, _dir) = server_service(&rt, &api);
    assert!(!service.snapshot().managed_connections.is_empty());

    owner.session.lock().unwrap().as_mut().unwrap().payments = false;
    rt.block_on(service.reload_server());
    assert!(!service.snapshot().payments_enabled);
    assert!(service.snapshot().managed_connections.is_empty());
    assert!(ServiceComputeAccount(service.clone())
        .server_model_access()
        .is_none());

    // Signed out (or the computer removed): no one to bill.
    *owner.session.lock().unwrap() = None;
    rt.block_on(service.reload_server());
    assert!(!service.snapshot().managed.signed_in);
}
