use super::*;
use core::prelude::v1::test;

const STAGE: Rect = Rect {
    x: 260.,
    y: 40.,
    w: 1000.,
    h: 700.,
};

#[test]
fn closed_the_screen_is_a_little_smaller_transparent_and_centred_where_it_opens() {
    let open = Pose::at(Place::Stage, STAGE, 0.625);
    let away = Pose::at(Place::Away, STAGE, 0.625);
    assert_eq!(open.opacity, 1.);
    assert_eq!(away.opacity, 0.);
    assert!((away.rect.w - open.rect.w * AWAY_SCALE).abs() < 0.01);
    let centre = |r: Rect| (r.x + r.w / 2., r.y + r.h / 2.);
    let (a, o) = (centre(away.rect), centre(open.rect));
    assert!((a.0 - o.0).abs() < 0.01 && (a.1 - o.1).abs() < 0.01);
}

#[test]
fn a_change_moves_from_what_is_on_screen_and_settles_on_the_target() {
    let mut motion = ScreenMotion::default();
    let start = Instant::now();
    let away = Pose::at(Place::Away, STAGE, 0.625);
    let shown = motion.frame(Place::Away, away, true, start);
    assert_eq!(shown.pose, away);
    assert!(!shown.moving);

    let stage = Pose::at(Place::Stage, STAGE, 0.625);
    let first = motion.frame(Place::Stage, stage, true, start);
    assert_eq!(first.pose, away);
    assert!(first.moving && first.crosses);
    let mut at = start;
    let mut mid = first;
    for _ in 0..6 {
        at += Duration::from_millis(16);
        mid = motion.frame(Place::Stage, stage, true, at);
    }
    assert!(mid.pose.rect.w > away.rect.w && mid.pose.rect.w < stage.rect.w);
    assert!(mid.pose.opacity > 0. && mid.pose.opacity < 1.);

    let back = motion.frame(Place::Away, away, true, at);
    assert_eq!(back.pose, mid.pose);
    for _ in 0..40 {
        at += Duration::from_millis(16);
        motion.frame(Place::Away, away, true, at);
    }
    let settled = motion.frame(Place::Away, away, true, at);
    assert!(!settled.moving);
    assert_eq!(settled.pose, away);
}

#[test]
fn without_motion_the_screen_is_where_it_belongs() {
    let mut motion = ScreenMotion::default();
    let now = Instant::now();
    let away = Pose::at(Place::Away, STAGE, 0.625);
    motion.frame(Place::Away, away, false, now);
    let stage = Pose::at(Place::Stage, STAGE, 0.625);
    let shown = motion.frame(Place::Stage, stage, false, now);
    assert_eq!(shown.pose, stage);
    assert!(!shown.moving);
}

#[test]
fn the_main_area_shows_all_of_the_picture_centred() {
    let stage = Pose::at(Place::Stage, STAGE, 0.625);
    let whole = stage.picture(1200, 900).unwrap();
    assert_eq!(whole.h, stage.rect.h);
    assert!(whole.w < stage.rect.w);
    assert_eq!(whole.x, stage.rect.x + (stage.rect.w - whole.w) / 2.);
    assert!(contain(Rect::new(0., 0., 0., 10.), 4, 2).is_none());
}

#[test]
fn the_open_screen_keeps_its_shape_and_margin_whatever_the_window() {
    for stage in [
        STAGE,
        Rect::new(260., 40., 700., 900.),
        Rect::new(0., 40., 1800., 600.),
    ] {
        let screen = on_stage(stage, aspect(None));
        let bezel = bezel_rect(stage, screen);
        assert!((screen.h / screen.w - 0.75).abs() < 0.01, "{screen:?}");
        assert_eq!(bezel.x, stage.x);
        assert_eq!(bezel.y, stage.y);
        assert_eq!(bezel.w, stage.w);
        assert!(screen.x >= stage.x + STAGE_BEZEL - 0.5, "{screen:?}");
        assert!(
            (screen.y - (stage.y + STAGE_BEZEL)).abs() <= 0.5,
            "{screen:?}"
        );
        assert!(
            screen.right() <= stage.right() - STAGE_BEZEL + 0.5,
            "{screen:?}"
        );
        assert!(
            bezel.bottom() <= stage.bottom() - STAGE_BOTTOM_RESERVE + 0.5,
            "{bezel:?}"
        );
        let left = screen.x - stage.x;
        assert!((left - (stage.right() - screen.right())).abs() <= 1.);
        let bottom = stage.bottom() - bezel.bottom();
        assert!((left - STAGE_BEZEL).abs() <= 0.5 || (bottom - STAGE_BOTTOM_RESERVE).abs() <= 0.5);
    }
    assert_eq!(aspect(Some((1024, 768))), 0.75);
    assert_eq!(aspect(Some((1280, 800))), 0.625);
    assert!((aspect(Some((900, 1200))) - 1.3333).abs() < 0.001);
}
