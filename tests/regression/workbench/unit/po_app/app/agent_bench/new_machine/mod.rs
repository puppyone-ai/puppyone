use super::{BootDetail, BootStep, pick_random_appearance, step_for_boot_stage};
use crate::ui::components::{COMPUTER_COLORS, ComputerShape};
use crate::workspace::cloud::opening::BootStage;
use std::collections::HashSet;

#[test]
fn random_appearance_covers_all_retro_shapes_and_vibrant_colors() {
    let empty_shapes = HashSet::new();
    let empty_colors = HashSet::new();
    let mut seen_shapes = HashSet::new();
    let mut seen_colors = HashSet::new();
    for i in 0..32u64 {
        let (shape, color) = pick_random_appearance(&empty_shapes, &empty_colors, None, i, i);
        seen_shapes.insert(shape);
        seen_colors.insert(color);
    }
    assert_eq!(seen_shapes.len(), ComputerShape::CLOUD_PICKER_ORDER.len());
    assert_eq!(seen_colors.len(), COMPUTER_COLORS.len() - 1);
    assert!(
        !seen_colors.contains(&COMPUTER_COLORS[0]),
        "first picks keep This Mac's neutral Slate distinct"
    );
}

#[test]
fn random_appearance_prefers_unclaimed_and_avoids_immediate_repeat() {
    let used_shapes: HashSet<ComputerShape> = ComputerShape::CLOUD_PICKER_ORDER[..9]
        .iter()
        .copied()
        .collect();
    let used_colors: HashSet<u32> = COMPUTER_COLORS[1..6].iter().copied().collect();

    let first = pick_random_appearance(&used_shapes, &used_colors, None, 0, 0);
    assert!(!used_shapes.contains(&first.0));
    assert!(!used_colors.contains(&first.1));

    // Reopening immediately should pick a different unclaimed silhouette & color.
    let second = pick_random_appearance(&used_shapes, &used_colors, Some(first), 0, 0);
    assert!(!used_shapes.contains(&second.0));
    assert!(!used_colors.contains(&second.1));
    assert_ne!(second.0, first.0);
    assert_ne!(second.1, first.1);

    // Once every shape & vibrant color is already claimed, falls back gracefully
    // across the full catalog while still avoiding the immediately previous pick.
    let all_shapes: HashSet<ComputerShape> =
        ComputerShape::CLOUD_PICKER_ORDER.iter().copied().collect();
    let all_vibrant: HashSet<u32> = COMPUTER_COLORS[1..].iter().copied().collect();
    let fallback = pick_random_appearance(&all_shapes, &all_vibrant, Some(second), 0, 0);
    assert!(ComputerShape::CLOUD_PICKER_ORDER.contains(&fallback.0));
    assert!(COMPUTER_COLORS.contains(&fallback.1));
    assert_ne!(fallback.0, second.0);
    assert_ne!(fallback.1, second.1);
}

#[test]
fn server_boot_stages_map_truthfully_across_three_steps() {
    assert_eq!(
        step_for_boot_stage(BootStage::Checking),
        (BootStep::GettingMachine, BootDetail::Queueing)
    );
    assert_eq!(
        step_for_boot_stage(BootStage::Queued),
        (BootStep::GettingMachine, BootDetail::Queueing)
    );
    assert_eq!(
        step_for_boot_stage(BootStage::Allocating),
        (BootStep::GettingMachine, BootDetail::ProvisioningVm)
    );
    assert_eq!(
        step_for_boot_stage(BootStage::Connecting),
        (BootStep::SettingUpWorkspace, BootDetail::StartingServices)
    );
    assert_eq!(
        step_for_boot_stage(BootStage::Initializing),
        (
            BootStep::SettingUpWorkspace,
            BootDetail::InitializingWorkspace
        )
    );
    assert_eq!(
        step_for_boot_stage(BootStage::CheckingFiles),
        (BootStep::Connecting, BootDetail::VerifyingConnection)
    );
}

#[test]
fn a_revoked_creation_cannot_move_to_another_organization() {
    let org = |id: &str, can_create_projects| super::OrganizationMembership {
        id: id.into(),
        name: "Same name".into(),
        can_create_projects,
        ..Default::default()
    };
    let orgs = [org("a", true), org("b", true)];
    assert!(super::destination(&orgs, None).is_none());
    assert!(super::destination(&orgs[1..], Some("a")).is_none());
    assert_eq!(super::destination(&orgs, Some("b")).unwrap().id, "b");
    assert!(super::destination(&orgs[..1], Some("b")).is_none());
    assert!(super::destination(&[org("b", false)], Some("b")).is_none());
    assert!(super::destination(&[org("b", true), org("b", false)], Some("b")).is_none());
}
