use super::*;

#[test]
fn disk_roundtrip_is_account_scoped_and_clears_stale_active_flag() {
    let dir = tempfile::tempdir().unwrap();
    let mut projects = HashMap::new();
    projects.insert(
        "p-1".into(),
        CachedCloudProjectDetails {
            previews: vec![CachedFilePreview {
                name: "index.html".into(),
                kind: "html".into(),
            }],
            previews_modified: Some(500),
            previews_fetched_ms: 1000,
            agents: vec![CachedProjectAgent {
                id: "a-1".into(),
                name: "Grok Bot".into(),
                avatar: None,
                active: true,
                last_active_at: Some("2026-11-26T10:00:00Z".into()),
            }],
            agents_fetched_ms: 1000,
            ..Default::default()
        },
    );
    disk::write_cloud(dir.path(), "https://api.a:user-1", &projects);

    assert!(disk::read_cloud(dir.path(), "https://api.a:user-2").is_none());
    let restored = disk::read_cloud(dir.path(), "https://api.a:user-1").unwrap();
    let p1 = &restored["p-1"];
    assert_eq!(p1.previews.len(), 1);
    assert_eq!(p1.agents.len(), 1);
    assert_eq!(p1.agents[0].name, "Grok Bot");
    assert!(
        !p1.agents[0].active,
        "cold disk read must never fake a stale live active dot"
    );

    // Recording agents through HomeDetailsCore also persists under the active scope
    // and drops the live active dot on cold read.
    let mut cache = HomeDetailsCore::new(Some(dir.path().to_path_buf()), None);
    cache.record_cloud_agents(
        "https://api.a:user-1",
        "p-2",
        vec![CachedProjectAgent {
            id: "a-2".into(),
            name: "Coder".into(),
            avatar: None,
            active: true,
            last_active_at: None,
        }],
        2000,
    );
    let restored2 = disk::read_cloud(dir.path(), "https://api.a:user-1").unwrap();
    assert_eq!(restored2["p-2"].agents[0].name, "Coder");
    assert!(!restored2["p-2"].agents[0].active);

    clear_disk_cache(dir.path());
    assert!(disk::read_cloud(dir.path(), "https://api.a:user-1").is_none());
}
