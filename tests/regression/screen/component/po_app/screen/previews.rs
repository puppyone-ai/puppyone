use super::super::{
    PreferencesStore, ScreenCommand, StreamPhase, component_tests::install_screen_account, motion,
};
use super::{Cancellation, FramePayload, MachineScreen, Preview, Rect};
use gpui::{AppContext, Task, TestAppContext, point, px};
use po_client::application::screen::{DisplayInfo, ScreenCapabilities};
use po_client::server_access::screen::stream::ScreenFrame;

fn picture() -> FramePayload {
    FramePayload::Cpu(ScreenFrame {
        width: 2,
        height: 1,
        bgra: vec![0, 0, 0, 255, 0, 0, 0, 255],
    })
}

fn attach(s: &mut MachineScreen, parent: &Cancellation) -> Cancellation {
    let stop = parent.child();
    s.previews.enabled = true;
    s.previews.views.push(Preview {
        display: "external".into(),
        number: 2,
        stop: stop.clone(),
        surface: None,
        ended: false,
        _task: Task::ready(()),
    });
    stop
}

#[gpui::test]
async fn display_previews_are_opt_in_scoped_to_the_primary_and_outside_input(
    cx: &mut TestAppContext,
) {
    let (_, binding) = install_screen_account(cx).await;
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        MachineScreen::new(preferences, window, cx)
    });
    let entity = view.clone();
    view.update_in(cx, |s, window, cx| {
        s.bind_personal_account(Some(("test".into(), binding)), cx);
        let primary = Cancellation::default();
        s.shown = true;
        s.stream_cancel = Some(primary.clone());
        s.phase = StreamPhase::Connecting;
        s.display_id = Some("internal".into());
        s.capabilities = Some(ScreenCapabilities {
            control: true,
            displays: ["internal", "external"]
                .map(|id| DisplayInfo { id: id.into() })
                .to_vec(),
        });
        let (tx, rx) = async_channel::bounded(8);
        s.command_tx = Some(tx);
        s.present_payload(picture(), cx);
        let generation = s.generation;
        let stage = Rect::new(120., 60., 1000., 600.);
        assert_eq!(s.primary_stage(stage), stage);
        // Two reported displays do not imply a grant to view both.
        s.toggle_previews(cx);
        assert!(!s.previews.enabled);
        assert!(s.preview_strip(&entity, stage, cx).is_none());

        let child = attach(s, &primary);
        let main = s.primary_stage(stage);
        assert_eq!(main.bottom(), stage.bottom());
        assert!(main.y > stage.y && main.h < stage.h);
        s.preview_frame(generation.wrapping_sub(1), 0, Some(picture()), cx);
        assert!(s.previews.views[0].surface.is_none());
        s.preview_frame(generation, 0, Some(picture()), cx);
        assert!(s.previews.views[0].surface.is_some());
        assert!(s.preview_strip(&entity, stage, cx).is_some());
        assert!(rx.try_recv().is_err());
        let bounds = motion::on_stage(main, motion::aspect(s.frame_dims()));
        s.live_display_rect.set(Some(bounds));
        assert!(s.pointer_at(point(px(600.), px(98.))).is_none());
        assert!(
            s.pointer_at(point(px(bounds.x + 20.), px(bounds.y + 20.)))
                .is_some()
        );
        s.preview_frame(generation, 0, None, cx);
        assert!(s.previews.views[0].surface.is_none());
        s.preview_frame(generation, 0, Some(picture()), cx);
        assert!(s.previews.views[0].surface.is_none());
        assert!(s.live(cx));
        s.toggle_previews(cx);
        assert!(child.is_cancelled() && s.previews.views.is_empty());
        assert!(!primary.is_cancelled());
        assert_eq!(s.primary_stage(stage), stage);

        let child = attach(s, &primary);
        s.take_control(window, cx);
        assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(true))));
        s.select_display("unknown", cx);
        assert!(s.interactive && !primary.is_cancelled());
        // No assigned machine exists for this fixture, so the next display
        // never connects. Even then the prior picture and input must retire.
        s.select_display("external", cx);
        assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(false))));
        assert_eq!(s.display_id.as_deref(), Some("external"));
        assert!(child.is_cancelled() && primary.is_cancelled());
        assert!(s.previews.views.is_empty() && s.previews.targets.is_empty());
        assert!(s.surface.is_none() && s.seen.is_empty() && !s.interactive);
        assert_eq!(s.live_display_rect.get(), None);
        s.close(cx);
        assert!(!s.previews.enabled);
    });
}
