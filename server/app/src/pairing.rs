//! Interactive enrollment for a running standalone Server. This process
//! lends a single signed-in session to the existing local control protocol.
//! The daemon retains its own device key and never receives account tokens.
use po_platform::platform::{desktop, paths};
use po_workspace::{
    cloud::auth::{
        Broker, Environment,
        model::{ApiRequest, Binding},
    },
    workspace::hosts::{control, process::state_dir, remote::runtime, service::PersonSession},
};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
    sync::{Arc, OnceLock},
};

const HELP: &str = "Start: puppyone-server [--data-dir PATH]
Authorize commands: puppyone-server --pair NAME [--data-dir PATH]
Authorize viewing only: puppyone-server --pair-screen NAME [--data-dir PATH]
Revoke viewing: puppyone-server --revoke-screen [--data-dir PATH]
Revoke: puppyone-server --revoke-execute [--data-dir PATH]
Pairing requires an interactive terminal and a browser on this computer.";

pub fn command(args: &[String]) -> Option<Result<(), String>> {
    let flag = args.first()?.as_str();
    let screen = matches!(flag, "--pair-screen" | "--revoke-screen");
    let (name, rest) = match flag {
        "--help" => {
            println!("{HELP}");
            return Some(Ok(()));
        }
        "--pair" | "--pair-screen" => match args.get(1).map(|s| s.trim()) {
            Some(s)
                if !s.is_empty()
                    && !s.starts_with('-')
                    && s.chars().count() <= 120
                    && !s.chars().any(char::is_control) =>
            {
                (Some(s), &args[2..])
            }
            _ => return Some(Err(HELP.into())),
        },
        "--revoke-execute" | "--revoke-screen" => (None, &args[1..]),
        _ => return None,
    };
    let root = match rest {
        [] => paths::server_data_dir(),
        [flag, dir] if flag == "--data-dir" && !dir.is_empty() => PathBuf::from(dir),
        _ => return Some(Err(HELP.into())),
    };
    if name.is_some() && !io::stdin().is_terminal() {
        return Some(Err("Pairing requires an interactive terminal.".into()));
    }
    Some(runtime().block_on(setup(root, name, screen)))
}

type Login = Arc<OnceLock<(Arc<Broker>, Binding)>>;

fn session(binding: &Binding) -> PersonSession {
    PersonSession {
        user_id: binding.user.clone(),
        session_generation: format!("{}:{}", binding.instance, binding.epoch),
        api_base_url: binding.environment.api().to_owned(),
        payments: false,
    }
}

// This peer serves only a session description and registration of this
// machine. Never proxy arbitrary Server requests through the account.
fn handler(login: Login, machine: Arc<OnceLock<Value>>) -> control::Handler {
    Arc::new(move |method, params| {
        let login = login.clone();
        let machine = machine.clone();
        Box::pin(async move {
            let Some((broker, binding)) = login.get() else {
                return Err("No pairing session.".into());
            };
            if broker.signed_in_binding().as_ref() != Some(binding) {
                return Err("The sign-in changed.".into());
            }
            let expected = json!(session(binding));
            if method == "session" {
                return Ok(expected);
            }
            let body = &params["init"]["body"];
            if method != "api"
                || params["expected"] != expected
                || params["route"] != "/hosts/devices"
                || params["init"]["method"] != "POST"
                || machine.get() != Some(&body["identity"]["device_id"])
            {
                return Err("This request is outside device registration.".into());
            }
            let request = ApiRequest {
                method: "POST".parse().unwrap(),
                path: "/hosts/devices".into(),
                body: Some(body.clone()),
                query: vec![],
                idempotency_key: None,
            };
            let (broker, binding) = (broker.clone(), binding.clone());
            tokio::task::spawn_blocking(move || {
                broker
                    .request(&binding, &request)
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())?
        })
    })
}

async fn setup(root: PathBuf, name: Option<&str>, screen: bool) -> Result<(), String> {
    let login = Login::default();
    let machine = Arc::new(OnceLock::new());
    let peer = control::connect(
        &state_dir(&root),
        "desktop",
        handler(login.clone(), machine.clone()),
        Arc::new(|_, _| {}),
        || {},
    )
    .await
    .map_err(|_| "Start the standalone Host for this data directory first.")?;
    let status = peer.call("status", json!({})).await?;
    if status["hostProfile"] != crate::modules().profile()
        || status["hostProtocol"] != control::HOST_PROTOCOL
        || status
            .get("hostModules")
            .is_some_and(|installed| *installed != json!(crate::modules().installed()))
    {
        return Err("This command requires a compatible standalone Host.".into());
    }
    let id =
        serde_json::from_value(status["machineId"].clone()).map_err(|_| "No device identity.")?;
    if !paths::verify_host_machine(&root, id) {
        return Err("The Host identity changed.".into());
    }
    machine.get_or_init(|| json!(id));
    if screen && !cfg!(feature = "screen") || !screen && !cfg!(feature = "execute") {
        return Err("This module is not included in the running Server.".into());
    }
    let Some(name) = name else {
        if screen {
            peer.call("setScreenAccess", json!({"mode":"off"})).await?;
            println!("Screen access revoked.");
            return Ok(());
        }
        peer.call("setDeviceExec", json!({"enabled":false})).await?;
        println!("Computer execution revoked.");
        return Ok(());
    };
    if screen {
        if status["screenMode"] != "off" || status["paused"] == true {
            return Err(
                "Screen sharing must be available, unpaused and off before pairing.".into(),
            );
        }
    } else if !status["deviceExec"].is_boolean() || status["paused"] == true {
        return Err(
            "Execute is unavailable. Check the rollout, pause setting and user privileges.".into(),
        );
    }
    if !screen && status["deviceExec"] == true {
        return Err("Revoke the current grant before pairing again.".into());
    }
    let environment = Environment::configured().map_err(|e| e.to_string())?;
    if status["deployment"]
        .as_str()
        .is_some_and(|api| api != environment.api())
    {
        return Err("The Host and sign-in use different Cloud deployments.".into());
    }
    let (broker, browser) = Broker::temporary(environment).map_err(|e| e.to_string())?;
    let thread = broker.sign_in_tracked().map_err(|e| e.to_string())?;
    let mut done = tokio::task::spawn_blocking(move || thread.join().is_ok());
    let finished = tokio::select! {
        event=browser.recv()=>{
            let event=event.map_err(|_|"Sign-in closed.")?;
            if !broker.browser_current(&event) || desktop::open_url(&event.url).is_err(){
                broker.cancel();
                return Err("Could not open the sign-in page.".into())
            }
            eprintln!("Finish signing in with this computer's browser.");
            done.await
        }
        result=&mut done=>result,
    };
    if !finished.unwrap_or(false) {
        return Err("Sign-in failed.".into());
    }
    let account = broker
        .subscribe()
        .borrow()
        .account
        .clone()
        .ok_or("Sign-in did not complete.")?;
    let who = session(&account.binding);
    if screen {
        eprintln!(
            "Allow {:?} to view the desktop on {:?} ({id}) via {}? No keyboard, mouse or command access is granted. Type VIEW to allow.",
            account.email, name, who.api_base_url
        );
    } else {
        eprintln!(
            "Allow {:?} on {} to run commands as your OS user on {:?} ({id})? This includes files and desktop automation. Access persists until revoked. Type EXECUTE to allow.",
            account.email, who.api_base_url, name
        );
    }
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if answer.trim() != if screen { "VIEW" } else { "EXECUTE" } {
        return Err("Pairing cancelled.".into());
    }
    login.get_or_init(|| (broker, account.binding));
    peer.call("configure", json!({"apiBase":who.api_base_url}))
        .await?;
    peer.call("ensurePresence",json!({"accountId":who.user_id,"generation":who.session_generation,"name":name,"personalHome":false})).await?;
    if screen {
        let saved = peer.call("setScreenAccess", json!({"mode":"view"})).await?;
        if saved["screenMode"] != "view" {
            return Err("The Host did not confirm view-only screen sharing.".into());
        }
        println!("Paired {name} ({id}) for viewing. Use --revoke-screen to stop.");
        return Ok(());
    }
    let saved = peer.call("setDeviceExec", json!({"enabled":true})).await?;
    if saved["deviceExec"] != true {
        return Err("The Host did not confirm the grant.".into());
    }
    println!("Paired {name} ({id}). Use --revoke-execute to stop command access.");
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/regression/agent/integration/puppyone_server/pairing_tests.rs"]
mod integration_tests;
