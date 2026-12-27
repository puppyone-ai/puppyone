//! Entry point for a supervised, one-peer screen sender. No listener or
//! ambient remote permissions. The parent holds its stdin for the lease.
pub fn dispatch() -> bool {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--puppyone-displays") => {
            let displays = crate::platform::displays();
            let control = !displays.is_empty() && crate::platform::control_available();
            println!(
                "{}",
                serde_json::json!({"displays":displays,"control":control})
            );
        }
        Some("--puppyone-screen") => {
            let Some(display) = args.next() else {
                return true;
            };
            use crate::platform::Access;
            let mode = match args.next().as_deref() {
                Some("control") => Access::Control,
                Some("preview") => Access::Preview,
                _ => Access::View,
            };
            if !crate::platform::displays().contains(&display)
                || (mode == Access::Control && !crate::platform::control_available())
            {
                return true;
            }
            let opts = crate::platform::StreamOptions {
                display,
                fps: 30,
                bitrate_kbps: 4000,
                test_pattern: false,
            };
            if let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                let _ = rt.block_on(crate::platform::serve_supervised(opts, mode));
                rt.shutdown_timeout(std::time::Duration::from_millis(250));
            }
        }
        _ => return false,
    }
    true
}
