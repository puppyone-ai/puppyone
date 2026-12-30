//! `puppyone-server`: the PuppyOne Server without the app (a cloud computer,
//! or any computer that runs Agents for its owner's other devices).
//!
//! `puppyone-server --headless --data-dir /var/lib/puppyone --deployment https://api.puppyone.ai/api/v1`
pub fn run() {
    // Start with an empty signal mask whatever launched us, so the Server
    // hears its Agents exit (SIGCHLD) and stops when asked (SIGTERM).
    po_platform::platform::process::reset_signal_mask();
    #[cfg(feature = "apps")]
    if std::env::args().nth(1).as_deref() == Some("--apps") {
        let args: Vec<_> = std::env::args().skip(2).collect();
        let dir =
            po_transport::profile::state_dir(&po_platform::platform::paths::server_data_dir());
        match po_server_apps::local(&dir, &args) {
            Ok(value) => println!("{value}"),
            Err(reason) => {
                eprintln!(
                    "{} · puppyone-server --apps register ID VERSION /absolute/path [SKILL.md] | reconcile | path ID | rollback ID",
                    reason.code()
                );
                std::process::exit(2);
            }
        }
        return;
    }
    #[cfg(feature = "screen")]
    if po_server_screen::dispatch() {
        return;
    }
    #[cfg(not(feature = "agent-runtime"))]
    if let Some(result) =
        crate::pairing::command(&std::env::args().skip(1).collect::<Vec<_>>())
    {
        if let Err(error) = result {
            eprintln!("puppyone-server: {error}");
            std::process::exit(2);
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("puppyone-server {}", crate::SERVER_VERSION);
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--rotate-device-key") {
        let args: Vec<_> = std::env::args().skip(2).collect();
        let [device] = args.as_slice() else {
            eprintln!("Usage: puppyone-server --rotate-device-key <device-id>");
            std::process::exit(2);
        };
        if let Err(error) = rotate(device) {
            eprintln!("Cannot rotate this computer's key: {error}");
            std::process::exit(1);
        }
        return;
    }
    let config = match crate::ServerConfig::from_args(
        std::env::args().skip(1),
        |key| std::env::var(key).ok(),
        po_platform::platform::paths::server_data_dir,
        env!("CARGO_PKG_VERSION"),
    ) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("puppyone-server: {error}");
            std::process::exit(2);
        }
    };
    std::process::exit(crate::run_process(&config));
}

fn rotate(device: &str) -> Result<(), String> {
    use po_transport::{control, profile::state_dir, relay::runtime};
    use std::sync::Arc;
    let dir = state_dir(&po_platform::platform::paths::server_data_dir());
    runtime().block_on(async {
        let peer = control::connect(
            &dir,
            "key-maintenance",
            Arc::new(|_, _| Box::pin(async { Err("Unknown method.".into()) })),
            Arc::new(|_, _| {}),
            || {},
        )
        .await?;
        let result = peer
            .call("rotateDeviceKey", serde_json::json!({"deviceId":device}))
            .await?;
        if result["deviceId"] != device {
            return Err("Unexpected Machine identity.".into());
        }
        Ok(())
    })
}
