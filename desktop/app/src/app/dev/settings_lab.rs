//! `settings-fixture:<space>/<page>`: Settings by scope, signed in to a
//! fixture account with three spaces: Personal (just the account), Acme
//! Research (a team it owns, on Team) and Studio Lab (a team another person
//! owns, where it is a member). `<space>` is `me`, `acme` or `studio`;
//! `<page>` is `account`, `members`, `plan`, `space`, or one of This Mac's
//! (`general`, `appearance`, `typography`, `create-new`, `privacy`,
//! `experimental`, `local-agents`, `models`, `computers[-folders|-off|-peer|-cloud]`).
use crate::app::*;
use serde_json::json;

fn member(id: &str, name: &str, email: &str, role: &str) -> serde_json::Value {
    json!({"user_id": id, "display_name": name, "email": email, "role": role})
}

/// The fixture account's spaces, their people and their plans.
fn responder(case: &str) -> po_client::cloud_access::account::Responder {
    let case = case.to_owned();
    std::sync::Arc::new(move |request| {
        let path = request.path.as_str();
        // Every answer names the space it was asked about.
        let org = path
            .trim_start_matches("/billing")
            .trim_start_matches("/organizations/")
            .split('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let consumed = match case.as_str() {
            "menu-low" => 264,
            "menu-out" => 300,
            "menu" | "menu-flyout" => 0,
            _ => 180,
        };
        Ok(match path {
            "/organizations/" => json!([
                {"id": "me", "name": "alice", "is_default": true, "role": "owner",
                 "can_create_projects": true, "can_manage_space": true,
                 "billing_plan_id": "free"},
                {"id": "acme", "name": "Acme Research", "role": "owner",
                 "can_create_projects": true, "can_manage_space": true,
                 "billing_plan_id": "enterprise_v2"},
                {"id": "studio", "name": "Studio Lab", "role": "member",
                 "can_create_projects": true, "can_manage_space": false,
                 "billing_plan_id": "free"}]),
            "/projects/" => json!({"data": [{
                "id":"project-a", "name":"Cloud computer 1", "org_id":"me",
                "capabilities":["project.delete","project.settings.manage","project.member.manage"]
            }]}),
            "/projects/project-a" => json!({"data":{"id":"project-a","name":"Cloud computer 1",
                "org_id":"me","visibility":"org","capabilities":["project.member.manage","project.delete","project.settings.manage"]}}),
            "/projects/project-a/members" => json!({"data":[]}),
            "/projects/project-a/workbench" => json!({"data":{"sandbox":{
                "settings":{"desktop":true,"screen_stream":true},
                "features":[{"id":"screen_stream","installed":true,"enabled":true}],
                "desktop_entitled":true
            }}}),
            "/organizations/me/members" => {
                json!([member("alice", "Alice", "alice@example.test", "owner")])
            }
            "/organizations/acme/members" => json!([
                member("alice", "Alice", "alice@example.test", "owner"),
                member("mia", "Mia Chen", "mia@acme.ai", "member"),
                member("leo", "Leo Park", "leo@acme.ai", "member"),
                member("sam", "Sam Lee", "sam@acme.ai", "viewer")
            ]),
            "/organizations/studio/members" => json!([
                member("ada", "Ada Wong", "ada@studio.dev", "owner"),
                member("alice", "Alice", "alice@example.test", "member")
            ]),
            "/organizations/me/access" | "/organizations/acme/access" => {
                json!({"org_id": org, "user_id": "alice", "role": "owner",
                    "can_manage_billing": true})
            }
            "/organizations/studio/access" => json!({"org_id": "studio", "user_id": "alice",
                "role": "member", "can_manage_billing": false}),
            "/billing/catalog" => crate::features::settings::lab_catalog(),
            "/billing/organizations/acme/summary" => json!({"org_id": "acme",
                "plan_id": "enterprise_v2", "status": if case == "menu-due" { "past_due" } else { "active" }, "seat_quantity": 3,
                "current_period_end": "2026-12-19T00:00:00Z", "cancel_at_period_end": false,
                "portal_available": true, "seat_changes_available": true}),
            p if p.ends_with("/summary") => json!({"org_id": org, "plan_id": "free",
                "status": "free", "seat_quantity": 1}),
            p if p.ends_with("/usage") => json!({"runtime": {"org_id": org,
                "allowance": {"granted_units": if org == "acme" { 18000 } else { 300 }, "consumed_units": consumed,
                    "reserved_units": 0, "resets_at": "2027-01-01T00:00:00Z",
                    "unit_seconds": 60}},
                "storage": {"logical_bytes": 420_000_000u64, "limit_bytes": 1_000_000_000u64}}),
            p if p.ends_with("/operations") => json!([]),
            _ => json!([]),
        })
    })
}

impl Shell {
    pub fn lab_settings(&mut self, case: &str, cx: &mut Context<Self>) {
        use crate::features::settings::Page;
        let (space, page) = case.split_once('/').unwrap_or((case, "members"));
        let computer = page.to_owned();
        let page = match page {
            "other-computers" | "computers" | "computers-folders" | "computers-off"
            | "computers-peer" | "computers-cloud" => Page::OtherComputers,
            "account" => Page::Account,
            "plan" => Page::Plan,
            "space" => Page::SpaceSettings,
            "general" => Page::General,
            "appearance" | "appearance-advanced" => Page::Appearance,
            "typography" => Page::Typography,
            "create-new" => Page::CreateNew,
            "privacy" => Page::Privacy,
            "experimental" => Page::Experimental,
            "local-agents" => Page::LocalAgents,
            "models" => Page::ModelConnections,
            _ => Page::Space,
        };
        let (broker, browser) =
            po_client::cloud_access::account::responding_account_fixture(responder(&computer));
        crate::features::cloud::account::install_fixture(broker, browser, cx);
        self.prefs.store.update(cx, |p, _| {
            p.state.experimental.cloud_workspace = true;
            p.state.experimental.payments = true;
            if page == Page::OtherComputers {
                p.state.experimental.cloud_computer_screen = true;
            }
        });
        crate::features::cloud::global_machines(cx)
            .update(cx, |spaces, cx| spaces.ensure(true, true, true, cx));
        let menu = computer.starts_with("menu");
        let sidebar = self.agent.sidebar.clone();
        if !menu {
            self.open_modal(Modal::Task(Task::Settings), cx);
        }
        let settings = self.dialogs.read(cx).settings.clone();
        let space = space.to_owned();
        // The page is chosen once the spaces are read, as a person would.
        cx.spawn(async move |_, cx| {
            for _ in 0..200 {
                let ready = cx.update(|cx| {
                    crate::features::cloud::global_machines_read(cx)
                        .is_some_and(|s| s.organizations().len() == 3)
                });
                if ready {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
            }
            if menu {
                sidebar.update(cx, |sidebar, cx| {
                    use crate::features::cloud;
                    if let Some(key) = cloud::current_memberships(cx)
                        .and_then(|m| m.authority())
                        .map(str::to_owned)
                    {
                        cloud::switch_organization(&key, &space, cx);
                    }
                    sidebar.lab_open_workspace(cx);
                });
                return;
            }
            settings.update(cx, |s, cx| {
                s.lab_follow_account(cx);
                s.set_space_context(None, Some(space), None, cx);
                s.select_page(page, cx);
                if computer == "appearance-advanced" {
                    s.lab_advanced(cx);
                }
            });
            if page == Page::OtherComputers {
                for _ in 0..100 {
                    if cx.update(|cx| {
                        let catalog = crate::features::cloud::global_catalog(cx);
                        !catalog.read(cx).visible_projects(cx).is_empty()
                    }) {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(10))
                        .await;
                }
                let peer = cx.update(|cx| install_computers(&computer, cx));
                settings.update(cx, |s, cx| s.lab_computers(&computer, peer, cx));
            }
        })
        .detach();
    }
}

fn install_computers(case: &str, cx: &mut App) -> &'static str {
    use crate::features::computers::{self, LocalServerStatus, SharedFolder};
    use serde_json::json;
    const LOCAL: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
    const PEER: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
    const HOME: &str = "aa000000-1111-4444-8888-000000000001";
    const DESIGNS: &str = "aa000000-1111-4444-8888-000000000002";
    const PROJECTS: &str = "aa000000-1111-4444-8888-000000000003";
    let paths = |id: &str, name: &str| {
        json!({
            "id":id, "name":name, "state":"active", "revision":1, "capabilities":["folder.read"]
        })
    };
    let directory = json!({"devices":[
        {"id":LOCAL, "state":"active", "revision":1, "online":true, "name":"STEVE",
            "folders":[paths(HOME,"Home"),paths(DESIGNS,"Designs")]},
        {"id":PEER, "state":"active", "revision":1, "online":true,
            "platform":"windows", "name":"ThinkPad", "folders":[paths(PROJECTS,"Projects")]}
    ]});
    computers::global(cx).update(cx, |c, cx| {
        c.install_fixture(&directory, LOCAL, cx);
        cx.notify();
    });
    computers::local_server(cx).update(cx, |l, cx| {
        l.status = Some(LocalServerStatus {
            state: "online".into(),
            device_id: Some(LOCAL.into()),
            paused: case == "computers-off",
            screen_mode: Some("view".into()),
            device_exec: Some(false),
            folders: vec![
                SharedFolder {
                    folder_id: HOME.into(),
                    name: "Home".into(),
                    ..Default::default()
                },
                SharedFolder {
                    folder_id: DESIGNS.into(),
                    name: "Designs".into(),
                    writable: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        cx.notify();
    });
    PEER
}
