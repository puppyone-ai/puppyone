//! One mobile playback loop, whether the ticket came from a workspace
//! or a verified personal computer. All input belongs to one attempt.
use super::*;
use po_client::application::screen::{ScreenRecovery, ScreenRejection, ScreenSession};
use po_client::server_access::screen::stream::{TransportError, rfb, webrtc};

fn refused(inner: &Inner, run: u64, rejection: ScreenRejection) {
    let state = if let Some(peer) = &inner.personal {
        let mut choices = peer.displays.lock().unwrap();
        if !inner.current(run) || !peer.current(&inner.shared) {
            return;
        }
        *choices = rejection.alternatives.into_iter().map(|d| d.id).collect();
        if choices.is_empty() {
            personal::connection_failure(rejection.reason)
        } else {
            ScreenState::Failed {
                message: "This display is no longer available. Choose another display.".into(),
            }
        }
    } else {
        match rejection.reason {
            ScreenFailure::Asleep => ScreenState::Asleep,
            ScreenFailure::PlanRequired => ScreenState::PlanRequired,
            ScreenFailure::HoursExhausted => ScreenState::Failed {
                message: "No cloud computer hours left for this organization.".into(),
            },
            _ => ScreenState::Failed {
                message: "The screen couldn’t connect.".into(),
            },
        }
    };
    inner.set(run, state);
}

fn activate(
    inner: &Inner,
    run: u64,
    session: &ScreenSession,
) -> Option<async_channel::Receiver<ScreenCommand>> {
    let (tx, rx) = async_channel::bounded(256);
    let mut commands = inner.commands.lock().unwrap();
    if !inner.current(run) {
        return None;
    }
    if let Some(peer) = &inner.personal {
        if !peer.current(&inner.shared)
            || !matches!(session.transport, ConnectedScreen::WebRtc { .. })
        {
            return None;
        }
        let caps = session.capabilities.as_ref()?;
        let selected = session.selected_display.as_ref()?;
        let mut pinned = peer.display.lock().unwrap();
        if pinned.as_ref().is_some_and(|id| id != selected) {
            return None;
        }
        *pinned = Some(selected.clone());
        peer.allowed.store(caps.control, Ordering::Release);
        *peer.displays.lock().unwrap() = caps.displays.iter().map(|d| d.id.clone()).collect();
    } else {
        let _ = tx.try_send(ScreenCommand::Resize {
            width: DESKTOP.0,
            height: DESKTOP.1,
        });
    }
    *commands = Some(tx);
    Some(rx)
}

pub(super) async fn stream(
    inner: &Arc<Inner>,
    mut run: u64,
    mut target: ScreenTarget,
    cancel: Cancellation,
) {
    let mut recovery = ScreenRecovery::default();
    while inner.current(run) {
        if inner
            .personal
            .as_ref()
            .is_some_and(|peer| !peer.current(&inner.shared))
        {
            return inner.set(run, ScreenState::Unavailable);
        }
        inner.set(
            run,
            ScreenState::Opening {
                stage: String::new(),
            },
        );
        let connect = target.clone();
        let stop = cancel.clone();
        let video = inner.output.is_some() && recovery.prefer_webrtc();
        let session = match blocking(move || connect.connect_with_inventory(video, &stop)).await {
            Ok(session) => session,
            Err(error) => return refused(inner, run, error),
        };
        let Some(rx) = activate(inner, run, &session) else {
            return inner.set(run, ScreenState::Unavailable);
        };
        target.pin_display(&session);
        if inner.personal.is_some() {
            inner.events.changed();
        }
        let playback = async {
            match session.transport {
                ConnectedScreen::WebRtc {
                    signal,
                    ice_servers,
                    ..
                } => {
                    webrtc::run_session(
                        signal,
                        ice_servers,
                        rx,
                        || {},
                        video::Video(inner.clone(), run),
                    )
                    .await
                }
                ConnectedScreen::Vnc(socket) => {
                    rfb::run_session(socket, rx, || {}, Sink(inner.clone(), run)).await
                }
            }
        };
        let outcome = target.run_stream(&cancel, playback).await;
        let Some((next, presented)) = inner.retire(run) else {
            return;
        };
        run = next;
        if outcome == Err(TransportError::Auth) {
            return inner.set(run, ScreenState::Unavailable);
        }
        let Some(attempt) = recovery.after_loss(presented, session.cloud_plan) else {
            return inner.set(
                run,
                ScreenState::Failed {
                    message: "Screen disconnected. Reconnect to try again.".into(),
                },
            );
        };
        inner.set(
            run,
            ScreenState::Opening {
                stage: String::new(),
            },
        );
        if attempt > 0 {
            tokio::time::sleep(RECONNECT_DELAY).await;
        }
    }
}
