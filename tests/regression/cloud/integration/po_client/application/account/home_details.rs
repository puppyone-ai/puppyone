use super::*;
use po_contracts::cloud::ApiRequest;
use serde_json::{Value, json};

#[derive(Default)]
struct Cloud(Mutex<Vec<String>>);

impl services::Transport for Cloud {
    fn request(&self, request: ApiRequest) -> services::Result<Value> {
        self.0.lock().unwrap().push(request.path.clone());
        if request.path.ends_with("/ls") {
            return Ok(json!({"data": {"entries": [
                {"name":"z12.md"}, {"name":"index.html"}, {"name":"z2.md"}, {"name":".hidden"}
            ]}}));
        }
        if request.path.ends_with("/agent-links") {
            return Ok(if request.path.contains("/p0/") {
                json!({"connections":[{"id":"bot","name":"Demo","admission":"link","grant_id":"grant"}]})
            } else {
                json!({"connections":[]})
            });
        }
        assert!(request.path.ends_with("/access/sessions"));
        Err(services::Error::Unavailable)
    }
}

#[test]
fn schedules_each_project_once_and_only_queries_sessions_for_connected_agents() {
    let api = Arc::new(Cloud::default());
    let mut home = HomeDetailsCore::new(None, None);
    home.ensure_scope(Some("a"), false, false);
    let targets = (0..8)
        .map(|n| (format!("p{n}"), Some(9)))
        .collect::<Vec<_>>();
    let batch = home.prepare(api.clone(), &targets, false).unwrap();
    assert_eq!(batch.workers.len(), DETAILS_CONCURRENCY);
    assert!(home.prepare(api.clone(), &targets, false).is_none());
    std::thread::scope(|s| {
        for worker in batch.workers {
            s.spawn(move || worker.run());
        }
    });
    while let Ok(done) = batch.results.try_recv() {
        assert!(home.apply_details(done));
    }
    assert_eq!(api.0.lock().unwrap().len(), 17);
    assert_eq!(home.projects().len(), 8);
    let project = &home.projects()["p0"];
    assert_eq!(project.previews[0].kind, "html");
    assert_eq!(project.previews[1].name, "z2.md");
    assert_eq!(project.agents[0].name, "Demo");
    assert!(home.prepare(api, &targets, false).is_none());
}

#[test]
fn completion_cannot_release_or_repopulate_a_reassigned_claim() {
    let api = Arc::new(Cloud::default());
    let mut home = HomeDetailsCore::new(None, None);
    home.ensure_scope(Some("a"), false, false);
    let targets = [("p1".to_string(), None)];
    let first = home.prepare(api.clone(), &targets, false).unwrap();
    home.ensure_scope(Some("b"), false, false);
    let second = home.prepare(api.clone(), &targets, false).unwrap();
    for worker in first.workers {
        worker.run();
    }
    assert!(!home.apply_details(first.results.try_recv().unwrap()));
    assert!(home.prepare(api.clone(), &targets, false).is_none());
    home.prune_to_catalog(&Default::default());
    let third = home.prepare(api.clone(), &targets, false).unwrap();
    for worker in second.workers {
        worker.run();
    }
    assert!(!home.apply_details(second.results.try_recv().unwrap()));
    assert!(home.projects().is_empty());
    assert!(home.prepare(api, &targets, false).is_none());
    for worker in third.workers {
        worker.run();
    }
    assert!(home.apply_details(third.results.try_recv().unwrap()));
}

#[test]
fn failed_subreads_are_distinct_from_access_withdrawal() {
    assert_eq!(
        response::<u8>(Err(services::Error::Status(403))),
        Some(vec![])
    );
    assert_eq!(response::<u8>(Err(services::Error::Status(503))), None);
}
