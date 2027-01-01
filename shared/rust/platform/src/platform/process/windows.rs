//! Windows process isolation (`CREATE_NEW_PROCESS_GROUP`, Job Objects with
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), subtree termination, and inheritable
//! bootstrap pipes.
use std::{
    io::Write,
    os::windows::{
        io::{FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
        },
        Security::SECURITY_ATTRIBUTES,
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Pipes::CreatePipe,
            Threading::{
                CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, DETACHED_PROCESS,
                OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE, TerminateProcess,
            },
        },
    },
    core::{BOOL, PCWSTR},
};

pub(super) struct JobHandle(HANDLE);

// SAFETY: Win32 job object handles can safely be owned and closed across threads.
unsafe impl Send for JobHandle {}
unsafe impl Sync for JobHandle {}

impl JobHandle {
    pub(super) fn terminate(&self) -> bool {
        // SAFETY: `self.0` is an owned job object handle; terminating it reaps
        // the direct child and all descendants assigned to the job.
        unsafe { TerminateJobObject(self.0, 1).is_ok() }
    }
}

impl Drop for JobHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an owned job object handle; closing it triggers
        // `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` for any surviving descendants.
        unsafe {
            let _ = TerminateJobObject(self.0, 1);
            let _ = CloseHandle(self.0);
        }
    }
}

fn new_job() -> windows::core::Result<JobHandle> {
    // SAFETY: the anonymous job is owned immediately, including on setup failure.
    unsafe {
        let job = JobHandle(CreateJobObjectW(None, PCWSTR::null())?);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )?;
        Ok(job)
    }
}

pub(super) fn attach_job(pid: u32) -> Option<JobHandle> {
    let job = new_job().ok()?;
    // SAFETY: the owned process handle is closed after the assignment attempt.
    unsafe {
        let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid).ok()?;
        let assigned = AssignProcessToJobObject(job.0, process);
        let _ = CloseHandle(process);
        assigned.ok()?;
    }
    Some(job)
}

/// A batch launcher can start another executable before spawn returns.
/// Keep its primary thread suspended until the job owns the whole tree.
pub(super) async fn spawn_probe(
    command: &mut tokio::process::Command,
) -> std::io::Result<(tokio::process::Child, JobHandle)> {
    let job = new_job().map_err(std::io::Error::other)?;
    command.creation_flags((CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW).0);
    let mut child = command.spawn()?;
    let start = || -> std::io::Result<()> {
        let handle = child
            .raw_handle()
            .ok_or_else(|| std::io::Error::other("Missing child handle"))?;
        let pid = child
            .id()
            .ok_or_else(|| std::io::Error::other("Missing child PID"))?;
        // SAFETY: both handles are borrowed from live owners. Never reopen a
        // potentially reused PID to assign a probe or clean it up.
        unsafe { AssignProcessToJobObject(job.0, HANDLE(handle)) }
            .map_err(std::io::Error::other)?;
        resume_probe(pid)
    };
    if let Err(error) = start() {
        // Assignment failure must not leave a suspended child or run it unowned.
        let _ = child.kill().await;
        return Err(error);
    }
    Ok((child, job))
}

fn resume_probe(pid: u32) -> std::io::Result<()> {
    use windows::Win32::System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        Threading::{
            GetProcessIdOfThread, OpenThread, ResumeThread, THREAD_QUERY_LIMITED_INFORMATION,
            THREAD_SUSPEND_RESUME,
        },
    };
    // Tokio exposes the process handle but not the primary thread handle.
    // SAFETY: the just-created child is suspended and its process handle is
    // held by the caller. Check the opened thread's owner again before resuming.
    unsafe {
        let snapshot =
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).map_err(std::io::Error::other)?;
        let _snapshot = OwnedHandle::from_raw_handle(snapshot.0);
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        Thread32First(snapshot, &mut entry).map_err(std::io::Error::other)?;
        while entry.th32OwnerProcessID != pid {
            Thread32Next(snapshot, &mut entry).map_err(std::io::Error::other)?;
        }
        let thread = OpenThread(
            THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
            false,
            entry.th32ThreadID,
        )
        .map_err(std::io::Error::other)?;
        let _thread = OwnedHandle::from_raw_handle(thread.0);
        if GetProcessIdOfThread(thread) != pid || ResumeThread(thread) != 1 {
            return Err(std::io::Error::other("Failed to resume isolated probe"));
        }
    }
    Ok(())
}

pub(super) struct BootstrapPipe {
    read: OwnedHandle,
    write: OwnedHandle,
}

impl BootstrapPipe {
    pub(super) fn deliver_async(self, payload: Vec<u8>) {
        drop(self.read);
        let write = self.write;
        std::thread::spawn(move || {
            let mut pipe = std::fs::File::from(write);
            let _ = pipe.write_all(&payload);
        });
    }
}

/// Creates an anonymous pipe with an inheritable read handle (communicated to
/// the child via `PUPPYONE_BOOTSTRAP_HANDLE`) and a non-inheritable write end.
pub(super) fn attach_bootstrap_pipe(
    command: &mut tokio::process::Command,
) -> std::io::Result<BootstrapPipe> {
    let mut read_raw = HANDLE::default();
    let mut write_raw = HANDLE::default();
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: BOOL(1),
    };
    // SAFETY: `CreatePipe` populates both output handles on success.
    unsafe { CreatePipe(&mut read_raw, &mut write_raw, Some(&sa), 0) }
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    // Ensure the parent's write handle is NOT inherited by the child so EOF
    // arrives cleanly when the parent closes it.
    let _ = unsafe { SetHandleInformation(write_raw, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    let handle_value = (read_raw.0 as usize).to_string();
    command.env(super::WINDOWS_BOOTSTRAP_HANDLE_ENV, handle_value);
    // SAFETY: both handles are freshly created and uniquely owned here.
    let read = unsafe { OwnedHandle::from_raw_handle(read_raw.0) };
    let write = unsafe { OwnedHandle::from_raw_handle(write_raw.0) };
    Ok(BootstrapPipe { read, write })
}

pub(super) fn isolate_std(command: &mut Command) {
    command.creation_flags((CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW).0);
}

pub(super) fn isolate_tokio(command: &mut tokio::process::Command) {
    command.creation_flags((CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW).0);
}

pub(super) fn hide_console_window(command: &mut tokio::process::Command) {
    command.creation_flags(CREATE_NO_WINDOW.0);
}

pub(super) fn hide_console_std(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW.0);
}

pub(super) fn detach_daemon_std(command: &mut Command) {
    command.creation_flags((CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | DETACHED_PROCESS).0);
}

pub(super) fn apply_tokio_args(
    command: &mut tokio::process::Command,
    args: &[String],
    verbatim: bool,
) {
    if verbatim {
        for arg in args {
            command.raw_arg(arg);
        }
    } else {
        command.args(args);
    }
}

pub(super) fn terminate_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

pub(super) fn is_alive(pid: u32) -> bool {
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    /// `STILL_ACTIVE`.
    const RUNNING: u32 = 259;
    // SAFETY: opens the process for a status query and closes the handle.
    unsafe {
        let handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(handle) => handle,
            // A process this user may not query still exists.
            Err(error) => return error.code() == windows::Win32::Foundation::E_ACCESSDENIED,
        };
        let mut code = 0u32;
        let running = GetExitCodeProcess(handle, &mut code).is_ok() && code == RUNNING;
        let _ = CloseHandle(handle);
        running
    }
}

pub(super) fn terminate_pid(pid: u32, _grouped: bool, _force: bool) -> bool {
    // SAFETY: opens the process with terminate right and closes the handle.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(handle, 1).is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

fn is_console_helper_exe(exe_utf16: &[u16]) -> bool {
    let len = exe_utf16
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(exe_utf16.len());
    let name = String::from_utf16_lossy(&exe_utf16[..len]);
    name.eq_ignore_ascii_case("conhost.exe") || name.eq_ignore_ascii_case("openconsole.exe")
}

/// Returns a non-helper child PID of `shell_pid` when an interactive command is
/// running under the ConPTY shell, or `shell_pid` when only the shell itself is
/// active (matching Unix `tcgetpgrp` semantics for close-confirmation).
pub(super) fn foreground_child_pid(shell_pid: u32) -> i32 {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    if shell_pid == 0 {
        return 0;
    }
    // SAFETY: standard ToolHelp process snapshot; handle is closed before returning.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return shell_pid as i32;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut child_pid = None;
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                if entry.th32ParentProcessID == shell_pid
                    && entry.th32ProcessID != shell_pid
                    && !is_console_helper_exe(&entry.szExeFile)
                {
                    child_pid = Some(entry.th32ProcessID);
                    break;
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        child_pid.unwrap_or(shell_pid) as i32
    }
}

/// Best-effort subtree termination for a ConPTY shell whose descendants are not
/// already bound to a dedicated Job Object.
pub(super) fn terminate_descendants(root_pid: u32) {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    if root_pid == 0 {
        return;
    }
    let mut edges: Vec<(u32, u32)> = Vec::new();
    // SAFETY: standard ToolHelp snapshot; closed immediately after collection.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                if !is_console_helper_exe(&entry.szExeFile) {
                    edges.push((entry.th32ParentProcessID, entry.th32ProcessID));
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    let mut stack = vec![root_pid];
    let mut descendants = Vec::new();
    while let Some(parent) = stack.pop() {
        for &(ppid, pid) in &edges {
            if ppid == parent && pid != root_pid && !descendants.contains(&pid) {
                descendants.push(pid);
                stack.push(pid);
            }
        }
    }
    for pid in descendants.into_iter().rev() {
        let _ = terminate_pid(pid, false, true);
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/process/windows.rs"]
mod integration_tests;

pub(super) fn unprivileged_user() -> bool {
    use ::windows::Win32::{
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: the token belongs to this process, the buffer has the exact
    // queried type and size, and the owned handle is closed once.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(std::ptr::addr_of_mut!(elevation).cast()),
            size,
            &mut length,
        );
        let _ = CloseHandle(token);
        ok.is_ok() && length == size && elevation.TokenIsElevated == 0
    }
}
