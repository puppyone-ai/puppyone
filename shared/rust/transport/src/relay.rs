use std::sync::OnceLock;

/// The runtime the access side's connections live on. Callers outside it
/// (the editor's workers) wait on it with `block_on`.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("puppyone-transport")
            .enable_all()
            .build()
            .expect("transport runtime")
    })
}
