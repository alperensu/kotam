use crate::{
    model::{self, Snapshot},
    storage::Config,
};
use std::{
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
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

pub fn fetch(config: &Config) -> anyhow::Result<Snapshot> {
    let job = Job::new()?;
    let start = Instant::now();
    let timeout = Duration::from_secs(90);
    let mut child = Command::new(&config.python)
        .arg("-I")
        .arg(&config.limit_py)
        .args(["--json", "--color", "never"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| anyhow::anyhow!("Veri kaynağı başlatılamadı"))?;
    let process = HANDLE(child.as_raw_handle());
    if unsafe { AssignProcessToJobObject(job.0, process) }.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("Veri kaynağı süreç grubuna atanamadı");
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
        anyhow::bail!("Veri kaynağı zaman aşımı veya süreç hatası");
    }
    if !child.wait()?.success() {
        anyhow::bail!("Veri kaynağı başarısız");
    }
    let bytes = rx
        .recv_timeout(timeout.saturating_sub(start.elapsed()))
        .map_err(|_| anyhow::anyhow!("Veri okuma zaman aşımı"))??;
    if bytes.len() > 4 * 1024 * 1024 {
        anyhow::bail!("Veri boyutu sınırı aşıldı");
    }
    let text =
        std::str::from_utf8(&bytes).map_err(|_| anyhow::anyhow!("Geçersiz veri kodlaması"))?;
    model::parse(text, chrono::Utc::now()).map_err(|_| anyhow::anyhow!("Geçersiz JSON verisi"))
}
