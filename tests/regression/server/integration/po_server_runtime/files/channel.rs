use po_client::server_access::files::FilesClient;
use crate::files::{FileService, Folders, Grant};
use super::*;

struct One(std::path::PathBuf);
impl Folders for One {
    fn resolve(&self, folder: &str) -> Option<Grant> {
        (folder == "f").then(|| Grant {
            root: self.0.clone(),
            active: true,
            capabilities: vec![Capability::Read, Capability::Write],
        })
    }
}

/// A read that gets no answer times out; a write without one is
/// reported as uncertain, never as not written.
#[tokio::test(start_paused = true)]
async fn an_unanswered_read_times_out_and_an_unanswered_write_is_uncertain() {
    let (_host, access) = tokio::io::duplex(64 * 1024);
    let client = FilesClient::new(access);
    let read = client
        .request(&Request::Read {
            path: "a.md".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(
        (read.code.as_str(), read.outcome_unknown),
        ("device_timeout", false)
    );
    let write = client
        .request(&Request::Mkdir { path: "c".into() })
        .await
        .unwrap_err();
    assert_eq!(
        (write.code.as_str(), write.outcome_unknown),
        ("device_timeout", true)
    );
}

/// The protocol both ways over one stream: requests, errors, a watch,
/// and the end of the connection failing what is in flight.
#[tokio::test]
async fn the_files_channel_carries_requests_errors_and_watches() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("a.md"), "hello").unwrap();
    let files = Arc::new(FileService::new(Arc::new(One(root.clone()))));
    let (host, access) = tokio::io::duplex(64 * 1024);
    let served = tokio::spawn(serve(host, files, None, "f".into(), Arc::new(|_| true)));
    let client = FilesClient::new(access);
    let read = client
        .request(&Request::Read {
            path: "a.md".into(),
        })
        .await
        .unwrap();
    assert_eq!(read["content_base64"], "aGVsbG8=");
    let missing = client
        .request(&Request::Read {
            path: "nope.md".into(),
        })
        .await
        .unwrap_err();
    assert_eq!((missing.code.as_str(), missing.status), ("not_found", 404));
    let (guard, mut events) = client.watch().await.unwrap();
    assert_eq!(events.recv().await.unwrap(), Some((vec![], true)));
    std::fs::write(root.join("b.md"), "b").unwrap();
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(5), events.recv())
            .await
            .expect("a change")
        {
            Some(Some((paths, reset))) if reset || paths.iter().any(|p| p == "b.md") => break,
            Some(_) => continue,
            None => panic!("the watch ended"),
        }
    }
    drop(guard);
    served.abort();
    // The host is gone: requests fail as a lost network.
    let lost = client
        .request(&Request::Mkdir { path: "c".into() })
        .await
        .unwrap_err();
    assert_eq!(lost.code, "network_unavailable");
}

#[tokio::test]
async fn remote_activity_reports_only_successful_file_reads_and_writes() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let files = Arc::new(FileService::new(Arc::new(One(root))));
    let (host, access) = tokio::io::duplex(64 * 1024);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let served = tokio::spawn(serve_files(
        host,
        files,
        None,
        "f".into(),
        Arc::new(|_| true),
        false,
        Some(Arc::new(move |write| tx.send(write).unwrap())),
    ));
    let client = FilesClient::new(access);
    let read = Request::Read { path: "file.md".into() };
    assert!(client.request(&read).await.is_err());
    assert!(rx.try_recv().is_err());
    let write = Request::Write {
        path: "file.md".into(),
        content_base64: "TWFj".into(),
        expected_revision: Some(None),
    };
    client.request(&write).await.unwrap();
    assert!(rx.try_recv().unwrap());
    assert!(client.request(&write).await.is_err());
    assert!(rx.try_recv().is_err());
    client.request(&read).await.unwrap();
    assert!(!rx.try_recv().unwrap());
    served.abort();
}
