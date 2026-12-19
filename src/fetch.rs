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
            Diagnostics::ToolHelp::*,
            JobObjects::*,
            Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread,
                THREAD_SUSPEND_RESUME, WaitForSingleObject,
            },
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

fn resume_primary(pid: u32) -> Result<(), Error> {
    unsafe {
        let snapshot =
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).map_err(|_| Error::Process)?;
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut valid = Thread32First(snapshot, &mut entry).is_ok();
        let mut thread = None;
        while valid {
            if entry.th32OwnerProcessID == pid {
                thread = Some(entry.th32ThreadID);
                break;
            }
            entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            valid = Thread32Next(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        let handle = OpenThread(THREAD_SUSPEND_RESUME, false, thread.ok_or(Error::Process)?)
            .map_err(|_| Error::Process)?;
        let result = ResumeThread(handle);
        let _ = CloseHandle(handle);
        if result != 1 {
            return Err(Error::Process);
        }
        Ok(())
    }
}

pub fn run_command(
    program: &Path,
    args: &[&str],
    env: &[(&std::ffi::OsStr, Option<&str>)],
    timeout: Duration,
    allow_nonzero: bool,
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
        .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Process)?;
    let process = HANDLE(child.as_raw_handle());
    if unsafe { AssignProcessToJobObject(job.0, process) }.is_err()
        || resume_primary(child.id()).is_err()
    {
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
    let bytes = match rx.recv_timeout(timeout.saturating_sub(start.elapsed())) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return Err(Error::Process),
        Err(_) => return Err(Error::Timeout),
    };
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(Error::OutputTooLarge);
    }
    let remaining = timeout.saturating_sub(start.elapsed());
    if unsafe {
        WaitForSingleObject(
            process,
            remaining.as_millis().min(u32::MAX as u128 - 1) as u32,
        )
    } != WAIT_OBJECT_0
    {
        return Err(Error::Timeout);
    }
    if !child.wait().map_err(|_| Error::Process)?.success() && !allow_nonzero {
        return Err(Error::Process);
    }
    String::from_utf8(bytes).map_err(|_| Error::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn environment_variables_can_be_removed_for_the_child() {
        let program = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let run = |env: &[(&std::ffi::OsStr, Option<&str>)]| {
            run_command(
                &program,
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[Console]::Write($env:OS)",
                ],
                env,
                Duration::from_secs(15),
                false,
            )
            .unwrap()
        };
        assert_eq!(run(&[]), "Windows_NT");
        assert_eq!(run(&[("OS".as_ref(), None)]), "");
    }
    #[test]
    fn suspended_command_output_limits_and_exit_status() {
        let program = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let timeout = Duration::from_secs(15);
        let run = |script, allow_nonzero| {
            run_command(
                &program,
                &["-NoProfile", "-NonInteractive", "-Command", script],
                &[],
                timeout,
                allow_nonzero,
            )
        };
        assert_eq!(run("Write-Output 7", false).unwrap().trim(), "7");
        assert_eq!(run("Write-Output 7; exit 9", false), Err(Error::Process));
        assert_eq!(run("Write-Output 7; exit 9", true).unwrap().trim(), "7");
        assert_eq!(
            run("[Console]::Write(('x' * 4194305))", false),
            Err(Error::OutputTooLarge)
        );
        assert_eq!(
            run_command(
                &program,
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Start-Sleep -Seconds 3"
                ],
                &[],
                Duration::from_millis(200),
                false,
            ),
            Err(Error::Timeout)
        );
    }
}
