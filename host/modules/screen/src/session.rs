//! One personal screen per Host connection. No folder, Agent or SSH authority
//! enters the media session. A lost gateway lease must also stop a direct peer.
use po_workspace::workspace::hosts::{
    identity::Owner,
    screen::{Events, Grant, Policy, ScreenServer},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{process::Stdio, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::mpsc,
    time::{Instant, timeout},
};

// Serialise across connector epochs as well as within one connection.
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

#[derive(Default)]
struct Sessions {
    live: Option<(String, mpsc::Sender<Value>)>,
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
            if self.live.as_ref().is_some_and(|(_, tx)| !tx.is_closed()) {
                emit(out, id, json!({"type":"error","code":"busy"}));
                return;
            }
            let Some(grant) = policy(owner).filter(|grant| &grant.owner == owner) else {
                emit(out, id, json!({"type":"error","code":"disabled"}));
                return;
            };
            let Ok(seat) = SEAT.try_acquire() else {
                emit(out, id, json!({"type":"error","code":"busy"}));
                return;
            };
            let (tx, rx) = mpsc::channel(64);
            self.live = Some((id.to_owned(), tx));
            let (id, out, policy) = (id.to_owned(), out.clone(), policy.clone());
            tokio::spawn(async move {
                let result = stream(&id, rx, &out, grant, policy, &*changed).await;
                changed(false);
                drop(seat);
                emit(
                    &out,
                    &id,
                    json!({"type":"error","code":result.err().unwrap_or("closed")}),
                );
            });
        } else if let Some((key, tx)) = &self.live
            && key == id
            && (msg["type"] == "close" || tx.try_send(msg.clone()).is_err())
        {
            self.live = None;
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
        json!({"type":"displays","control":control_allowed,"displays":displays.iter().map(|d|json!({"id":d})).collect::<Vec<_>>()}),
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
    let mut child = helper("--puppyone-screen")?
        .arg(display)
        .arg(if control { "control" } else { "view" })
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| "unavailable")?;
    let mut stdin = child.stdin.take().ok_or("unavailable")?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("unavailable")?).lines();
    let config = json!({"type":"config","ice_servers": open["ice_servers"]});
    stdin
        .write_all(format!("{config}\n").as_bytes())
        .await
        .map_err(|_| "unavailable")?;
    changed(true);
    emit(out, id, json!({"type":"opened"}));
    let mut check = tokio::time::interval(Duration::from_millis(250));
    let mut renewed = Instant::now();
    let result = loop {
        if rx.is_closed() {
            break Ok(());
        }
        tokio::select! {
            _=check.tick()=>if !valid() || rx.is_closed() || renewed.elapsed()>Duration::from_secs(20) || out.is_closed(){
                break Err("disabled")
            },
            msg=rx.recv()=>{
                let Some(msg)=msg else {break Ok(())};
                match msg["type"].as_str(){
                    Some("renew")=>{ renewed=Instant::now();continue; }
                    Some("offer"|"ice") if valid()=>{},
                    _=>break Err("disabled")
                }
                let line=format!("{msg}\n");
                if line.len()>65536 || !matches!(timeout(Duration::from_secs(2),stdin.write_all(line.as_bytes())).await,Ok(Ok(()))){break Err("unavailable")}
            }
            line=lines.next_line()=>{
                let Ok(Some(line))=line else {break Err("unavailable")};
                let Ok(msg)=serde_json::from_str::<Value>(&line) else{break Err("unavailable")};
                if !matches!(msg["type"].as_str(),Some("answer"|"ice"|"ready")){break Err("unavailable")}
                emit(out,id,msg);
            }
        }
    };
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
#[path = "../../../../tests/regression/hosts/unit/po_host_screen/session.rs"]
mod unit_tests;
