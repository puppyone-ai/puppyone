use super::*;
use core::prelude::v1::test;
#[gpui::test]
fn one_writer_installs_the_palette_and_the_type_scale(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        assert!(cx.is_dark(), "dark until preferences say otherwise");
        let light = Appearance::new(false, theme::DEFAULT_PACK, Scale::Large, false);
        assert!(light.clone().apply(None, cx));
        assert!(!cx.is_dark());
        assert_eq!(
            cx.palette().text,
            theme::pack_theme(theme::DEFAULT_PACK, false).text
        );
        assert_eq!(theme::scale(), Scale::Large);
        assert!(
            !light.apply(None, cx),
            "re-applying the same appearance is a no-op"
        );
        Appearance::default().apply(None, cx);
        assert_eq!(theme::scale(), Scale::Medium);
    });
}

/// `desktop tooltip theme`: Kit overlays (tooltips, popovers) take the
/// active palette's menu and text colors through light, dark and Sub
/// Theme changes.
#[gpui::test]
fn kit_overlays_follow_light_dark_and_sub_theme_changes(cx: &mut gpui::TestAppContext) {
    use gpui_kit::component::Theme as KitTheme;
    cx.update(|cx| {
        gpui_kit::init(cx);
        // A Sub Theme whose menus differ from the default's in both modes.
        let other = theme::pack_choices()
            .map(|(id, _)| id)
            .find(|id| {
                [false, true].iter().all(|&dark| {
                    theme::pack_theme(id, dark).menu_bg
                        != theme::pack_theme(theme::DEFAULT_PACK, dark).menu_bg
                })
            })
            .expect("a Sub Theme with its own menus");
        for (dark, pack) in [
            (false, theme::DEFAULT_PACK),
            (true, theme::DEFAULT_PACK),
            (true, other),
            (false, other),
        ] {
            Appearance::new(dark, pack, Scale::Medium, false).apply(None, cx);
            let palette = theme::pack_theme(pack, dark);
            let kit = KitTheme::global(cx);
            assert_eq!(
                (kit.popover, kit.popover_foreground, kit.background),
                (
                    palette.menu_bg.into(),
                    palette.text.into(),
                    palette.canvas.into()
                ),
                "{pack} dark={dark}"
            );
        }
        // And the selected type scale.
        Appearance::new(true, theme::DEFAULT_PACK, Scale::Large, false).apply(None, cx);
        let large = KitTheme::global(cx).font_size;
        assert_eq!(large, gpui::px(theme::font_size(theme::FONT)));
        Appearance::default().apply(None, cx);
        assert!(KitTheme::global(cx).font_size < large);
    });
}

#[gpui::test]
fn visual_overrides_refresh_without_a_palette_change_and_clear_on_exit(
    cx: &mut gpui::TestAppContext,
) {
    use po_theme::visuals::{Visuals, product_type};

    cx.update(|cx| {
        let agent =
            Appearance::new(true, theme::DEFAULT_PACK, Scale::Large, false).with_agent_stage(true);
        agent.clone().apply(None, cx);
        let standard = Visuals::for_mode(true);
        let mut edited = standard.clone();
        edited.typography = product_type();
        edited.chat.bubble_fraction = 0.58;
        edited.tools.card_radius = 0.;
        edited.files.row_height = 111.;
        edited.indicators.waiting = 0x19ab88fe;
        let draft = agent.clone().with_visuals(edited.into());

        assert!(draft.clone().apply(None, cx));
        assert_eq!(theme::visuals::chat().bubble_fraction, 0.58);
        assert_eq!(theme::visuals::tools().card_radius, 0.);
        assert_eq!(theme::visuals::files().row_height, 111.);
        assert_eq!(theme::sidebar_status_waiting(true), gpui::rgba(0x19ab88fe));
        assert_eq!(theme::ty(), &product_type()[Scale::Large.index()]);
        assert!(!draft.apply(None, cx));

        assert!(agent.apply(None, cx));
        assert_eq!(theme::visuals::chat(), standard.chat);
        assert_eq!(theme::visuals::tools(), standard.tools);
        assert_eq!(theme::visuals::files(), standard.files);
        assert_eq!(theme::ty(), &standard.typography[Scale::Large.index()]);
        Appearance::default().apply(None, cx);
    });
}

#[gpui::test]
fn sidebar_and_attachment_overrides_follow_the_active_style(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        for dark in [false, true] {
            let base = Appearance::new(dark, theme::DEFAULT_PACK, Scale::Medium, false)
                .with_agent_stage(true);
            base.clone().apply(None, cx);
            let t = theme::Theme::new(dark).with_agent_stage(true);
            let standard = po_theme::visuals::Visuals::for_mode(dark);
            let original = theme::sidebar_machine_ink(dark);
            let expected_location =
                theme::mix(t.muted, t.ink_tertiary(), if dark { 0.7 } else { 0.5 });
            assert_eq!(original, gpui::rgb(if dark { 0x9d9890 } else { 0x857f76 }));
            assert_eq!(theme::location_ink(&t), expected_location);
            assert_eq!(standard.attachments.image_icon, 18.);
            assert_eq!(standard.attachments.image_stroke, 2.);
            assert_eq!(standard.attachments.remove_icon, 12.);
            assert_eq!(standard.attachments.card, 40.);

            let mut v = standard.clone();
            v.indicators.sidebar_machine = 0xa45632ef;
            v.tints.location_muted = 1.;
            v.marks.space_tones[1] = 0x2277bcff;
            v.marks.slate = 0x81a145ff;
            v.tints.nav_selected = 0.;
            v.tints.nav_hover = 1.;
            v.attachments.image_icon = 23.;
            v.attachments.remove_stroke = 1.4;
            v.sidebar.action_stroke = 1.2;
            assert!(v.validate().is_ok());
            base.clone().with_visuals(v.into()).apply(None, cx);

            assert_eq!(theme::sidebar_machine_ink(dark), gpui::rgba(0xa45632ef));
            assert_eq!(theme::location_ink(&t), t.muted);
            assert_eq!(theme::machine_mark(1, dark), gpui::rgba(0x2277bcff));
            assert_eq!(
                theme::computer_mark_body(0x5f6670, dark),
                gpui::rgba(0x81a145ff)
            );
            assert_eq!(theme::sidebar_nav_row_bg(true, false, &t), t.sidebar);
            assert_eq!(
                theme::sidebar_nav_row_bg(false, true, &t),
                theme::sidebar_nav_row_bg(true, true, &t)
            );
            assert_eq!(theme::visuals::attachments().image_icon, 23.);
            assert_eq!(theme::visuals::attachments().remove_stroke, 1.4);
            assert_eq!(theme::visuals::sidebar().action_stroke, 1.2);
            assert_eq!(theme::visuals::files(), standard.files);

            base.apply(None, cx);
            assert_eq!(theme::sidebar_machine_ink(dark), original);
            assert_eq!(theme::location_ink(&t), expected_location);
            assert_eq!(theme::visuals::attachments(), standard.attachments);
            assert_eq!(theme::visuals::sidebar(), standard.sidebar);
        }
        Appearance::default().apply(None, cx);
    });
}

#[gpui::test]
fn neutral_editor_has_its_own_metrics_and_restores_nested_window_reads(
    cx: &mut gpui::TestAppContext,
) {
    use po_theme::visuals::Visuals;
    cx.update(|cx| {
        let mut v = Visuals::for_mode(true);
        v.sidebar.tile_size = 40.;
        v.spacing.group = 21.;
        Appearance::default()
            .with_agent_stage(true)
            .with_visuals(v.into())
            .apply(None, cx);
        let base = theme::visuals::components();
        assert_eq!(base.sidebar_divider, 21.);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Neutral::scoped(|| {
                assert!(!cx.is_dark());
                assert_eq!(theme::visuals::sidebar().tile_size, 32.);
                Neutral::scoped(|| assert_eq!(theme::visuals::components().sidebar_divider, 14.));
                assert_eq!(theme::visuals::sidebar().tile_size, 32.);
                panic!("simulate an aborted paint");
            });
        }));
        assert!(panic.is_err());
        assert!(cx.is_dark());
        assert_eq!(theme::visuals::sidebar().tile_size, 40.);
        assert_eq!(theme::visuals::components(), base);
        Appearance::default().apply(None, cx);
    });
}
