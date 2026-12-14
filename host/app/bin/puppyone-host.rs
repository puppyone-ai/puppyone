//! `puppyone-host`: the PuppyOne Host without the app (a cloud computer,
//! or any computer that runs Agents for its owner's other devices).
//!
//! `puppyone-host --headless --data-dir /var/lib/puppyone --deployment https://api.puppyone.ai/api/v1`
fn main() {
    // Start with an empty signal mask whatever launched us, so the Host
    // hears its Agents exit (SIGCHLD) and stops when asked (SIGTERM).
    po_platform::platform::process::reset_signal_mask();
    let config = match puppyone_host::HostConfig::from_args(
        std::env::args().skip(1),
        |key| std::env::var(key).ok(),
        po_platform::platform::data_dir,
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
