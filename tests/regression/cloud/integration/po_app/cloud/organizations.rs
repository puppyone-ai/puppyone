use super::{CloudOrganizations, OrganizationStore, OrganizationMembership};
use gpui::{AppContext as _, TestAppContext};
use po_client::application::account::organizations_store::cache;
use po_client::cloud_access::livery::{LiveryFamily, LiverySpec};

fn fixture_machines() -> Vec<OrganizationMembership> {
    vec![
        OrganizationMembership {
            id: "org-personal".into(),
            name: "Personal".into(),
            is_default: true,
            role: Some("owner".into()),
            can_manage_space: true,
            can_create_projects: true,
            offers_windows: false,
            plan_id: Some("free".into()),
            livery_family: Some(LiveryFamily::Stars),
            livery_seed: Some(2048),
        },
        OrganizationMembership {
            id: "org-team".into(),
            name: "Design Ops".into(),
            is_default: false,
            role: Some("member".into()),
            can_manage_space: false,
            can_create_projects: true,
            offers_windows: false,
            plan_id: Some("team".into()),
            livery_family: None,
            livery_seed: None,
        },
    ]
}

#[gpui::test]
fn set_space_livery_updates_optimistically_and_persists_to_cache(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let scope = "https://api.puppyone.ai|user-1";
    let authority = "https://api.puppyone.ai|user-1|1";
    let initial = fixture_machines();

    let entity = cx.new(|_| CloudOrganizations {
        created: None,
        core: OrganizationStore::with_seeded(
            Some(authority.into()),
            Some((authority.into(), initial.clone(), false)),
            Some((scope.into(), initial)),
            1,
            Some(dir.path().to_path_buf()),
        ),
    });

    entity.update(cx, |s, cx| {
        // Seed wraps modulo 10_000 and persists for Personal Machine immediately.
        s.set_organization_livery("org-personal", LiveryFamily::Tartan, 14_321, cx);
    });

    entity.read_with(cx, |s, _| {
        let personal = s
            .organizations()
            .iter()
            .find(|sp| sp.id == "org-personal")
            .unwrap();
        assert_eq!(
            personal.livery(),
            LiverySpec {
                family: LiveryFamily::Tartan,
                seed: 4321,
            }
        );
    });

    let persisted = cache::read(dir.path(), scope).expect("cache written");
    let personal = persisted.iter().find(|sp| sp.id == "org-personal").unwrap();
    assert_eq!(personal.livery_family, Some(LiveryFamily::Tartan));
    assert_eq!(personal.livery_seed, Some(4321));
}
