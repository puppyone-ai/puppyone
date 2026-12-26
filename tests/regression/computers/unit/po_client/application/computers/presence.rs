use super::*;

fn binding() -> Binding {
    let (broker, _) =
        crate::cloud_access::account::responding_account_fixture(std::sync::Arc::new(|_| {
            panic!("registration decisions never make requests")
        }));
    broker.signed_in_binding().unwrap()
}

#[test]
fn passive_start_explicit_opt_out_and_retry_are_different_states() {
    use ConnectionProgress::*;
    use PresenceStep::*;
    let mut workflow = AutomaticAccess::default();
    let owner = binding();
    assert!(!workflow.set_enabled(false));
    assert_eq!(workflow.next_step(&owner, false, None), Wait);
    assert!(!workflow.set_enabled(true));
    assert_eq!(workflow.next_step(&owner, false, None), Attach);
    assert_eq!(workflow.progress(None, true), Some(Connecting));
    assert_eq!(
        workflow.next_step(&owner, true, None),
        Configure(owner.environment.api().trim_end_matches('/').to_owned())
    );
    let off = LocalServerStatus {
        state: "off".into(),
        ..Default::default()
    };
    workflow.back_off(Duration::from_secs(30));
    assert_eq!(workflow.progress(Some(&off), false), Some(RetryPending));
    assert_eq!(workflow.next_step(&owner, true, None), Wait);
    workflow.retry_now();
    assert_eq!(workflow.next_step(&owner, false, None), Attach);
    workflow.back_off(Duration::from_secs(30));
    assert!(workflow.set_enabled(false));
    assert_eq!(workflow.progress(Some(&off), true), None);
    assert!(!workflow.set_enabled(false));
    assert!(!workflow.set_enabled(true));
    assert_eq!(workflow.next_step(&owner, false, None), Attach);
}

#[test]
fn a_registration_cannot_mask_a_stopped_connector_or_resume_a_pause() {
    use PresenceStep::*;
    let owner = binding();
    let mut workflow = AutomaticAccess::default();
    workflow.set_enabled(true);
    let mut status: LocalServerStatus = serde_json::from_value(serde_json::json!({
        "deployment":owner.environment.api().trim_end_matches('/'),
        "registered":{"accountId":owner.user, "deviceId":uuid::Uuid::new_v4()},
        "state":"off"
    }))
    .unwrap();
    assert_eq!(workflow.next_step(&owner, true, Some(&status)), Register);
    status.paused = true;
    assert_eq!(workflow.next_step(&owner, true, Some(&status)), Wait);
    assert_eq!(workflow.progress(Some(&status), true), None);
    status.paused = false;
    status.state = "online".into();
    assert_eq!(workflow.next_step(&owner, true, Some(&status)), Wait);
    assert_eq!(workflow.progress(Some(&status), true), None);
    status.home_pending = true;
    assert_eq!(workflow.next_step(&owner, true, Some(&status)), Register);
    status.reconnect_account = Some(owner.user.clone());
    assert_eq!(workflow.next_step(&owner, true, Some(&status)), Wait);
}
