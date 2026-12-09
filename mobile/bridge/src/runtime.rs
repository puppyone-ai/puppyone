//! One small async runtime for the whole process: the Broker's watchers and
//! the reads the views ask for. Blocking core calls run on its blocking pool.

use std::sync::OnceLock;

pub(crate) fn get() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("po-mobile")
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}
