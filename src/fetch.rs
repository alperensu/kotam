use crate::providers::Error;
use std::{
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        System::{
            JobObjects::*,
            Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
        },
    },
    core::PCWSTR,
};

struct Job(HANDLE);
impl Job {
    fn new() -> anyhow::Result<Self> {
        unsafe {
            let job = Self(CreateJobObjectW(None, PCWSTR::null())?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )?;
            Ok(job)
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn run_command(
    program: &Path,
    args: &[&str],
    env: &[(&str, Option<&str>)],
    timeout: Duration,
) -> Result<String, Error> {
    let job = Job::new().map_err(|_| Error::Process)?;
    let start = Instant::now();
    let mut command = Command::new(program);
    command.args(args);
    for (key, value) in env {
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
    command.env("GH_PROMPT_DISABLED", "1");
    if let Some(home) = dirs::home_dir() {
        command.current_dir(home);
    }
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Process)?;
    let process = HANDLE(child.as_raw_handle());
    if unsafe { AssignProcessToJobObject(job.0, process) }.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::Process);
    }
    let stdout = child.stdout.take().expect("stdout pipe");
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let read = stdout.take(4 * 1024 * 1024 + 1).read_to_end(&mut out);
        let _ = tx.send(read.map(|_| out));
    });
    let remaining = timeout.saturating_sub(start.elapsed());
    if unsafe { WaitForSingleObject(process, remaining.as_millis() as u32) } != WAIT_OBJECT_0 {
        drop(job);
        let _ = child.wait();
        return Err(Error::Timeout);
    }
    if !child.wait().map_err(|_| Error::Process)?.success() {
        return Err(Error::Process);
    }
    let bytes = rx
        .recv_timeout(timeout.saturating_sub(start.elapsed()))
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Process)?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(Error::Invalid);
    }
    String::from_utf8(bytes).map_err(|_| Error::Invalid)
}
