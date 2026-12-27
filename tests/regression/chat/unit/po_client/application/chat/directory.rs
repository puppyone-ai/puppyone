use super::*;
use std::sync::Mutex;
use tokio::sync::watch;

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
