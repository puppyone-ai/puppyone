use super::*;
use serde_json::json;

#[test]
fn clients_are_addressed_by_registration_not_platform_or_display_name() {
    let binding = Binding {
        user: Uuid::new_v4().to_string(),
        instance: Uuid::new_v4(),
        epoch: 1,
        environment: crate::cloud_access::account::model::Environment::new(
            "http://127.0.0.1:9/api/v1",
            "http://127.0.0.1:9",
        )
        .unwrap(),
    };
    let id = Uuid::new_v4();
    let first = json!({"client_id":id, "platform":"ios", "name":"Phone"});
    let second = json!({"client_id":Uuid::new_v4(), "platform":"ios", "name":"Phone"});
    let rows = project(
        json!({"clients":[first,second]}),
        &binding,
        Some(&id.to_string()),
    )
    .unwrap();
    assert!(rows[0].current && !rows[1].current);
    assert!(project(json!({"clients":[first,first]}), &binding, None).is_err());
    assert!(project(json!({"devices":[]}), &binding, None).is_err());
    assert!(
        project(json!({"clients":[]}), &binding, None)
            .unwrap()
            .is_empty()
    );
}
