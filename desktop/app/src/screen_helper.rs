//! Entry point for a supervised, one-peer screen sender. No listener or
//! ambient remote permissions. The parent holds its stdin for the lease.
pub fn dispatch() -> bool {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--puppyone-displays") => {
            let displays = puppyone_stream::desktop::displays();
            let control = !displays.is_empty() && puppyone_stream::desktop::control_available();
            println!(
                "{}",
                serde_json::json!({"displays":displays,"control":control})
            );
        }
        Some("--puppyone-screen") => {
            let Some(display) = args.next() else {
                return true;
            };
            let control = args.next().as_deref() == Some("control");
            if !puppyone_stream::desktop::displays().contains(&display)
                || (control && !puppyone_stream::desktop::control_available())
            {
                return true;
            }
            let opts = puppyone_stream::peer::StreamOptions {
                display,
                fps: 30,
                bitrate_kbps: 4000,
                test_pattern: false,
            };
            let mode = if control {
                puppyone_stream::Access::Control
            } else {
                puppyone_stream::Access::View
            };
            if let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                let _ = rt.block_on(puppyone_stream::serve(opts, mode));
                rt.shutdown_timeout(std::time::Duration::from_millis(250));
            }
        }
        _ => return false,
    }
    true
}
