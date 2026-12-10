use super::*;

struct Recording(&'static str);

impl RemoteByoDriver for Recording {
    fn run_turn(
        &self,
        request: RemoteByoTurnRequest,
        _open: OpenSocket,
        _stop: oneshot::Receiver<()>,
        on_update: Box<dyn Fn(RemoteByoUpdate)>,
    ) -> LocalBoxFuture<'static, ()> {
        let name = self.0;
        Box::pin(async move {
            on_update(RemoteByoUpdate::Completed {
                text: format!("{name}: {}", request.prompt),
                provider_session_id: None,
            });
        })
    }

    fn inspect(&self, _cli: CliAgentId, _open: OpenSocket) -> LocalBoxFuture<'static, AgentResult<RemoteByoInspection>> {
        Box::pin(async { Ok(RemoteByoInspection::default()) })
    }
}

/// The client cannot run a BYO turn until its program installs a driver;
/// the first driver installed is the one every caller gets.
#[test]
fn the_program_installs_the_driver_once_and_every_caller_gets_it() {
    assert!(driver().err().unwrap().message.contains("No Personal BYO driver"));
    install_driver(Box::new(Recording("first")));
    install_driver(Box::new(Recording("second")));

    let updates = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = updates.clone();
    let open: OpenSocket = Rc::new(|| Box::pin(async { Err(AgentError::new("no computer")) }));
    let (_stop, stop) = oneshot::channel();
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(driver().unwrap().run_turn(
        RemoteByoTurnRequest {
            cli: CliAgentId::Codex,
            prompt: "hi".into(),
            model: None,
            effort: None,
            provider_session_id: None,
        },
        open,
        stop,
        Box::new(move |update| seen.borrow_mut().push(update)),
    ));
    assert_eq!(
        *updates.borrow(),
        vec![RemoteByoUpdate::Completed {
            text: "first: hi".into(),
            provider_session_id: None
        }]
    );
}
