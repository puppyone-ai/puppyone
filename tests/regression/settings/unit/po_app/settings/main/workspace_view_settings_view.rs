use core::prelude::v1::test;

/// The workspace view is no switch: a choice of two named views, the
/// ADE View first.
#[test]
fn the_workspace_view_is_a_choice_of_two_named_views() {
    crate::localization::set_current("en");
    let prefs = super::Preferences::default();
    assert_eq!(prefs.workspace_view, super::WorkspaceView::Agent);
    assert_eq!(
        super::VIEWS.map(|(view, label, _)| (view, crate::localization::t(label))),
        [
            (super::WorkspaceView::Agent, "ADE View"),
            (super::WorkspaceView::Files, "IDE View"),
        ]
    );
    assert_eq!(
        crate::localization::t("settings.appearance.adeSidebar"),
        "ADE sidebar"
    );
    assert_eq!(
        crate::localization::t("settings.appearance.ideWindow"),
        "IDE window"
    );
}
