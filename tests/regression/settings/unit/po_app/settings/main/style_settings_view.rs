use super::*;
use core::prelude::v1::test;

fn style(id: &str, themed: bool, views: &[&str]) -> Style {
    Style {
        id: id.into(),
        themed,
        views: views.iter().map(|v| v.to_string()).collect(),
        colors: false,
        preview: None,
        picture: None,
        tint: None,
    }
}

#[test]
fn collapsed_styles_keep_slots_stable_and_show_the_active_package() {
    let styles = [
        style("board", true, &[]),
        style("celadon", true, &[]),
        style("headline", true, &[]),
        style("metro", true, &[]),
        style("paper", true, &[]),
        style("soda", true, &[]),
    ];
    let collapsed: Vec<&str> = visible_styles(&styles, None, false)
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(collapsed, ["board", "paper", "soda", "celadon"]);
    let same: Vec<_> = visible_styles(&styles, Some("paper"), false)
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(same, collapsed);

    let promoted: Vec<&str> = visible_styles(&styles, Some("metro"), false)
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(promoted, ["board", "paper", "soda", "metro"]);

    let expanded: Vec<&str> = visible_styles(&styles, None, true)
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        expanded,
        ["board", "celadon", "headline", "metro", "paper", "soda"]
    );
}

#[test]
fn package_ids_read_as_names() {
    assert_eq!(display_name("night-express"), "Night Express");
    assert_eq!(display_name("afterglow"), "Afterglow");
    assert_eq!(display_name("my_template"), "My Template");
}

/// One package is one look: choosing it sets its whole look and its
/// sidebar together, and Official clears both.
#[test]
fn a_style_sets_its_look_and_sidebar_together() {
    let afterglow = style("afterglow", true, &["radio"]);
    let midnight = style("midnight", false, &["express", "sunset"]);
    let styles = [afterglow.clone(), midnight.clone()];
    let mut prefs = Preferences::default();
    assert_eq!(current(&prefs, &styles), (None, None));

    afterglow.apply(&mut prefs);
    assert_eq!(
        prefs.experimental.workbench_template.as_deref(),
        Some("afterglow")
    );
    assert_eq!(
        prefs.experimental.left_sidebar_template,
        Some(("afterglow".into(), "radio".into()))
    );
    assert_eq!(current(&prefs, &styles), (Some("afterglow".into()), None));

    // A sidebar-only package wears Official for the rest.
    midnight.apply(&mut prefs);
    assert_eq!(prefs.experimental.workbench_template, None);
    assert_eq!(
        prefs.experimental.left_sidebar_template,
        Some(("midnight".into(), "express".into()))
    );
    // Choosing it again keeps the sidebar already chosen from it.
    prefs.experimental.left_sidebar_template = Some(("midnight".into(), "sunset".into()));
    midnight.apply(&mut prefs);
    assert_eq!(
        prefs.experimental.left_sidebar_template,
        Some(("midnight".into(), "sunset".into()))
    );
    assert_eq!(current(&prefs, &styles), (Some("midnight".into()), None));
}

/// A package that has gone missing is reported and Official stands in.
#[test]
fn a_missing_package_falls_back_to_official() {
    let mut prefs = Preferences::default();
    prefs.experimental.workbench_template = Some("gone".into());
    assert_eq!(current(&prefs, &[]), (None, Some("gone".into())));
}
