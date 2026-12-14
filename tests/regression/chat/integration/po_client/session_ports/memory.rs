use super::{
    MemoryBackend, MemoryExecutionMode, MemoryRunSink, MemorySessionPort, MemoryTurnPayload,
};
use crate::agent::contract::session_port::conformance::{Fixture, check_port};
use crate::agent::contract::session_port::{DurableRunState, MachineCapabilities};
use crate::agent::contract::session_port::{RunEventKind, SessionPortError};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Answers at once, or keeps working on "endless" until stopped.
#[derive(Default)]
struct Agent {
    stopped: Arc<AtomicBool>,
}

impl MemoryBackend for Agent {
    fn execute_turn(&self, payload: MemoryTurnPayload) -> Result<String, SessionPortError> {
        Ok(format!("answer to {}", payload.prompt))
    }

    fn start_turn(
        &self,
        _run_id: &str,
        payload: MemoryTurnPayload,
        sink: MemoryRunSink,
    ) -> Result<MemoryExecutionMode, SessionPortError> {
        if payload.prompt != "endless" {
            sink.emit(RunEventKind::TextDelta {
                delta: format!("answer to {}", payload.prompt),
            });
            sink.finish(DurableRunState::Succeeded, None);
            return Ok(MemoryExecutionMode::Completed);
        }
        let stopped = self.stopped.clone();
        std::thread::spawn(move || {
            sink.emit(RunEventKind::TextDelta {
                delta: "working".into(),
            });
            while !stopped.load(Ordering::SeqCst) && !sink.is_terminal() {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Ok(MemoryExecutionMode::Streaming)
    }

    fn stop_run(&self, _run_id: &str) -> Result<(), SessionPortError> {
        self.stopped.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn the_memory_port_passes_the_conformance_suite() {
    check_port(&Fixture {
        name: "memory",
        make: Box::new(|| {
            Arc::new(MemorySessionPort::new(
                MachineCapabilities::local(vec![], true, false),
                Arc::new(Agent::default()),
            ))
        }),
        quick_prompt: "hello",
        endless_prompt: "endless",
    });
}
