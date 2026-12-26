use super::*;
use Capability::*;

#[test]
fn verified_owners_use_native_agents_even_without_a_guest_sandbox() {
    use super::AgentAuthority::{CloudOwner, Guest, PersonalOwner};
    assert_eq!(
        FolderAccess::for_server(true, false, PersonalOwner, true).capabilities(),
        [Read, Write, Agent]
    );
    assert_eq!(
        FolderAccess::for_server(true, false, PersonalOwner, false).capabilities(),
        [Read, Write]
    );
    assert!(
        FolderAccess::for_server(false, true, PersonalOwner, true)
            .capabilities()
            .is_empty()
    );
    let managed = FolderAccess::for_server(false, false, CloudOwner, true);
    assert_eq!(managed.capabilities(), [Read, Write, Agent]);
    assert_eq!(
        FolderAccess::for_server(false, false, CloudOwner, false).capabilities(),
        [Read, Write]
    );
    assert_eq!(
        FolderAccess::for_server(true, false, Guest, true).capabilities(),
        [Read, Write]
    );
    assert_eq!(
        FolderAccess::for_server(true, true, Guest, false).capabilities(),
        [Read, Write, Shell, Git]
    );
    let grants = FolderAccess::personal(true, true).execution;
    assert_eq!(
        managed.restrict_execution(grants),
        Execution {
            agent: true,
            ..Default::default()
        }
    );
}

#[test]
fn guest_execution_needs_both_file_grants_and_a_supported_sandbox() {
    for mask in 0..32 {
        let grants: Vec<_> = [Read, Write, Shell, Git, Agent]
            .into_iter()
            .enumerate()
            .filter_map(|(i, cap)| (mask & (1 << i) != 0).then_some(cap))
            .collect();
        let offered = FolderAccess::from_grants(&grants);
        assert_eq!(offered.read, mask & 1 == 1);
        assert_eq!(offered.write, mask & 3 == 3);
        assert_eq!(offered.execution.terminal, mask & 7 == 7);
        assert_eq!(offered.execution.git, mask & 11 == 11);
        assert_eq!(offered.execution.agent, mask & 19 == 19);
        assert_eq!(FolderAccess::from_grants(&offered.capabilities()), offered);
    }
    assert_eq!(
        FolderAccess::personal(true, false).capabilities(),
        [Read, Write]
    );
    assert!(
        FolderAccess::personal(false, true)
            .capabilities()
            .is_empty()
    );
    assert!(
        !FolderAccess::personal(true, false).permits_execution(Execution {
            agent: true,
            ..Default::default()
        })
    );
}
