use crate::model::{self, Snapshot, Time};
use anyhow::{Context, Result};
use chrono::Duration;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub dil: String,
    pub copilot_gh_kullanici: Option<String>,
    pub codex_hesap: Option<String>,
    pub meshy_aylik_kredi: Option<f64>,
    pub ozel: Vec<CustomConfig>,
    pub aralik_dk: u32,
    pub tepside: Vec<String>,
    pub gorev_cubugu: bool,
    pub gorev_cubugu_havuzlar: Vec<String>,
    pub bildirimler: bool,
    pub windows_ile_baslat: bool,
    #[serde(skip)]
    pub warnings: Vec<&'static str>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomConfig {
    pub ad: String,
    pub komut: Vec<String>,
    pub aralik_dk: u32,
}
impl Default for CustomConfig {
    fn default() -> Self {
        Self {
            ad: String::new(),
            komut: Vec::new(),
            aralik_dk: 5,
        }
    }
}
impl Default for Config {
    fn default() -> Self {
        Self {
            dil: "otomatik".into(),
            copilot_gh_kullanici: None,
            codex_hesap: None,
            meshy_aylik_kredi: None,
            ozel: Vec::new(),
            aralik_dk: 5,
            tepside: Vec::new(),
            gorev_cubugu: true,
            gorev_cubugu_havuzlar: Vec::new(),
            bildirimler: false,
            windows_ile_baslat: false,
            warnings: Vec::new(),
        }
    }
}
const CONFIG_LIMIT: u64 = 1024 * 1024;
const BACKUP_LIMIT: usize = 5;
const HISTORY_LIMIT: u64 = 16 * 1024 * 1024;
const BACKUP_PREFIX: &str = "ayarlar.toml.bozuk-";
const CREDIT_LIMIT: f64 = 1e9;
fn valid_credit(n: f64) -> bool {
    n.is_finite() && n > 0.0 && n <= CREDIT_LIMIT
}
/// The settings file exists but cannot be used (not valid TOML, too large, wrong types).
#[derive(Debug)]
pub struct InvalidConfig;
impl std::fmt::Display for InvalidConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid settings file")
    }
}
impl std::error::Error for InvalidConfig {}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    /// Startup: an unusable file is backed up and replaced with defaults.
    Startup,
    /// While running: an unusable file is left untouched and reported as an error.
    Hot,
}
impl Config {
    fn select_initial_widget(&mut self, detected: &[String]) {
        let mut keys = Vec::new();
        for key in model::KNOWN
            .into_iter()
            .chain(detected.iter().map(String::as_str))
        {
            if detected.iter().any(|k| k == key) && !keys.iter().any(|k| k == key) {
                keys.push(key.to_owned());
            }
        }
        keys.truncate(3);
        self.gorev_cubugu_havuzlar = keys;
    }
}
fn config_text(c: &Config) -> Result<String> {
    let text = format!(
        r#"# Interface language: otomatik, tr or en.
dil = {}

# Global refresh interval in minutes: 2, 5, 10 or 15.
aralik_dk = {}

# Show quotas directly in the Windows taskbar.
gorev_cubugu = {}
# Pool keys shown in the widget (empty selects detected pools automatically).
gorev_cubugu_havuzlar = {}

# Pool keys shown as separate icons in the system tray.
tepside = {}

# Quota notifications (off by default; true enables tray balloons).
bildirimler = {}

# Start Kotam with Windows.
windows_ile_baslat = {}

# GitHub CLI account name; empty uses the active account.
copilot_gh_kullanici = {}

# CodexBar account ID; empty uses automatic selection.
codex_hesap = {}

# Monthly Meshy credit allowance; 0 uses the API allowance when available.
meshy_aylik_kredi = {}

# Custom commands. Example (replace ozel = [] when adding a command):
# [[ozel]]
# ad = "Example"
# komut = ["example.exe", "--json"]
# aralik_dk = 10
"#,
        toml::Value::String(c.dil.clone()),
        c.aralik_dk,
        c.gorev_cubugu,
        toml::Value::try_from(&c.gorev_cubugu_havuzlar)?,
        toml::Value::try_from(&c.tepside)?,
        c.bildirimler,
        c.windows_ile_baslat,
        toml::Value::String(c.copilot_gh_kullanici.clone().unwrap_or_default()),
        toml::Value::String(c.codex_hesap.clone().unwrap_or_default()),
        toml::Value::Float(
            c.meshy_aylik_kredi
                .filter(|n| valid_credit(*n))
                .unwrap_or_default()
        ),
    );
    #[derive(Serialize)]
    struct CustomCommands<'a> {
        ozel: &'a [CustomConfig],
    }
    Ok(text + &toml::to_string_pretty(&CustomCommands { ozel: &c.ozel })?)
}
pub struct Storage {
    pub dir: PathBuf,
}
fn detect_sources(c: &Config) -> Vec<String> {
    crate::providers::sources(c)
        .iter()
        .filter(|p| p.detect())
        .map(|p| p.key().to_owned())
        .collect()
}
fn backup_name(name: &str) -> bool {
    let Some(stamp) = name.strip_prefix(BACKUP_PREFIX) else {
        return false;
    };
    chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%S%.9fZ")
        .is_ok_and(|t| t.format("%Y%m%dT%H%M%S%.9fZ").to_string() == stamp)
}
impl Storage {
    pub fn open() -> Result<Self> {
        let dir = dirs::config_dir()
            .context("APPDATA bulunamadı")?
            .join("Kotam");
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }
    pub fn settings(&self) -> PathBuf {
        self.dir.join("ayarlar.toml")
    }
    pub fn load_config(&self) -> Result<Config> {
        self.load(detect_sources, Load::Startup)
    }
    #[cfg(test)]
    fn load_config_with(&self, detect: impl FnOnce(&Config) -> Vec<String>) -> Result<Config> {
        self.load(detect, Load::Startup)
    }
    // Reads the file without modifying anything; `None` means it is unusable.
    fn read_config(&self) -> Result<Option<Config>> {
        let mut bytes = Vec::new();
        fs::File::open(self.settings())?
            .take(CONFIG_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > CONFIG_LIMIT {
            return Ok(None);
        }
        Ok(std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| toml::from_str(text.trim_start_matches('\u{feff}')).ok()))
    }
    // Keeps the newest `BACKUP_LIMIT` backups of unusable settings files.
    fn prune_backups(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut backups: Vec<_> = entries
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_file() && !t.is_symlink())
                    && e.file_name().to_str().is_some_and(backup_name)
            })
            .map(|e| e.path())
            .collect();
        backups.sort();
        let excess = backups.len().saturating_sub(BACKUP_LIMIT);
        for old in backups.drain(..excess) {
            let _ = fs::remove_file(old);
        }
    }
    fn load(&self, detect: impl FnOnce(&Config) -> Vec<String>, mode: Load) -> Result<Config> {
        let path = self.settings();
        let exists = path.try_exists()?;
        let mut recovered = false;
        let mut c: Config = if exists {
            match self.read_config()? {
                Some(c) => c,
                None if mode == Load::Hot => return Err(InvalidConfig.into()),
                None => {
                    let backup = self.dir.join(format!(
                        "{BACKUP_PREFIX}{}",
                        chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
                    ));
                    fs::rename(&path, backup)?;
                    self.prune_backups();
                    self.log("Ayarlar okunamadı; yedeklendi");
                    recovered = true;
                    let mut c = Config {
                        warnings: vec!["settings_corrupt"],
                        ..Default::default()
                    };
                    c.select_initial_widget(&detect(&c));
                    c
                }
            }
        } else {
            let mut c = Config::default();
            c.select_initial_widget(&detect(&c));
            c
        };
        c.copilot_gh_kullanici = c.copilot_gh_kullanici.filter(|s| !s.is_empty());
        c.codex_hesap = c.codex_hesap.filter(|s| !s.is_empty());
        if let Some(n) = c.meshy_aylik_kredi
            && !valid_credit(n)
        {
            // 0 is the documented "use the API allowance"; anything else is invalid.
            if n != 0.0 {
                c.warnings.push("meshy_credit_invalid");
            }
            c.meshy_aylik_kredi = None;
        }
        if ![2, 5, 10, 15].contains(&c.aralik_dk) {
            c.aralik_dk = 5;
        }
        // Existing unqualified selections of configured custom commands are migrated.
        let custom: Vec<_> = crate::providers::custom_keys(&c)
            .into_iter()
            .map(|(c, key)| (c.ad.clone(), key))
            .collect();
        for key in c.tepside.iter_mut().chain(&mut c.gorev_cubugu_havuzlar) {
            if !model::KNOWN.contains(&key.as_str())
                && let Some((_, replacement)) = custom.iter().find(|(ad, _)| ad == key)
            {
                *key = replacement.clone();
            }
        }
        for custom in &mut c.ozel {
            custom.ad = crate::providers::bounded_name(custom.ad.trim());
        }
        let mut seen = std::collections::HashSet::new();
        c.tepside.retain(|key| seen.insert(key.clone()));
        seen.clear();
        c.gorev_cubugu_havuzlar
            .retain(|key| seen.insert(key.clone()));
        if c.ozel.iter().any(|custom| custom.ad.trim().is_empty()) {
            c.warnings.push("empty_custom");
            self.log("Boş özel sağlayıcı adı reddedildi");
        }
        if c.ozel
            .iter()
            .filter(|custom| !custom.ad.trim().is_empty())
            .count()
            > 20
        {
            c.warnings.push("custom_limit");
        }
        if !exists || recovered {
            self.save_config(&c)?;
        }
        Ok(c)
    }
    /// Re-reads the settings while the app runs. An unusable file is not touched:
    /// the error is [`InvalidConfig`] and the caller keeps its last valid settings.
    pub fn reload_config(&self) -> Result<Config> {
        self.load(detect_sources, Load::Hot)
    }
    pub fn config_modified(&self) -> Option<std::time::SystemTime> {
        fs::metadata(self.settings())
            .and_then(|m| m.modified())
            .ok()
    }
    pub fn change_config(&self, change: impl FnOnce(&mut Config)) -> Result<Config> {
        let mut c = self.load(detect_sources, Load::Hot)?;
        change(&mut c);
        self.save_config(&c)?;
        Ok(c)
    }
    pub fn save_config(&self, c: &Config) -> Result<()> {
        atomic(&self.settings(), config_text(c)?.as_bytes())
    }
    pub fn log(&self, message: &str) {
        let path = self.dir.join("kotam.log");
        let line = format!(
            "{} {message}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        );
        let truncate = fs::metadata(&path)
            .map(|m| m.len() + line.len() as u64 > 1_048_576)
            .unwrap_or(false);
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(!truncate)
            .truncate(truncate)
            .open(path)
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
    fn history_path(&self) -> PathBuf {
        self.dir.join("gecmis.jsonl")
    }
    pub fn history(&self, now: Time) -> Vec<History> {
        read_history(&self.history_path())
            .unwrap_or_default()
            .into_iter()
            .filter(|h| h.time >= now - Duration::hours(24))
            .collect()
    }
    pub fn prune(&self, now: Time) -> Result<()> {
        let path = self.history_path();
        if !path.try_exists()? {
            return Ok(());
        }
        let mut data = Vec::new();
        for h in read_history(&path)?
            .into_iter()
            .filter(|h| h.time >= now - Duration::days(7))
        {
            serde_json::to_writer(&mut data, &h)?;
            data.push(b'\n');
        }
        atomic(&path, &data)
    }
    pub fn append(&self, s: &Snapshot, now: Time) -> Result<Vec<History>> {
        let entries: Vec<_> = s
            .pools
            .iter()
            .flat_map(|p| {
                p.windows.iter().map(move |w| History {
                    time: if w.known(now) {
                        p.observed.unwrap_or(now)
                    } else {
                        now
                    },
                    pool: p.key.clone(),
                    window: w.name.clone(),
                    used: w.used,
                    unknown: !w.known(now),
                    remaining: w.remaining,
                })
            })
            .collect();
        let mut f = fs::OpenOptions::new()
            .append(true)
            .read(true)
            .create(true)
            .open(self.history_path())?;
        if !entries.is_empty() && f.metadata()?.len() > 0 {
            f.seek(SeekFrom::End(-1))?;
            let mut last = [0];
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                f.write_all(b"\n")?;
            }
        }
        for h in &entries {
            serde_json::to_writer(&mut f, h)?;
            f.write_all(b"\n")?;
        }
        Ok(entries)
    }
    pub fn load_notices(&self) -> Notices {
        crate::providers::read_json(&self.dir.join("bildirimler.json"))
            .ok()
            .unwrap_or_default()
    }
    pub fn save_notices(&self, n: &Notices) -> Result<()> {
        atomic(&self.dir.join("bildirimler.json"), &serde_json::to_vec(n)?)
    }
}
fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let tmp = path.with_extension(format!(
            "tmp-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    };
    let written = file.write_all(data);
    drop(file);
    let result = written.and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct History {
    #[serde(rename = "zaman")]
    pub time: Time,
    #[serde(rename = "havuz")]
    pub pool: String,
    #[serde(rename = "pencere")]
    pub window: String,
    #[serde(rename = "kullanilan")]
    pub used: Option<f64>,
    #[serde(rename = "bilinmiyor")]
    pub unknown: bool,
    #[serde(default, rename = "kalan", skip_serializing_if = "Option::is_none")]
    pub remaining: Option<f64>,
}
fn read_history(path: &Path) -> Result<Vec<History>> {
    let mut f = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let len = f.metadata()?.len();
    let start = len.saturating_sub(HISTORY_LIMIT);
    // Include the preceding byte to determine whether the tail starts on a line boundary.
    f.seek(SeekFrom::Start(start.saturating_sub(1)))?;
    let mut reader = BufReader::new(f.take(HISTORY_LIMIT + u64::from(start > 0)));
    if start > 0 {
        reader.skip_until(b'\n')?;
    }
    let mut history = Vec::new();
    for line in reader.split(b'\n') {
        if let Ok(entry) = serde_json::from_slice(&line?) {
            history.push(entry);
        }
    }
    Ok(history)
}
pub fn trend(history: &[History], pool: &str, now: Time) -> Vec<(f64, Option<f64>)> {
    let mut grouped = BTreeMap::<Time, Option<f64>>::new();
    for h in history.iter().filter(|h| {
        h.pool == pool
            && h.time >= now - Duration::hours(24)
            && h.time <= now
            && !(h.pool == "claude" && h.window.eq_ignore_ascii_case("extra usage"))
    }) {
        let value = if h.unknown {
            None
        } else {
            h.used.map(|v| 100.0 - v)
        };
        let slot = grouped.entry(h.time).or_default();
        if let Some(v) = value {
            *slot = Some(slot.map_or(v, |old| old.min(v)));
        }
    }
    grouped
        .into_iter()
        .map(|(t, v)| (1.0 - (now - t).num_seconds() as f64 / 86400.0, v))
        .collect()
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Notices {
    states: BTreeMap<String, BTreeMap<String, NoticeState>>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct NoticeState {
    reset: Option<Time>,
    used: Option<f64>,
    below20: bool,
    below10: bool,
}
fn window_role<'a>(pool: &str, name: &'a str) -> &'a str {
    if pool == "codex" {
        for role in ["primary", "weekly"] {
            if name == role || name.starts_with(&format!("{role} (")) {
                return role;
            }
        }
    }
    name
}
impl Notices {
    pub fn update(&mut self, s: &Snapshot, now: Time, enabled: bool) -> Vec<String> {
        let mut messages = Vec::new();
        for p in &s.pools {
            for w in p.windows.iter().filter(|w| !w.extra()) {
                let Some(left) = w.left(now) else { continue };
                let used = 100.0 - left;
                let role = window_role(&p.key, &w.name);
                let states = self.states.entry(p.key.clone()).or_default();
                // Migrate old Codex keys that included the variable duration.
                if !states.contains_key(role)
                    && let Some(old) = states
                        .keys()
                        .find(|k| window_role(&p.key, k) == role)
                        .cloned()
                    && let Some(state) = states.remove(&old)
                {
                    states.insert(role.into(), state);
                }
                let state = states.entry(role.into()).or_default();
                let reset_advanced = state.reset.zip(w.reset).is_some_and(|(a, b)| b > a);
                let label = format!("{} {}", model::short_name(&p.key), w.label());
                let usage_dropped = state.used.is_some_and(|old| old - used >= 5.0);
                if reset_advanced && (usage_dropped || state.reset.is_some_and(|t| t <= now)) {
                    if usage_dropped && enabled {
                        messages.push(crate::i18n::notice(&label, None));
                    }
                    state.below10 = false;
                    state.below20 = false;
                }
                if left >= 30.0 {
                    state.below20 = false;
                }
                if left >= 20.0 {
                    state.below10 = false;
                }
                if left < 20.0 && !state.below20 {
                    if enabled {
                        messages.push(crate::i18n::notice(&label, Some(20)));
                    }
                    state.below20 = true;
                }
                if left < 10.0 && !state.below10 {
                    if enabled {
                        messages.push(crate::i18n::notice(&label, Some(10)));
                    }
                    state.below10 = true;
                }
                state.reset = w.reset.or(state.reset);
                state.used = Some(used);
            }
        }
        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Pool, Window};
    #[test]
    fn config_bom_recovery_and_disk_merge() {
        let dir =
            PathBuf::from("target").join(format!("test-config-recovery-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let store = Storage { dir };
        fs::write(store.settings(), "\u{feff}tepside = [\"codex\", \"claude\", \"codex\"]\naralik_dk = 10\n[[ozel]]\nad = \"Demo\"\n").unwrap();
        let c = store.load_config_with(|_| unreachable!()).unwrap();
        assert_eq!(c.tepside, ["codex", "claude"]);
        assert_eq!(c.ozel[0].aralik_dk, 5);
        fs::write(
            store.settings(),
            "dil = \"en\"\ncodex_hesap = \"account\"\n",
        )
        .unwrap();
        let c = store.change_config(|c| c.bildirimler = false).unwrap();
        assert_eq!(c.dil, "en");
        assert_eq!(c.codex_hesap.as_deref(), Some("account"));
        assert!(
            !store
                .load_config_with(|_| unreachable!())
                .unwrap()
                .bildirimler
        );
        let bad = b"aralik_dk = \"five\"";
        fs::write(store.settings(), bad).unwrap();
        let c = store.load_config_with(|_| Vec::new()).unwrap();
        assert_eq!(c.aralik_dk, 5);
        assert!(c.warnings.contains(&"settings_corrupt"));
        let backup = fs::read_dir(&store.dir)
            .unwrap()
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("ayarlar.toml.bozuk-")
            })
            .unwrap()
            .path();
        assert_eq!(fs::read(&backup).unwrap(), bad);
        assert!(
            store
                .load_config_with(|_| unreachable!())
                .unwrap()
                .warnings
                .is_empty()
        );
        for path in [backup, store.settings(), store.dir.join("kotam.log")] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(store.dir).unwrap();
    }
    fn temp_store(name: &str) -> Storage {
        let dir = PathBuf::from("target").join(format!("test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Storage { dir }
    }
    #[test]
    fn prune_only_generated_backup_files() {
        let store = temp_store("backup-pattern");
        for day in 1..=7 {
            fs::write(
                store
                    .dir
                    .join(format!("{BACKUP_PREFIX}202612{day:02}T123456.123456789Z")),
                "backup",
            )
            .unwrap();
        }
        let notes = store.dir.join(format!("{BACKUP_PREFIX}notes.txt"));
        fs::write(&notes, "keep").unwrap();
        let dir = store
            .dir
            .join(format!("{BACKUP_PREFIX}20260101T123456.123456789Z"));
        fs::create_dir(&dir).unwrap();
        store.prune_backups();
        assert!(notes.is_file());
        assert!(dir.is_dir());
        assert!(
            !store
                .dir
                .join(format!("{BACKUP_PREFIX}20261201T123456.123456789Z"))
                .exists()
        );
        assert!(
            store
                .dir
                .join(format!("{BACKUP_PREFIX}20261203T123456.123456789Z"))
                .exists()
        );
        assert!(!backup_name("ayarlar.toml.bozuk-20261201T123456.123Z"));
        assert!(!backup_name(
            "ayarlar.toml.bozuk-20261301T123456.123456789Z"
        ));
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn config_custom_name_is_bounded() {
        let store = temp_store("custom-name");
        fs::write(
            store.settings(),
            format!("[[ozel]]\nad = \"{}\"\n", "ü".repeat(100)),
        )
        .unwrap();
        let config = store.load_config_with(|_| unreachable!()).unwrap();
        assert_eq!(config.ozel[0].ad.chars().count(), 80);
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn config_custom_name_is_display_safe() {
        let store = temp_store("custom-name-safe");
        fs::write(
            store.settings(),
            "[[ozel]]\nad = \"\\u202EA\\u200B\\tb\"\n[[ozel]]\nad = \"\\u200B\\u3164\"\n",
        )
        .unwrap();
        let config = store.load_config_with(|_| unreachable!()).unwrap();
        assert_eq!(config.ozel[0].ad, "A b");
        assert!(config.warnings.contains(&"empty_custom"));
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn atomic_leaves_existing_temp_file_untouched() {
        let store = temp_store("atomic-unique");
        let old = store.settings().with_extension("tmp");
        fs::write(&old, b"keep").unwrap();
        atomic(&store.settings(), b"new").unwrap();
        atomic(&store.settings(), b"newer").unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"keep");
        assert_eq!(fs::read(store.settings()).unwrap(), b"newer");
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn oversized_history_keeps_recent_complete_lines() {
        let store = temp_store("history-tail");
        let now = chrono::Utc::now();
        let mut bytes = vec![b'x'; HISTORY_LIMIT as usize + 100];
        bytes.push(b'\n');
        let entry = History {
            time: now,
            pool: "codex".into(),
            window: "primary".into(),
            used: Some(25.0),
            unknown: false,
            remaining: None,
        };
        serde_json::to_writer(&mut bytes, &entry).unwrap();
        bytes.push(b'\n');
        fs::write(store.history_path(), bytes).unwrap();
        assert_eq!(store.history(now).len(), 1);
        store.prune(now).unwrap();
        assert!(fs::metadata(store.history_path()).unwrap().len() < 1024);
        assert_eq!(store.history(now).len(), 1);
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn hot_reload_keeps_unusable_file_and_last_settings() {
        let store = temp_store("hot-reload");
        let good = "aralik_dk = 10\ntepside = [\"codex\"]\n[[ozel]]\nad = \"Demo\"\nkomut = [\"demo.exe\"]\n";
        fs::write(store.settings(), good).unwrap();
        let c = store.load_config_with(|_| unreachable!()).unwrap();
        assert_eq!(c.aralik_dk, 10);
        for bad in [
            b"aralik_dk = \"five\"".to_vec(),
            b"aralik_dk = 5\n[[ozel".to_vec(),
            vec![0xff, 0xfe, b'x'],
            vec![b'#'; CONFIG_LIMIT as usize + 1],
        ] {
            fs::write(store.settings(), &bad).unwrap();
            let err = store.reload_config().unwrap_err();
            assert!(err.downcast_ref::<InvalidConfig>().is_some());
            let err = store.change_config(|c| c.bildirimler = false).unwrap_err();
            assert!(err.downcast_ref::<InvalidConfig>().is_some());
            // Nothing is moved, rewritten or backed up while running.
            assert_eq!(fs::read(store.settings()).unwrap(), bad);
            assert!(
                !fs::read_dir(&store.dir)
                    .unwrap()
                    .flatten()
                    .any(|e| { e.file_name().to_string_lossy().starts_with(BACKUP_PREFIX) })
            );
        }
        // The user fixes the file: it is loaded again.
        fs::write(store.settings(), good).unwrap();
        assert_eq!(store.reload_config().unwrap().aralik_dk, 10);
        // Backup and defaults happen only at startup (an oversized file counts as unusable).
        fs::write(store.settings(), vec![b'#'; CONFIG_LIMIT as usize + 1]).unwrap();
        let c = store.load_config_with(|_| vec!["copilot".into()]).unwrap();
        assert!(c.warnings.contains(&"settings_corrupt"));
        assert_eq!(c.gorev_cubugu_havuzlar, ["copilot"]);
        assert_eq!(
            fs::read_dir(&store.dir)
                .unwrap()
                .flatten()
                .filter(|e| {
                    e.file_type().is_ok_and(|t| t.is_file() && !t.is_symlink())
                        && e.file_name().to_str().is_some_and(backup_name)
                })
                .count(),
            1
        );
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn recovery_uses_initial_tray_selection() {
        let store = temp_store("recovery-tray");
        fs::write(store.settings(), "tepside = ").unwrap();
        let detected = ["meshy", "copilot", "codex", "claude", "antigravity"];
        let c = store
            .load_config_with(|_| detected.iter().map(|k| (*k).into()).collect())
            .unwrap();
        assert_eq!(c.gorev_cubugu_havuzlar, ["claude", "codex", "antigravity"]);
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn temporarily_locked_settings_are_readable_after_unlock() {
        use std::os::windows::fs::OpenOptionsExt;
        let store = temp_store("locked-settings");
        store.save_config(&Config::default()).unwrap();
        let guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(store.settings())
            .unwrap();
        let error = store.reload_config().unwrap_err();
        assert!(error.downcast_ref::<InvalidConfig>().is_none());
        drop(guard);
        assert!(store.reload_config().unwrap().gorev_cubugu);
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn only_five_newest_backups_are_kept() {
        let store = temp_store("backups");
        for n in 1..=7 {
            fs::write(
                store
                    .dir
                    .join(format!("{BACKUP_PREFIX}2026010{n}T000000.000000000Z")),
                b"old",
            )
            .unwrap();
        }
        fs::write(store.settings(), "aralik_dk = \"x\"").unwrap();
        store.load_config_with(|_| Vec::new()).unwrap();
        let mut names: Vec<_> = fs::read_dir(&store.dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(BACKUP_PREFIX))
            .collect();
        names.sort();
        assert_eq!(names.len(), BACKUP_LIMIT);
        assert!(names[0].contains("20260104"));
        assert!(names[BACKUP_LIMIT - 1].contains(&chrono::Utc::now().format("%Y").to_string()));
        assert!(!names.iter().any(|n| n.contains("20260101")));
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn meshy_allowance_is_limited_and_write_is_safe() {
        let store = temp_store("meshy-credit");
        for (value, valid) in [
            ("1e300", false),
            ("-5", false),
            ("2000000000", false),
            ("inf", false),
            ("nan", false),
            ("0", true),
            ("1200", true),
            ("1e9", true),
        ] {
            fs::write(store.settings(), format!("meshy_aylik_kredi = {value}\n")).unwrap();
            let c = store.load_config_with(|_| unreachable!()).unwrap();
            let invalid = c.warnings.contains(&"meshy_credit_invalid");
            assert_eq!(invalid, !valid && value != "0", "{value}");
            assert_eq!(
                c.meshy_aylik_kredi.is_some(),
                valid && value != "0",
                "{value}"
            );
            // Whatever was read, the written file stays readable.
            store.save_config(&c).unwrap();
            let again = store.load_config_with(|_| unreachable!()).unwrap();
            assert_eq!(again.meshy_aylik_kredi, c.meshy_aylik_kredi);
            assert!(again.warnings.is_empty());
        }
        let c = Config {
            meshy_aylik_kredi: Some(1e300),
            ..Default::default()
        };
        store.save_config(&c).unwrap();
        assert!(store.load_config_with(|_| unreachable!()).is_ok());
        fs::remove_dir_all(store.dir).unwrap();
    }
    #[test]
    fn stable_notification_role_and_hysteresis() {
        let now = chrono::Utc::now();
        let mut s = model::parse(
            r#"{"codex":{"windows":[{"name":"primary","used_percent":95}]}}"#,
            now,
        )
        .unwrap();
        let mut n = Notices::default();
        assert_eq!(n.update(&s, now, true).len(), 2);
        s.pools[1].windows[0].name = "primary (5-hour)".into();
        assert!(n.update(&s, now, true).is_empty());
        s.pools[1].windows[0].used = Some(75.0);
        assert!(n.update(&s, now, true).is_empty());
        s.pools[1].windows[0].used = Some(95.0);
        assert_eq!(n.update(&s, now, true).len(), 1);
        s.pools[1].windows[0].used = Some(65.0);
        assert!(n.update(&s, now, true).is_empty());
        s.pools[1].windows[0].used = Some(95.0);
        assert_eq!(n.update(&s, now, true).len(), 2);
    }
    #[test]
    fn history_corrupt_utf8_and_partial_tail() {
        let dir =
            PathBuf::from("target").join(format!("test-history-repair-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let store = Storage { dir };
        let now = chrono::Utc::now();
        let s = model::parse(
            r#"{"claude":{"windows":[{"name":"test","used_percent":5}]}}"#,
            now,
        )
        .unwrap();
        store.append(&s, now).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(store.history_path())
            .unwrap()
            .write_all(b"\xff\n{")
            .unwrap();
        store.append(&s, now).unwrap();
        assert_eq!(store.history(now).len(), 2);
        store.prune(now).unwrap();
        assert_eq!(
            fs::read_to_string(store.history_path())
                .unwrap()
                .lines()
                .count(),
            2
        );
        fs::remove_file(store.history_path()).unwrap();
        fs::remove_dir(store.dir).unwrap();
    }
    #[test]
    fn public_config_roundtrip_and_old_keys() {
        let default = Config::default();
        let text = toml::to_string_pretty(&default).unwrap();
        assert!(!text.contains("limit_py"));
        assert!(!text.contains("python"));
        let restored: Config = toml::from_str(&text).unwrap();
        assert!(restored.ozel.is_empty());
        assert!(restored.meshy_aylik_kredi.is_none());
        let previous: Config = toml::from_str(
            "python = \"python\"\nlimit_py = \"D:/tools/limit.py\"\naralik_dk = 10\n",
        )
        .unwrap();
        assert_eq!(previous.aralik_dk, 10);
        assert!(previous.ozel.is_empty());
    }
    #[test]
    fn initial_tray_and_commented_config() {
        let dir = PathBuf::from("target").join(format!("test-config-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let store = Storage { dir };
        let detected = |keys: &[&str]| keys.iter().map(|k| (*k).into()).collect::<Vec<String>>();
        let mut c = store
            .load_config_with(|_| {
                detected(&["Demo", "meshy", "copilot", "codex", "claude", "antigravity"])
            })
            .unwrap();
        assert_eq!(c.gorev_cubugu_havuzlar, ["claude", "codex", "antigravity"]);
        let original = fs::read_to_string(store.settings()).unwrap();
        let mut c2 = store
            .load_config_with(|_| panic!("Existing settings must not trigger initial detection"))
            .unwrap();
        assert_eq!(c2.tepside, c.tepside);
        assert!(c2.tepside.is_empty() && c2.gorev_cubugu);
        assert_eq!(c2.gorev_cubugu_havuzlar, c.gorev_cubugu_havuzlar);
        assert!(c2.copilot_gh_kullanici.is_none());
        assert!(c2.codex_hesap.is_none());
        assert!(c2.meshy_aylik_kredi.is_none());
        assert_eq!(fs::read_to_string(store.settings()).unwrap(), original);
        c2.aralik_dk = 10;
        c2.meshy_aylik_kredi = Some(1200.0);
        c2.copilot_gh_kullanici = Some("example-user".into());
        c2.ozel.push(CustomConfig {
            ad: "Demo".into(),
            komut: vec!["C:/path with spaces/demo.exe".into(), "--json".into()],
            aralik_dk: 6,
        });
        store.save_config(&c2).unwrap();
        let updated = fs::read_to_string(store.settings()).unwrap();
        assert_eq!(
            original
                .lines()
                .filter(|l| l.starts_with('#'))
                .collect::<Vec<_>>(),
            updated
                .lines()
                .filter(|l| l.starts_with('#'))
                .collect::<Vec<_>>()
        );
        let restored = store.load_config_with(|_| unreachable!()).unwrap();
        assert_eq!(restored.aralik_dk, 10);
        assert_eq!(restored.meshy_aylik_kredi, Some(1200.0));
        assert_eq!(
            restored.copilot_gh_kullanici.as_deref(),
            Some("example-user")
        );
        assert_eq!(restored.ozel[0].komut, c2.ozel[0].komut);
        c.select_initial_widget(&detected(&["Demo", "meshy", "copilot", "Other"]));
        assert_eq!(c.gorev_cubugu_havuzlar, ["copilot", "meshy", "Demo"]);
        c.select_initial_widget(&detected(&["Demo"]));
        assert_eq!(c.gorev_cubugu_havuzlar, ["Demo"]);
        c.select_initial_widget(&[]);
        assert!(c.gorev_cubugu_havuzlar.is_empty());
        fs::remove_file(store.settings()).unwrap();
        fs::remove_dir(store.dir).unwrap();
    }
    #[test]
    fn credit_only_history_and_notices() {
        let dir = PathBuf::from("target").join(format!("test-credits-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let store = Storage { dir };
        let now = chrono::Utc::now();
        let s = model::parse(
            r#"{"meshy":{"windows":[{"name":"credits used","remaining":439}]}}"#,
            now,
        )
        .unwrap();
        let rows = store.append(&s, now).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].unknown);
        assert_eq!(rows[0].used, None);
        assert_eq!(rows[0].remaining, Some(439.0));
        let json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(store.history_path()).unwrap()).unwrap();
        assert_eq!(json["kullanilan"], serde_json::Value::Null);
        assert_eq!(json["bilinmiyor"], false);
        assert_eq!(json["kalan"], 439.0);
        let mut notices = Notices::default();
        assert!(notices.update(&s, now, true).is_empty());
        assert!(notices.states.is_empty());
        assert_eq!(s.pools[4].mode(now), model::Mode::Unknown);
        fs::remove_file(store.history_path()).unwrap();
        fs::remove_dir(store.dir).unwrap();
    }
    #[test]
    fn notifications_are_off_by_default() {
        assert!(!Config::default().bildirimler);
    }
    #[test]
    fn notifications_and_reset() {
        let now = chrono::Utc::now();
        let mut s = Snapshot {
            measured: Some(now),
            pools: vec![Pool {
                key: "claude".into(),
                windows: vec![Window {
                    name: "5-hour".into(),
                    used: Some(81.0),
                    reset: Some(now + Duration::hours(1)),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut n = Notices::default();
        assert_eq!(n.update(&s, now, true).len(), 1);
        assert!(n.update(&s, now, true).is_empty());
        s.pools[0].windows[0].used = Some(91.0);
        assert_eq!(n.update(&s, now, true).len(), 1);
        let mut n: Notices = serde_json::from_slice(&serde_json::to_vec(&n).unwrap()).unwrap();
        assert!(n.update(&s, now, true).is_empty());
        s.pools[0].windows[0].unknown = true;
        assert!(n.update(&s, now, true).is_empty());
        let w = &mut s.pools[0].windows[0];
        w.unknown = false;
        w.used = Some(2.0);
        w.reset = Some(now + Duration::hours(5));
        assert_eq!(n.update(&s, now, true).len(), 1);
        assert!(n.update(&s, now, true).is_empty());
        s.pools[0].windows[0].used = Some(83.0);
        assert_eq!(n.update(&s, now, true).len(), 1);
    }
    #[test]
    fn extra_usage_does_not_trigger_quota_notices_or_trend() {
        let now = chrono::Utc::now();
        let s = Snapshot {
            pools: vec![Pool {
                key: "claude".into(),
                windows: vec![Window {
                    name: "extra usage".into(),
                    used: Some(95.0),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            measured: Some(now),
            ..Default::default()
        };
        assert!(Notices::default().update(&s, now, true).is_empty());
        let history = [History {
            pool: "claude".into(),
            window: "extra usage".into(),
            time: now,
            used: Some(95.0),
            unknown: false,
            remaining: None,
        }];
        assert!(trend(&history, "claude", now).is_empty());
    }
    #[test]
    fn both_thresholds_on_first_measurement() {
        let now = chrono::Utc::now();
        let s = model::parse(
            r#"{"claude":{"windows":[{"name":"5-hour","used_percent":95}]}}"#,
            now,
        )
        .unwrap();
        let mut n = Notices::default();
        let messages = n.update(&s, now, true);
        assert_eq!(messages.len(), 2);
        assert!(messages[0].contains("%20"));
        assert!(messages[1].contains("%10"));
        assert!(n.update(&s, now, true).is_empty());
    }
    #[test]
    fn trend_uses_narrowest_known_window() {
        let now = chrono::Utc::now();
        let mut s = model::parse(r#"{"claude":{"windows":[{"name":"a","used_percent":40},{"name":"b","used_percent":70}]}}"#, now).unwrap();
        let p = &mut s.pools[0];
        p.windows[1].unknown = true;
        let rows = p
            .windows
            .iter()
            .map(|w| History {
                time: now,
                pool: p.key.clone(),
                window: w.name.clone(),
                used: w.used,
                unknown: w.unknown,
                remaining: w.remaining,
            })
            .collect::<Vec<_>>();
        assert_eq!(trend(&rows, "claude", now), vec![(1.0, Some(60.0))]);
    }
    #[test]
    fn history_prune() {
        let dir = PathBuf::from("target").join(format!("test-history-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let store = Storage { dir };
        let now = chrono::Utc::now();
        let mut s = model::empty(Some(now));
        s.pools[0].windows.push(Window {
            name: "x".into(),
            used: Some(40.0),
            ..Default::default()
        });
        store.append(&s, now - Duration::days(8)).unwrap();
        store.append(&s, now - Duration::hours(1)).unwrap();
        store.prune(now).unwrap();
        assert_eq!(read_history(&store.history_path()).unwrap().len(), 1);
        assert_eq!(store.history(now).len(), 1);
        fs::remove_file(store.history_path()).unwrap();
        fs::remove_dir(store.dir).unwrap();
    }
}
