//! `puppyone-host`: the PuppyOne Host without the app (a cloud computer,
//! or any computer that runs Agents for its owner's other devices).
//!
//! `puppyone-host --headless --data-dir /var/lib/puppyone --deployment https://api.puppyone.ai/api/v1`
fn main() {
    // Start with an empty signal mask whatever launched us, so the Host
    // hears its Agents exit (SIGCHLD) and stops when asked (SIGTERM).
    po_platform::platform::process::reset_signal_mask();
    #[cfg(feature = "screen")]
    if po_host_screen::dispatch() {
        return;
    }
    #[cfg(not(feature = "agent-runtime"))]
    if let Some(result) =
        puppyone_host::pairing::command(&std::env::args().skip(1).collect::<Vec<_>>())
    {
        if let Err(error) = result {
            eprintln!("puppyone-host: {error}");
            std::process::exit(2);
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("puppyone-host {}", puppyone_host::HOST_VERSION);
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--rotate-device-key") {
        let args: Vec<_> = std::env::args().skip(2).collect();
        let [device] = args.as_slice() else {
            eprintln!("Usage: puppyone-host --rotate-device-key <device-id>");
            std::process::exit(2);
        };
        if let Err(error) = rotate(device) {
            eprintln!("Cannot rotate this computer's key: {error}");
            std::process::exit(1);
        }
        return;
    }
    let config = match puppyone_host::HostConfig::from_args(
        std::env::args().skip(1),
        |key| std::env::var(key).ok(),
        po_platform::platform::paths::host_data_dir,
        env!("CARGO_PKG_VERSION"),
    ) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("puppyone-host: {error}");
            std::process::exit(2);
        }
    };
    std::process::exit(puppyone_host::run_process(&config));
}

fn rotate(device: &str) -> Result<(), String> {
    use po_workspace::workspace::hosts::{control, process::state_dir, remote::runtime};
    use std::sync::Arc;
    let dir = state_dir(&po_platform::platform::paths::host_data_dir());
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
