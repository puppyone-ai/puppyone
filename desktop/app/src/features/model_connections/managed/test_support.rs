//! Tests: a scripted compute gateway whose answers a test can hold back,
//! fail or let through, as the product's `managedConnection` fixture
//! answers.
use super::*;
use futures_util::future::{Either, select};
use po_client::cloud_access::{
    account::model::Binding,
    model_connections::{
        managed::{
            self, Answer, Failed, ManagedCore, ManagedGateway, ManagedSession as Session,
            ReceiptRead,
        },
        wallet::ErrorCode,
    },
};
use reqwest::Method;
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
};
use std::{sync::Arc, time::Duration};

pub(crate) type Reply = Result<Value, Failed>;
/// A request the service did not answer.
#[allow(dead_code)]
pub(crate) fn failed() -> Reply {
    Err(Failed)
}

/// The service as the product's fixture answers it.
pub(crate) struct World {
    pub(crate) session: Option<Session>,
    pub(crate) trial: i64,
    pub(crate) trial_granted: i64,
    pub(crate) balance: i64,
    pub(crate) catalog: Option<Value>,
    pub(crate) checkout_url: String,
    pub(crate) usage: Option<Value>,
    pub(crate) sign_in_starts: bool,
    /// Browser sign-ins asked for.
    pub(crate) sign_ins: usize,
    pub(crate) calls: Vec<String>,
    pub(crate) held: HashMap<String, VecDeque<async_channel::Receiver<Reply>>>,
    pub(crate) opened: Vec<String>,
}
pub(crate) type Shared = Arc<Mutex<World>>;

pub(crate) fn session(user: &str) -> Session {
    Session {
        key: format!("{user}\nsession-{user}\nhttps://qubits-api.puppyone.ai/api/v1"),
        user: user.into(),
        binding: None,
    }
}

pub(crate) fn world(signed_in: bool) -> Shared {
    Arc::new(Mutex::new(World {
        session: signed_in.then(|| session("user-one")),
        trial: 0,
        trial_granted: 0,
        balance: 5_000_000,
        catalog: None,
        checkout_url: "https://sandbox.polar.sh/checkout/test".into(),
        usage: None,
        sign_in_starts: true,
        sign_ins: 0,
        calls: Vec::new(),
        held: HashMap::new(),
        opened: Vec::new(),
    }))
}

impl World {
    fn wallet(&self) -> Value {
        serde_json::json!({
            "balance_micro_usd": self.balance,
            "available_micro_usd": self.balance,
            "reserved_micro_usd": 0,
            "trial_granted_micro_usd": self.trial_granted,
        })
    }
    pub(crate) fn reply(&mut self, path: &str) -> Reply {
        Ok(match path {
            "/ai/catalog" => self.catalog.clone().unwrap_or_else(|| {
                serde_json::json!({
                    "sandbox": true,
                    "trial_credit_micro_usd": self.trial,
                    "packs": [{"id": "test-credit", "price_cents": 500}],
                    "models": [{"id": "test/model", "name": "Test", "context_window": 32768}],
                })
            }),
            "/ai/balance" => self.wallet(),
            "/ai/trial" => {
                self.trial_granted = self.trial;
                self.wallet()
            }
            "/ai/checkouts" => serde_json::json!({"checkout_url": self.checkout_url}),
            usage if usage.starts_with("/ai/usage/") => self.usage.clone().ok_or(Failed)?,
            _ => return Err(Failed),
        })
    }
}

struct Fake(Shared);
impl Fake {
    /// A call is made, and logged, when its request runs.
    fn answer(&self, call: String, path: &str) -> Answer {
        let (world, path) = (self.0.clone(), path.to_owned());
        Box::pin(async move {
            let held = {
                let mut world = world.lock().unwrap();
                world.calls.push(call);
                world.held.get_mut(&path).and_then(VecDeque::pop_front)
            };
            match held {
                Some(held) => held.recv().await.unwrap_or(Err(Failed)),
                None => world.lock().unwrap().reply(&path),
            }
        })
    }
}
impl ManagedGateway for Fake {
    fn public(&self, path: &str) -> Answer {
        self.answer(format!("public {path}"), path)
    }
    fn request(
        &self,
        _: Option<Binding>,
        method: Method,
        path: &str,
        _: Option<Value>,
        _: Option<String>,
    ) -> Answer {
        self.answer(format!("{method} {path}"), path)
    }
}

/// The next call to `path` waits for the returned sender.
pub(crate) fn hold(world: &Shared, path: &str) -> async_channel::Sender<Reply> {
    let (tx, rx) = async_channel::bounded(1);
    world
        .lock()
        .unwrap()
        .held
        .entry(path.into())
        .or_default()
        .push_back(rx);
    tx
}

pub(crate) struct Hooks(Shared);

pub(crate) fn hooks(world: &Shared) -> Hooks {
    Hooks(world.clone())
}

pub(super) struct Scripted {
    core: ManagedCore,
    world: Shared,
}

impl Scripted {
    pub(super) fn sign_in(&self) -> bool {
        let mut world = self.world.lock().unwrap();
        world.sign_ins += 1;
        world.sign_in_starts
    }

    fn gateway(&self) -> Arc<dyn ManagedGateway> {
        Arc::new(Fake(self.world.clone()))
    }
}

impl ManagedCompute {
    pub(super) fn scripted(hooks: Hooks) -> Self {
        Self {
            source: Source::Scripted(Box::new(Scripted {
                core: ManagedCore::default(),
                world: hooks.0,
            })),
            snapshot: ManagedComputeSnapshot::default(),
            sign_in_failed: false,
            _account: None,
        }
    }

    fn script(&mut self) -> &mut Scripted {
        match &mut self.source {
            Source::Scripted(script) => script,
            _ => panic!("this test needs a scripted wallet"),
        }
    }

    fn project_script(&mut self, cx: &mut Context<Self>) {
        let snapshot = self.script().core.snapshot();
        self.project(snapshot, cx);
    }

    pub(super) fn refresh_script(&mut self, force: bool, cx: &mut Context<Self>) {
        let script = self.script();
        let session = script.world.lock().unwrap().session.clone();
        script.core.adopt(session);
        let gateway = script.gateway();
        let plan = script.core.begin_refresh(force);
        self.project_script(cx);
        let Some(plan) = plan else {
            return;
        };
        let (generation, user) = (plan.generation, plan.user.clone());
        let deadline = cx.background_executor().timer(plan.deadline);
        let job = cx
            .background_executor()
            .spawn(managed::fetch_refresh(gateway, plan));
        cx.spawn(async move |this, cx| {
            let result = match select(job, deadline).await {
                Either::Left((result, _)) => result.map_err(|_| ErrorCode::GatewayUnavailable),
                Either::Right(_) => Err(ErrorCode::Timeout),
            };
            let _ = this.update(cx, |s, cx| {
                let (restart, receipt) = s.script().core.finish_refresh(generation, user, result);
                s.project_script(cx);
                if restart {
                    s.refresh(true, cx);
                } else if let Some(receipt) = receipt {
                    s.script_receipt(receipt, cx);
                }
            });
        })
        .detach();
    }

    fn script_receipt(
        &mut self,
        (generation, reservation, binding, timeout): ReceiptRead,
        cx: &mut Context<Self>,
    ) {
        let gateway = self.script().gateway();
        let deadline = cx.background_executor().timer(timeout);
        let id = reservation.clone();
        let job = cx
            .background_executor()
            .spawn(async move { managed::fetch_receipt(gateway, binding, &id).await });
        cx.spawn(async move |this, cx| {
            let usage = match select(job, deadline).await {
                Either::Left((result, _)) => result,
                Either::Right(_) => None,
            };
            let _ = this.update(cx, |s, cx| {
                s.script()
                    .core
                    .finish_receipt(generation, &reservation, usage);
                s.project_script(cx);
            });
        })
        .detach();
    }

    pub(super) fn checkout_script(&mut self, pack: String, cx: &mut Context<Self>) {
        let script = self.script();
        let Some((binding, sandbox)) = script.core.validate_checkout_pack(&pack) else {
            return;
        };
        let seq = script.core.begin_top_up();
        let answer = cx.background_executor().spawn(managed::run_checkout(
            script.gateway(),
            binding,
            pack,
            sandbox,
        ));
        self.project_script(cx);
        cx.spawn(async move |this, cx| {
            let result = answer.await;
            let _ = this.update(cx, |s, cx| {
                let script = s.script();
                if seq != script.core.top_up_seq {
                    return;
                }
                script.core.pending = None;
                script.core.checkout_failed = result.is_none();
                if let Some(checkout) = result {
                    script.world.lock().unwrap().opened.push(checkout.url);
                }
                s.refresh(true, cx);
            });
        })
        .detach();
    }

    pub(crate) fn age(&mut self, by: Duration) {
        let core = &mut self.script().core;
        for at in [&mut core.catalog_at, &mut core.last_refresh]
            .into_iter()
            .flatten()
        {
            *at -= by;
        }
    }
}

pub(crate) fn wallet(world: &Shared, cx: &mut TestAppContext) -> Entity<ManagedCompute> {
    let hooks = hooks(world);
    cx.new(|_| ManagedCompute::scripted(hooks))
}

pub(crate) fn refresh(compute: &Entity<ManagedCompute>, force: bool, cx: &mut TestAppContext) {
    compute.update(cx, |c, cx| c.refresh(force, cx));
    cx.run_until_parked();
}

pub(crate) fn calls(world: &Shared) -> Vec<String> {
    world.lock().unwrap().calls.clone()
}

/// The account's own calls, in order.
pub(crate) fn session_calls(world: &Shared) -> Vec<String> {
    calls(world)
        .into_iter()
        .filter(|c| !c.starts_with("public"))
        .collect()
}
