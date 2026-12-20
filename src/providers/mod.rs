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
    RateLimited(Option<u64>),
    OutputTooLarge,
    Login,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(status) => write!(f, "HTTP {status}"),
            Self::RateLimited(_) => f.write_str("HTTP 429"),
            Self::OutputTooLarge => f.write_str("command output too large"),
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
    fn run_agy(&self, program: &Path, args: &[&str], timeout: Duration) -> Result<String, Error> {
        let names = secret_env_names();
        let env: Vec<_> = names.iter().map(|n| (n.as_os_str(), None)).collect();
        self.run(program, args, &env, timeout)
    }
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        env: &[(&std::ffi::OsStr, Option<&str>)],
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
        if status == 429 {
            return Err(Error::RateLimited(
                response
                    .headers()
                    .get("Retry-After")
                    .and_then(|h| h.to_str().ok())
                    .and_then(|s| s.parse().ok()),
            ));
        }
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
    fn run_agy(&self, program: &Path, args: &[&str], timeout: Duration) -> Result<String, Error> {
        let names = secret_env_names();
        let env: Vec<_> = names.iter().map(|n| (n.as_os_str(), None)).collect();
        crate::fetch::run_command(program, args, &env, timeout, true)
    }
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        env: &[(&std::ffi::OsStr, Option<&str>)],
        timeout: Duration,
    ) -> Result<String, Error> {
        crate::fetch::run_command(program, args, env, timeout, false)
    }
}

// Environment variables that must not reach custom commands or `agy`.
fn is_secret_env(name: &std::ffi::OsStr) -> bool {
    // Match ASCII names/suffixes even when an environment name contains unpaired UTF-16.
    let name = name.to_ascii_uppercase();
    ["TOKEN", "API_KEY", "SECRET"].iter().any(|n| name == *n)
        || [
            "_TOKEN",
            "_API_KEY",
            "_SECRET",
            "_ACCESS_KEY",
            "_PRIVATE_KEY",
        ]
        .iter()
        .any(|suffix| name.as_encoded_bytes().ends_with(suffix.as_bytes()))
}
pub fn secret_env_names() -> Vec<OsString> {
    secret_names(std::env::vars_os().map(|(name, _)| name))
}
fn secret_names(names: impl Iterator<Item = OsString>) -> Vec<OsString> {
    names.filter(|name| is_secret_env(name)).collect()
}
pub fn bounded_name(name: &str) -> String {
    crate::i18n::display_safe(name, 80)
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
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, Error> {
    use std::io::Read;
    const LIMIT: u64 = 32 * 1024 * 1024;
    let file = std::fs::File::open(path).map_err(|_| Error::Read)?;
    if file.metadata().map_err(|_| Error::Read)?.len() > LIMIT {
        return Err(Error::Invalid);
    }
    let mut reader = std::io::BufReader::new(file.take(LIMIT + 1));
    let result = serde_json::from_reader(&mut reader).map_err(|_| Error::Invalid)?;
    if reader.get_ref().limit() == 0 {
        return Err(Error::Invalid);
    }
    Ok(result)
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
pub(crate) fn reject_all_zero(pool: &mut Pool) {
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

pub const CUSTOM_LIMIT: usize = 20;
pub fn limit_custom_pools(pools: &mut Vec<Pool>) {
    let mut custom_count = 0;
    pools.retain(|p| {
        if !crate::model::KNOWN.contains(&p.key.as_str()) {
            custom_count += 1;
            custom_count <= CUSTOM_LIMIT
        } else {
            true
        }
    });
}
pub fn custom_keys(config: &Config) -> Vec<(&crate::storage::CustomConfig, String)> {
    let mut used = std::collections::HashSet::new();
    let mut result = Vec::new();
    for (c, bounded) in config
        .ozel
        .iter()
        .map(|c| (c, bounded_name(&c.ad)))
        .filter(|(_, name)| !name.is_empty())
        .take(CUSTOM_LIMIT)
    {
        let name = bounded.as_str();
        let reserved = crate::model::KNOWN.contains(&name)
            || name == "kotam"
            || name.starts_with("ozel:")
            || name.starts_with('_');
        let base = format!("ozel:{}", key_component(name));
        let mut key = if reserved || used.contains(name) {
            base.clone()
        } else {
            name.to_owned()
        };
        let mut count = 2;
        while !used.insert(key.clone()) {
            key = format!("{base}:{count}");
            count += 1;
        }
        result.push((c, key));
    }
    result
}
fn key_component(name: &str) -> String {
    name.replace('%', "%25").replace(':', "%3A")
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
            cache: codex::SessionCache::default(),
        }),
        Box::new(agy::Agy {
            local: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            paths: std::env::var_os("PATH"),
            disabled: false,
        }),
        Box::new(copilot::Copilot {
            paths: std::env::var_os("PATH"),
            user: config.copilot_gh_kullanici.clone(),
        }),
        Box::new(meshy::Meshy {
            cache: home.join(".claude.json"),
            monthly: config.meshy_aylik_kredi,
        }),
    ];
    sources.extend(custom_keys(config).into_iter().map(|(c, key)| {
        Box::new(custom::Custom {
            config: c.clone(),
            key,
            paths: std::env::var_os("PATH"),
        }) as Box<dyn Provider>
    }));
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
            env: &[(&std::ffi::OsStr, Option<&str>)],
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
    fn secret_environment_names() {
        for name in [
            "MESHY_API_KEY",
            "gh_token",
            "GITHUB_TOKEN",
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "NPM_TOKEN",
            "My_Service_Api_Key",
            "AWS_SECRET",
            "token",
            "api_key",
            "Secret",
            "AWS_SECRET_ACCESS_KEY",
            "SSH_PRIVATE_KEY",
        ] {
            assert!(is_secret_env(name.as_ref()), "{name}");
        }
        for name in ["PATH", "TOKEN_DIR", "API_KEYS", "SECRETARY", "USERPROFILE"] {
            assert!(!is_secret_env(name.as_ref()), "{name}");
        }
        use std::os::windows::ffi::OsStringExt;
        let invalid = OsString::from_wide(&[0xd800, 95, 84, 79, 75, 69, 78]);
        assert_eq!(secret_names([invalid.clone()].into_iter()), [invalid]);
        let names = ["Path", "KOTAM_X_SECRET", "GITHUB_TOKEN", "HOME"].map(OsString::from);
        assert_eq!(
            secret_names(names.into_iter()),
            ["KOTAM_X_SECRET", "GITHUB_TOKEN"]
        );
    }
    #[test]
    fn json_size_limit() {
        let root = programs("json-limit", &[]);
        let path = root.join("big.json");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(32 * 1024 * 1024 + 1).unwrap();
        drop(file);
        assert_eq!(read_json::<Value>(&path), Err(Error::Invalid));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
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
            read_json::<Value>(Path::new("tests/ornekler/malformed.json")),
            Err(Error::Invalid)
        );
    }
}
