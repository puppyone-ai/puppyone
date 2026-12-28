//! One primary subscription and optional read-only displays per Server connection.
//! No folder, Agent or SSH authority
//! enters the media session. A lost gateway lease must also stop a direct peer.
use crate::budget::{Participant, allocate};
use po_server_ports::screen::{Events, Grant, Policy, ScreenServer};
use po_transport::identity::Owner;
use puppyone_stream::supervisor::{Limit, Report};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::mpsc,
    time::{Instant, timeout},
};

// Serialise across connector epochs as well as within one connection.
const MAX_DISPLAYS: usize = 4;
static SEAT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Deserialize)]
struct Desktop {
    displays: Vec<String>,
    control: bool,
}
impl Desktop {
    fn valid(&self) -> bool {
        let mut unique = std::collections::HashSet::new();
        (1..=64).contains(&self.displays.len())
            && self
                .displays
                .iter()
                .all(|id| !id.trim().is_empty() && id.chars().count() <= 256 && unique.insert(id))
    }
}

type Receiver = mpsc::Receiver<Value>;

fn emit(out: &Events, id: &str, data: Value) {
    let _ = out.send(json!({"type":"screen","stream":id,"data":data}));
}

// The primary owns the only input-capable sender. Secondary streams are
// tied to its id on this connector epoch and cannot outlive its grant.
#[derive(Default)]
struct Group {
    primary: Option<String>,
    displays: HashMap<String, Participant>,
    seat: Option<tokio::sync::SemaphorePermit<'static>>,
    drained: Arc<tokio::sync::Notify>,
}

struct Subscription {
    group: Arc<Mutex<Group>>,
    primary: String,
    display: String,
    secondary: bool,
}

impl Subscription {
    fn reserve(
        group: Arc<Mutex<Group>>,
        id: &str,
        display: &str,
        parent: Option<&str>,
        control: bool,
    ) -> Result<Self, &'static str> {
        let mut state = group.lock().unwrap();
        if state.displays.len() >= MAX_DISPLAYS || state.displays.contains_key(display) {
            return Err("busy");
        }
        if let Some(root) = parent {
            if control || state.primary.as_deref() != Some(root) || root == id {
                return Err("disabled");
            }
        } else {
            if !state.displays.is_empty() {
                return Err("busy");
            }
            state.seat = Some(SEAT.try_acquire().map_err(|_| "busy")?);
            state.primary = Some(id.to_owned());
        }
        state
            .displays
            .insert(display.to_owned(), Participant::new(parent.is_some()));
        drop(state);
        Ok(Self {
            group,
            primary: parent.unwrap_or(id).to_owned(),
            display: display.to_owned(),
            secondary: parent.is_some(),
        })
    }
    /// A display switch explicitly closes the previous primary. Only
    /// that draining group may be waited on. A live viewer stays busy,
    /// including on a different connector epoch.
    async fn await_handoff(group: &Mutex<Group>) -> Result<(), &'static str> {
        let drained = {
            let state = group.lock().unwrap();
            if state.primary.is_some() || state.displays.is_empty() {
                return Ok(());
            }
            // Subscribe under the lock so the last child cannot signal
            // between checking the group and creating the waiter.
            state.drained.clone().notified_owned()
        };
        timeout(Duration::from_millis(1100), drained)
            .await
            .map_err(|_| "busy")
    }

    fn limit(&self) -> Limit {
        let state = self.group.lock().unwrap();
        allocate(&state.displays, self.secondary, Instant::now())
    }

    fn report(&self, sample: Report) {
        if let Some(sender) = self.group.lock().unwrap().displays.get_mut(&self.display) {
            sender.update(sample, Instant::now());
        }
    }

    fn current(&self) -> bool {
        self.group.lock().unwrap().primary.as_deref() == Some(self.primary.as_str())
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut state = self.group.lock().unwrap();
        if !self.secondary {
            state.primary = None;
        }
        state.displays.remove(&self.display);
        if state.displays.is_empty() {
            state.seat = None;
            state.drained.notify_waiters();
        }
    }
}

#[derive(Default)]
struct Sessions {
    live: HashMap<String, mpsc::Sender<Value>>,
    group: Arc<Mutex<Group>>,
}

pub fn sessions() -> Box<dyn ScreenServer> {
    Box::<Sessions>::default()
}

impl ScreenServer for Sessions {
    fn receive(
        &mut self,
        owner: &Owner,
        frame: Value,
        out: &Events,
        policy: &Policy,
        changed: Arc<dyn Fn(bool) + Send + Sync>,
    ) {
        let Some(id) = frame["stream"]
            .as_str()
            .filter(|id| uuid::Uuid::parse_str(id).is_ok())
        else {
            return;
        };
        let msg = &frame["data"];
        if msg["type"] == "probe" && msg["version"] == 1 {
            self.live.retain(|_, tx| !tx.is_closed());
            if self.live.len() >= MAX_DISPLAYS || self.live.contains_key(id) {
                emit(out, id, json!({"type":"error","code":"busy"}));
                return;
            }
            let Some(grant) = policy(owner).filter(|grant| &grant.owner == owner) else {
                emit(out, id, json!({"type":"error","code":"disabled"}));
                return;
            };
            let group = self.group.clone();
            let (tx, rx) = mpsc::channel(64);
            self.live.insert(id.to_owned(), tx);
            let (id, out, policy) = (id.to_owned(), out.clone(), policy.clone());
            tokio::spawn(async move {
                let result = stream(&id, rx, &out, grant, policy, &*changed, group).await;
                emit(
                    &out,
                    &id,
                    json!({"type":"error","code":result.err().unwrap_or("closed")}),
                );
            });
        } else if let Some(tx) = self.live.get(id)
            && (msg["type"] == "close" || tx.try_send(msg.clone()).is_err())
        {
            self.live.remove(id);
            let mut state = self.group.lock().unwrap();
            if state.primary.as_deref() == Some(id) {
                // Retire previews immediately. The seat remains reserved
                // until every corresponding helper has actually exited.
                state.primary = None;
            }
        }
    }
}

fn helper(flag: &str) -> Result<tokio::process::Command, &'static str> {
    let exe = std::env::current_exe().map_err(|_| "unavailable")?;
    let mut child = po_platform::platform::process::tokio_command(exe);
    child
        .arg(flag)
        .kill_on_drop(true)
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    Ok(child)
}
async fn stream(
    id: &str,
    mut rx: Receiver,
    out: &Events,
    grant: Grant,
    policy: Policy,
    changed: &(dyn Fn(bool) + Send + Sync),
    group: Arc<Mutex<Group>>,
) -> Result<(), &'static str> {
    let valid = || policy(&grant.owner).as_ref() == Some(&grant);
    let probe = timeout(
        Duration::from_secs(4),
        helper("--puppyone-displays")?.stdin(Stdio::null()).output(),
    )
    .await
    .map_err(|_| "no_desktop")?
    .map_err(|_| "unavailable")?;
    let desktop: Desktop = serde_json::from_slice(&probe.stdout).map_err(|_| "no_desktop")?;
    if !probe.status.success() || !desktop.valid() {
        return Err("no_desktop");
    }
    let control_allowed = grant.control && desktop.control;
    let displays = desktop.displays;
    if !valid() || rx.is_closed() || out.is_closed() {
        return Err("disabled");
    }
    emit(
        out,
        id,
        json!({"type":"displays","max_displays":MAX_DISPLAYS,"control":control_allowed,"displays":displays.iter().map(|d|json!({"id":d})).collect::<Vec<_>>()}),
    );
    let open = timeout(Duration::from_secs(15), rx.recv())
        .await
        .ok()
        .flatten()
        .ok_or("closed")?;
    let display = open["display"].as_str().ok_or("display")?;
    let control = open["control"].as_bool().ok_or("disabled")?;
    if rx.is_closed()
        || out.is_closed()
        || open["type"] != "open"
        || !valid()
        || !displays.iter().any(|d| d == display)
        || control && !control_allowed
    {
        return Err("disabled");
    }
    let parent = open
        .get("parent")
        .map(|v| v.as_str().ok_or("disabled"))
        .transpose()?;
    if parent.is_none() {
        Subscription::await_handoff(&group).await?;
        if !valid() || rx.is_closed() || out.is_closed() {
            return Err("disabled");
        }
    }
    let subscription = Subscription::reserve(group, id, display, parent, control)?;
    let mut child = helper("--puppyone-screen")?
        .arg(display)
        .arg(if subscription.secondary {
            "preview"
        } else if control {
            "control"
        } else {
            "view"
        })
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| "unavailable")?;
    let mut stdin = child.stdin.take().ok_or("unavailable")?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("unavailable")?).lines();
    let mut limit = subscription.limit();
    let initial = serde_json::to_string(&limit).map_err(|_| "unavailable")?;
    let config = json!({"type":"config","ice_servers": open["ice_servers"]});
    stdin
        .write_all(format!("{initial}\n{config}\n").as_bytes())
        .await
        .map_err(|_| "unavailable")?;
    if !subscription.current() || !valid() || rx.is_closed() {
        return Err("disabled");
    }
    if !subscription.secondary {
        changed(true);
    }
    emit(out, id, json!({"type":"opened"}));
    let mut check = tokio::time::interval(Duration::from_millis(250));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut renewed = Instant::now();
    let result = loop {
        if rx.is_closed() {
            break Ok(());
        }
        tokio::select! {
            _ = check.tick() => {
                if !subscription.current() || !valid() || rx.is_closed()
                    || renewed.elapsed() > Duration::from_secs(20) || out.is_closed() {
                    break Err("disabled")
                }
                let next = subscription.limit();
                if next != limit {
                    let Ok(line) = serde_json::to_string(&next) else {break Err("unavailable")};
                    if !matches!(timeout(Duration::from_millis(200),
                        stdin.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(()))) {
                        break Err("unavailable")
                    }
                    limit = next;
                }
            },
            msg=rx.recv()=>{
                let Some(msg)=msg else {break Ok(())};
                match msg["type"].as_str(){
                    Some("renew")=>{ renewed=Instant::now();continue; }
                    Some("offer"|"ice") if valid() && subscription.current()=>{},
                    _=>break Err("disabled")
                }
                let line=format!("{msg}\n");
                if line.len()>65536 || !matches!(timeout(Duration::from_secs(2),stdin.write_all(line.as_bytes())).await,Ok(Ok(()))){break Err("unavailable")}
            }
            line=lines.next_line()=>{
                let Ok(Some(line))=line else {break Err("unavailable")};
                // These samples never reach the viewer and cannot renew a lease.
                if let Ok(report) = serde_json::from_str::<Report>(&line) {
                    subscription.report(report);
                    continue;
                }
                let Ok(msg)=serde_json::from_str::<Value>(&line) else{break Err("unavailable")};
                if !matches!(msg["type"].as_str(),Some("answer"|"ice"|"ready")){break Err("unavailable")}
                emit(out,id,msg);
            }
        }
    };
    if !subscription.secondary {
        subscription.group.lock().unwrap().primary = None;
        changed(false);
    }
    drop(stdin);
    if timeout(Duration::from_millis(750), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    result
}

#[cfg(test)]
#[path = "../../../../tests/regression/screen/unit/po_server_screen/session.rs"]
mod unit_tests;
