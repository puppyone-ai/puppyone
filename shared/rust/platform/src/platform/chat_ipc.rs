//! Opt-in in-process transport for test runners without socket bind permission.
//! Only endpoint discovery differs. Authentication, framing, I/O and teardown
//! all use real Unix streams. Cross-process tests still need the named socket.
use crate::platform::local_ipc as os;
pub use os::{Stream, named_endpoint_path};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};
use tokio::sync::mpsc;

static ENDPOINTS: LazyLock<Mutex<HashMap<PathBuf, mpsc::Sender<Stream>>>> =
    LazyLock::new(Mutex::default);
pub enum Listener {
    Bound(os::Listener),
    Paired(PathBuf, tokio::sync::Mutex<mpsc::Receiver<Stream>>),
}
impl Listener {
    pub async fn bind(path: &Path) -> io::Result<Self> {
        if std::env::var("PUPPYONE_TEST_CHAT_IPC").as_deref() != Ok("pair") {
            return os::Listener::bind(path).await.map(Self::Bound);
        }
        let (tx, rx) = mpsc::channel(8);
        ENDPOINTS.lock().unwrap().insert(path.to_owned(), tx);
        Ok(Self::Paired(path.to_owned(), tokio::sync::Mutex::new(rx)))
    }
    pub async fn accept(&self) -> io::Result<Stream> {
        match self {
            Self::Bound(listener) => listener.accept().await,
            Self::Paired(_, rx) => rx
                .lock()
                .await
                .recv()
                .await
                .ok_or(io::ErrorKind::ConnectionAborted.into()),
        }
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        if let Self::Paired(path, _) = self {
            ENDPOINTS.lock().unwrap().remove(path);
        }
    }
}
pub async fn connect(path: &Path) -> io::Result<Stream> {
    let tx = ENDPOINTS.lock().unwrap().get(path).cloned();
    if let Some(tx) = tx {
        let (client, server) = Stream::pair()?;
        tx.send(server)
            .await
            .map_err(|_| io::ErrorKind::ConnectionRefused)?;
        Ok(client)
    } else {
        os::connect(path).await
    }
}
