use super::*;
use std::sync::Mutex;
use tokio::sync::watch;

#[test]
fn a_directory_retries_independently_and_recovers_its_own_refresh_policy() {
    let mut first = DirectoryRefresh::default();
    let mut other = DirectoryRefresh::default();
    assert_eq!(first.loaded(false), None);
    assert_eq!(first.loaded(true), Some(Duration::from_secs(30)));
    let waits: Vec<_> = (0..8).map(|_| first.retry().as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    assert_eq!(other.retry(), Duration::from_secs(1));
    assert_eq!(first.loaded(false), None);
    assert_eq!(first.retry(), Duration::from_secs(1));
}

#[derive(Default)]
struct Port(Mutex<Vec<&'static str>>);

impl DirectoryPort for Port {
    fn subscribe_projects(
        &self,
        home: bool,
        _: Vec<ProjectEdit>,
    ) -> Result<(ProjectDirectory, Receiver<()>), SessionPortError> {
        self.0.lock().unwrap().push("listen");
        let directory = if home {
            ProjectDirectory::default()
        } else {
            ProjectDirectory::single_folder(Vec::new())
        };
        Ok((directory, watch::channel(()).1))
    }

    fn membership(
        &self,
        edits: Vec<(ChatKey, bool)>,
        revision: i64,
    ) -> Result<DirectoryChanges, SessionPortError> {
        self.0
            .lock()
            .unwrap()
            .push(if edits.is_empty() { "read" } else { "edit" });
        Ok(DirectoryChanges {
            revision: revision + 1,
            entries: Vec::new(),
        })
    }
}

#[test]
fn subscribe_between_the_local_edit_and_the_baseline_even_on_reconnect() {
    let port = Port::default();
    let edits = vec![(("root".to_string(), "id".to_string()), true)];
    let (changes, _, _) = sync_local(DirectorySession(&port), edits, vec![], 9).unwrap();
    assert_eq!(changes.revision, 10);
    sync_local(DirectorySession(&port), vec![], vec![], 10).unwrap();
    assert_eq!(
        *port.0.lock().unwrap(),
        ["edit", "listen", "read", "listen", "read"]
    );
}

#[test]
fn a_remote_folder_subscription_has_its_reviewed_label_and_no_local_request() {
    let port = Port::default();
    let (index, _) = DirectoryGrant::for_share(false, "Reports".into())
        .subscribe(DirectorySession(&port), vec![])
        .unwrap();
    assert_eq!(index.projects[0].name, "Reports");
    assert_eq!(*port.0.lock().unwrap(), ["listen"]);
}
