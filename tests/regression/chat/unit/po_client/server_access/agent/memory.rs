use super::*;
use crate::agent::contract::session_port::{AttachmentKind, SessionPortErrorCode};
use std::sync::atomic::{AtomicUsize, Ordering};

struct EchoBackend {
    calls: AtomicUsize,
}

impl MemoryBackend for EchoBackend {
    fn execute_turn(&self, payload: MemoryTurnPayload) -> Result<String, SessionPortError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(format!(
            "echo:{} (mentions={}, attachments={})",
            payload.prompt,
            payload.workspace_mentions.len(),
            payload.inline_attachments.len()
        ))
    }
    fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
        Ok(())
    }
}

#[test]
fn memory_port_submits_text_mentions_and_images_idempotently() {
    let backend = Arc::new(EchoBackend {
        calls: AtomicUsize::new(0),
    });
    let caps = MachineCapabilities::local(vec![], true, false);
    let port = MemorySessionPort::new(caps, backend.clone());

    let turn = SubmitTurn {
        request_id: "req-local-1".into(),
        parts: vec![
            InputPart::Text {
                text: "Review".into(),
            },
            InputPart::WorkspaceMention {
                relative_path: "src/lib.rs".into(),
                display_name: Some("lib.rs".into()),
            },
            InputPart::Attachment(InlineAttachment {
                kind: AttachmentKind::Image,
                name: "ui.png".into(),
                mime_type: "image/png".into(),
                data_base64: "iVBORw0KGgo=".into(),
            }),
        ],
        ..Default::default()
    };

    let first = port.submit(turn.clone()).expect("first submit");
    let second = port.submit(turn).expect("idempotent retry");
    assert_eq!(first.id, second.id);
    assert_eq!(backend.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        first.assistant_text,
        "echo:Review @src/lib.rs (mentions=1, attachments=1)"
    );

    let events = port.poll_events(&first.id, 0).expect("events");
    assert_eq!(events.len(), 2);
    assert_eq!(port.poll_events(&first.id, 1).unwrap().len(), 1);

    let err = port
        .control(&first.id, SessionControlAction::Takeover)
        .unwrap_err();
    assert_eq!(err.code, SessionPortErrorCode::Unsupported);
}

#[test]
fn memory_port_streams_incremental_deltas_and_supports_mid_stream_stop() {
    use crate::agent::contract::session_port::apply_run_event;
    use std::sync::atomic::AtomicBool;

    struct StreamingLocalBackend {
        gate: Arc<(Mutex<usize>, Condvar)>,
        stopped: Arc<AtomicBool>,
    }

    impl MemoryBackend for StreamingLocalBackend {
        fn execute_turn(&self, _: MemoryTurnPayload) -> Result<String, SessionPortError> {
            unreachable!("uses start_turn")
        }

        fn start_turn(
            &self,
            _run_id: &str,
            payload: MemoryTurnPayload,
            sink: MemoryRunSink,
        ) -> Result<MemoryExecutionMode, SessionPortError> {
            let gate = self.gate.clone();
            let stopped = self.stopped.clone();
            std::thread::spawn(move || {
                if payload.prompt.contains("stop-me") {
                    sink.emit(RunEventKind::TextDelta {
                        delta: "Working...".into(),
                    });
                    while !stopped.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    sink.emit(RunEventKind::TextDelta {
                        delta: "STALE".into(),
                    });
                    sink.finish(DurableRunState::Succeeded, None);
                    return;
                }
                let wait = |target: usize| {
                    let (lock, cvar) = &*gate;
                    let mut g = lock.lock().unwrap();
                    while *g < target {
                        g = cvar.wait(g).unwrap();
                    }
                };
                wait(1);
                sink.emit(RunEventKind::TextDelta {
                    delta: "Local ".into(),
                });
                wait(2);
                sink.emit(RunEventKind::TextDelta {
                    delta: "stream!".into(),
                });
                sink.finish(DurableRunState::Succeeded, None);
            });
            Ok(MemoryExecutionMode::Streaming)
        }

        fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    let gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    let stopped = Arc::new(AtomicBool::new(false));
    let backend = Arc::new(StreamingLocalBackend {
        gate: gate.clone(),
        stopped,
    });
    let port = Arc::new(MemorySessionPort::new(
        MachineCapabilities::local(vec![], true, false),
        backend,
    ));

    let mut replica = port
        .submit(SubmitTurn {
            request_id: "req-local-stream-1".into(),
            parts: vec![InputPart::Text {
                text: "Stream locally".into(),
            }],
            ..Default::default()
        })
        .expect("non-blocking submit");
    assert_eq!(replica.state, DurableRunState::Running);
    assert_eq!(replica.sequence, 0);

    let port1 = port.clone();
    let rid1 = replica.id.clone();
    let waiter1 = std::thread::spawn(move || port1.poll_events(&rid1, 0));
    std::thread::sleep(Duration::from_millis(20));
    {
        let (lock, cvar) = &*gate;
        *lock.lock().unwrap() = 1;
        cvar.notify_all();
    }
    let batch1 = waiter1.join().unwrap().expect("batch 1");
    for ev in &batch1 {
        apply_run_event(&mut replica, ev);
    }
    assert_eq!(replica.assistant_text, "Local ");
    assert_eq!(replica.state, DurableRunState::Running);

    {
        let (lock, cvar) = &*gate;
        *lock.lock().unwrap() = 2;
        cvar.notify_all();
    }
    while !replica.state.is_terminal() {
        let batch = port
            .poll_events(&replica.id, replica.sequence)
            .expect("tail poll");
        for ev in &batch {
            apply_run_event(&mut replica, ev);
        }
    }
    assert_eq!(replica.assistant_text, "Local stream!");
    assert_eq!(replica.state, DurableRunState::Succeeded);

    // Mid-stream Stop transitions immediately and ignores late worker writes.
    let run2 = port
        .submit(SubmitTurn {
            request_id: "req-local-stop-1".into(),
            parts: vec![InputPart::Text {
                text: "stop-me".into(),
            }],
            ..Default::default()
        })
        .expect("submit interruptible");
    let first = port.poll_events(&run2.id, 0).expect("initial delta");
    let cursor = first.last().unwrap().seq;
    let stopped_run = port
        .control(&run2.id, SessionControlAction::Stop)
        .expect("stop");
    assert_eq!(stopped_run.state, DurableRunState::Stopped);
    let tail = port.poll_events(&run2.id, cursor).expect("terminal event");
    assert!(matches!(
        tail.last().map(|e| &e.kind),
        Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Stopped
    ));
    std::thread::sleep(Duration::from_millis(30));
    let runs = port.get_runs(&run2.session_id).expect("get_runs");
    assert!(!runs[0].assistant_text.contains("STALE"));
}
