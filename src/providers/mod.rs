mod agy;
mod claude;
mod codex;
mod copilot;
mod custom;
mod meshy;

use crate::model::{Pool, Time, Window};
use crate::storage::Config;
use serde_json::Value;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Read,
    Invalid,
    Process,
    Timeout,
    Network,
    Http(u16),
    Login,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(status) => write!(f, "HTTP {status}"),
            Self::Read => f.write_str("could not read cache"),
            Self::Invalid => f.write_str("invalid data"),
            Self::Process => f.write_str("command failed"),
            Self::Timeout => f.write_str("request timed out"),
            Self::Network => f.write_str("network unavailable"),
            Self::Login => f.write_str("open Claude Code to renew session"),
        }
    }
}

pub trait Io: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<Value, Error>;
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        env: &[(&str, Option<&str>)],
        timeout: Duration,
    ) -> Result<String, Error>;
}
pub struct NativeIo;
impl Io for NativeIo {
    fn get(&self, url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<Value, Error> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .proxy(None)
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build()
            .into();
        let mut req = agent.get(url);
        for (key, value) in headers {
            req = req.header(*key, *value);
        }
        let mut response = req.call().map_err(|_| Error::Network)?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(Error::Http(status));
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()
            .map_err(|_| Error::Invalid)?;
        serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)
    }
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        env: &[(&str, Option<&str>)],
        timeout: Duration,
    ) -> Result<String, Error> {
        crate::fetch::run_command(program, args, env, timeout)
    }
}

pub trait Provider: Send {
    fn key(&self) -> &str;
    fn detect(&self) -> bool;
    fn interval(&self) -> Duration;
    fn read(&mut self, io: &dyn Io, now: Time) -> Vec<Pool>;
}

pub fn unknown(key: &str, warning: impl ToString) -> Pool {
    Pool {
        key: key.into(),
        warnings: vec![warning.to_string()],
        ..Default::default()
    }
}
fn read_json(path: &Path) -> Result<Value, Error> {
    serde_json::from_reader(std::io::BufReader::new(
        std::fs::File::open(path).map_err(|_| Error::Read)?,
    ))
    .map_err(|_| Error::Invalid)
}
fn percent(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| (0.0..=100.0).contains(n))
}
fn iso(value: &Value) -> Option<Time> {
    value.as_str()?.parse().ok()
}
fn epoch(value: f64) -> Option<Time> {
    chrono::DateTime::from_timestamp_millis((value * 1000.0) as i64)
}
fn plan(value: &Value) -> String {
    match value.as_str().unwrap_or_default() {
        "max" => "Max".into(),
        "plus" => "Plus".into(),
        "pro" => "Pro".into(),
        value => value.into(),
    }
}
fn measured_age(pool: &mut Pool, stamp: Option<Time>, now: Time) {
    pool.observed = stamp;
    pool.age = stamp.map(|t| (now - t).num_seconds() as f64 / 60.0);
    if pool.age.is_none_or(|a| !(0.0..=45.0).contains(&a)) {
        pool.warnings.push("timestamp stale/invalid".into());
        for window in &mut pool.windows {
            window.unknown = true;
        }
    }
}
fn window(name: String, used: Option<f64>, reset: Option<Time>) -> Window {
    Window {
        name,
        used,
        reset,
        unknown: used.is_none(),
        ..Default::default()
    }
}
fn reject_all_zero(pool: &mut Pool) {
    if pool.windows.iter().all(|w| w.used == Some(0.0)) {
        for w in &mut pool.windows {
            w.unknown = true;
        }
    }
}
fn full_program(name: &str, paths: Option<OsString>) -> Option<PathBuf> {
    let path = Path::new(name);
    let candidates = if path.is_absolute() {
        vec![path.to_path_buf()]
    } else if path.components().count() == 1 {
        std::env::split_paths(&paths?)
            .filter(|p| p.is_absolute())
            .map(|p| p.join(path))
            .collect()
    } else {
        return None;
    };
    candidates.into_iter().find_map(|p| {
        let p = if p.extension().is_none() {
            p.with_extension("exe")
        } else {
            p
        };
        (p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && p.is_file()).then_some(p)
    })
}

pub fn sources(config: &Config) -> Vec<Box<dyn Provider>> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("C:/"));
    let codex_home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    let mut sources: Vec<Box<dyn Provider>> = vec![
        Box::new(claude::Claude::new(&home)),
        Box::new(codex::Codex {
            sessions: codex_home.join("sessions"),
            snapshots: dirs::config_dir()
                .unwrap_or_default()
                .join("CodexBar/codex-accounts/snapshots.json"),
            account: config.codex_hesap.clone(),
        }),
        Box::new(agy::Agy {
            local: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            paths: std::env::var_os("PATH"),
        }),
        Box::new(copilot::Copilot {
            paths: std::env::var_os("PATH"),
            user: config.copilot_gh_kullanici.clone(),
        }),
        Box::new(meshy::Meshy {
            cache: home.join(".claude.json"),
            key: std::env::var("MESHY_API_KEY").ok(),
            monthly: config.meshy_aylik_kredi,
        }),
    ];
    sources.extend(
        config
            .ozel
            .iter()
            .filter(|c| !c.ad.trim().is_empty() && c.ad != "kotam")
            .map(|c| {
                Box::new(custom::Custom {
                    config: c.clone(),
                    paths: std::env::var_os("PATH"),
                }) as Box<dyn Provider>
            }),
    );
    sources
}

#[cfg(test)]
mod fixtures {
    use super::*;
    use std::{collections::VecDeque, sync::Mutex};

    pub enum Reply {
        Http {
            url: &'static str,
            result: Result<Value, Error>,
        },
        Command {
            args: &'static [&'static str],
            token: Option<&'static str>,
            result: Result<String, Error>,
        },
    }
    pub struct Fake(Mutex<VecDeque<Reply>>);
    impl Fake {
        pub fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
            Self(Mutex::new(replies.into_iter().collect()))
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                assert!(self.0.lock().unwrap().is_empty());
            }
        }
    }
    impl Io for Fake {
        fn get(&self, url: &str, headers: &[(&str, &str)], _: Duration) -> Result<Value, Error> {
            let Reply::Http {
                url: expected,
                result,
            } = self.0.lock().unwrap().pop_front().unwrap()
            else {
                panic!("unexpected HTTP call")
            };
            assert_eq!(url, expected);
            assert!(headers.contains(&("Authorization", "Bearer test-token")));
            result
        }
        fn run(
            &self,
            program: &Path,
            args: &[&str],
            env: &[(&str, Option<&str>)],
            _: Duration,
        ) -> Result<String, Error> {
            let Reply::Command {
                args: expected,
                token,
                result,
            } = self.0.lock().unwrap().pop_front().unwrap()
            else {
                panic!("unexpected process call")
            };
            assert!(program.is_absolute());
            assert_eq!(args, expected);
            assert_eq!(
                env.iter()
                    .find(|(k, _)| *k == "GH_TOKEN")
                    .and_then(|(_, v)| *v),
                token
            );
            result
        }
    }
    pub fn programs(label: &str, names: &[&str]) -> PathBuf {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("provider-fixtures-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for name in names {
            std::fs::write(root.join(name), b"fake executable, never run").unwrap();
        }
        root
    }
    #[test]
    fn path_detection_and_error_display() {
        let root = programs("path", &["fake.exe"]);
        assert!(full_program("fake", Some(root.as_os_str().into())).is_some());
        assert!(full_program("fake", Some(".".into())).is_none());
        assert!(full_program("absent", Some(root.as_os_str().into())).is_none());
        for e in [
            Error::Read,
            Error::Invalid,
            Error::Process,
            Error::Timeout,
            Error::Network,
            Error::Http(429),
            Error::Login,
        ] {
            assert!(!e.to_string().contains("test-token"));
            assert!(!format!("{e:?}").contains("test-token"));
        }
        assert_eq!(
            read_json(Path::new("tests/ornekler/malformed.json")),
            Err(Error::Invalid)
        );
    }
}
