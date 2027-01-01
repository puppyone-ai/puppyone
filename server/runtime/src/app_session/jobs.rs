//! Short-lived background jobs, scoped to a verified caller and target profile.
//! Never persisted across Server restarts. No user output is retained.
use super::*;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use tokio::sync::oneshot;

struct Job {
    app: String,
    owner: (String, String),
    cancel: Option<oneshot::Sender<()>>,
    status: String,
    exit_code: Option<u32>,
}
static JOBS: LazyLock<Mutex<HashMap<String, Job>>> = LazyLock::new(Mutex::default);

pub(super) fn control(scope: Option<String>, caller: &str, req: Request) -> Reply {
    let owner = (scope.ok_or(Error::PermissionDenied)?, caller.to_owned());
    let run_id = req.id.ok_or(Error::InvalidRequest)?;
    let mut jobs = JOBS.lock().map_err(|_| Error::Unavailable)?;
    let job = jobs
        .get_mut(&run_id)
        .filter(|j| j.owner == owner)
        .ok_or(Error::PermissionDenied)?;
    if req.action == Action::Cancel
        && let Some(stop) = job.cancel.take()
    {
        let _ = stop.send(());
        job.status = "cancelling".into();
    }
    Ok(Response::Job {
        run_id,
        id: job.app.clone(),
        status: job.status.clone(),
        exit_code: job.exit_code,
    })
}

pub(super) fn start(
    scope: Option<String>,
    caller: String,
    req: Invocation,
    prepared: Prepared,
    budget: Duration,
    slot: tokio::sync::SemaphorePermit<'static>,
) -> Result<String, Error> {
    let owner = (scope.ok_or(Error::PermissionDenied)?, caller);
    let run_id = format!("run-{}", uuid::Uuid::new_v4());
    let (tx, rx) = oneshot::channel();
    {
        let mut jobs = JOBS.lock().map_err(|_| Error::Unavailable)?;
        if jobs.len() >= 128 {
            return Err(Error::Busy);
        }
        jobs.insert(
            run_id.clone(),
            Job {
                owner,
                app: req.id.clone(),
                cancel: Some(tx),
                status: "running".into(),
                exit_code: None,
            },
        );
    }
    let key = run_id.clone();
    tokio::spawn(async move {
        let Prepared {
            entry,
            cwd,
            current,
        } = prepared;
        let revoked = async {
            loop {
                if !current() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        };
        // Keep stdin disconnected. A pending reader represents the lifetime
        // of the job instead of the lifetime of the connection that started it.
        let (_peer, mut pending) = tokio::io::duplex(1);
        let mut sink = tokio::io::sink();
        let (state, exit) = tokio::select! {
            biased;
            _=rx=>("cancelled",None),
            _=revoked=>("revoked",None),
            _=tokio::time::sleep(budget)=>("timeout",None),
            res=execute(&mut pending,&mut sink,entry,cwd,req)=>match res{
                Ok(n)=>("exited",Some(n)),Err(e)=>(e.code(),None)
            }
        };
        drop(slot);
        if let Ok(mut jobs) = JOBS.lock()
            && let Some(job) = jobs.get_mut(&key)
        {
            job.status = state.into();
            job.cancel = None;
            job.exit_code = exit;
            po_platform::diagnosticln!(
                "Apps job finished time={} caller={} id={} status={} exit={:?}",
                now(),
                job.owner.1,
                job.app,
                state,
                exit
            );
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
        if let Ok(mut jobs) = JOBS.lock() {
            jobs.remove(&key);
        }
    });
    Ok(run_id)
}
