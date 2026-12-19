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
            tepside: model::KNOWN.iter().map(|s| (*s).into()).collect(),
            bildirimler: true,
            windows_ile_baslat: false,
            warnings: Vec::new(),
        }
    }
}
impl Config {
    fn select_initial_tray(&mut self, detected: &[String]) {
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
        self.tepside = keys;
    }
}
fn config_text(c: &Config) -> Result<String> {
    let text = format!(
        r#"# Interface language: otomatik, tr or en.
dil = {}

# Global refresh interval in minutes: 2, 5, 10 or 15.
aralik_dk = {}

# Pool keys shown in the system tray.
tepside = {}

# Enable quota notifications.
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
        toml::Value::try_from(&c.tepside)?,
        c.bildirimler,
        c.windows_ile_baslat,
        toml::Value::String(c.copilot_gh_kullanici.clone().unwrap_or_default()),
        toml::Value::String(c.codex_hesap.clone().unwrap_or_default()),
        c.meshy_aylik_kredi.unwrap_or_default(),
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
        self.load_config_with(|c| {
            crate::providers::sources(c)
                .iter()
                .filter(|p| p.detect())
                .map(|p| p.key().to_owned())
                .collect()
        })
    }
    fn load_config_with(&self, detect: impl FnOnce(&Config) -> Vec<String>) -> Result<Config> {
        let path = self.settings();
        let exists = path.exists();
        let mut recovered = false;
        let mut c: Config = if exists {
            let bytes = fs::read(&path)?;
            match std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| toml::from_str(text.trim_start_matches('\u{feff}')).ok())
            {
                Some(c) => c,
                None => {
                    let backup = self.dir.join(format!(
                        "ayarlar.toml.bozuk-{}",
                        chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
                    ));
                    fs::rename(&path, backup)?;
                    self.log("Ayarlar okunamadı; yedeklendi");
                    recovered = true;
                    Config {
                        warnings: vec!["settings_corrupt"],
                        ..Default::default()
                    }
                }
            }
        } else {
            let mut c = Config::default();
            c.select_initial_tray(&detect(&c));
            c
        };
        c.copilot_gh_kullanici = c.copilot_gh_kullanici.filter(|s| !s.is_empty());
        c.codex_hesap = c.codex_hesap.filter(|s| !s.is_empty());
        c.meshy_aylik_kredi = c.meshy_aylik_kredi.filter(|n| *n > 0.0 && n.is_finite());
        if ![2, 5, 10, 15].contains(&c.aralik_dk) {
            c.aralik_dk = 5;
        }
        // Existing unqualified selections of configured custom commands are migrated.
        let custom: Vec<_> = crate::providers::custom_keys(&c)
            .into_iter()
            .map(|(c, key)| (c.ad.clone(), key))
            .collect();
        for key in &mut c.tepside {
            if !model::KNOWN.contains(&key.as_str())
                && let Some((_, replacement)) = custom.iter().find(|(ad, _)| ad == key)
            {
                *key = replacement.clone();
            }
        }
        let mut seen = std::collections::HashSet::new();
        c.tepside.retain(|key| seen.insert(key.clone()));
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
    pub fn config_modified(&self) -> Option<std::time::SystemTime> {
        fs::metadata(self.settings())
            .and_then(|m| m.modified())
            .ok()
    }
    pub fn change_config(&self, change: impl FnOnce(&mut Config)) -> Result<Config> {
        let mut c = self.load_config()?;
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
            .filter(|h| h.time >= now - Duration::hours(24))
            .collect()
    }
    pub fn prune(&self, now: Time) -> Result<()> {
        let path = self.history_path();
        if !path.exists() {
            return Ok(());
        }
        let temp = path.with_extension("tmp");
        let mut data = std::io::BufWriter::new(fs::File::create(&temp)?);
        for h in read_history(&path).filter(|h| h.time >= now - Duration::days(7)) {
            serde_json::to_writer(&mut data, &h)?;
            data.write_all(b"\n")?;
        }
        data.flush()?;
        drop(data);
        fs::rename(temp, path)?;
        Ok(())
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
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)?;
    Ok(())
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
fn read_history(path: &Path) -> impl Iterator<Item = History> {
    fs::File::open(path)
        .ok()
        .into_iter()
        .flat_map(|f| BufReader::new(f).split(b'\n').map_while(Result::ok))
        .filter_map(|s| serde_json::from_slice(&s).ok())
}
pub fn trend(history: &[History], pool: &str, now: Time) -> Vec<(f64, Option<f64>)> {
    let mut grouped = BTreeMap::<Time, Option<f64>>::new();
    for h in history
        .iter()
        .filter(|h| h.pool == pool && h.time >= now - Duration::hours(24) && h.time <= now)
    {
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
#[derive(Default, Serialize, Deserialize)]
pub struct Notices {
    states: BTreeMap<String, BTreeMap<String, NoticeState>>,
}
#[derive(Default, Serialize, Deserialize)]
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
            for w in &p.windows {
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
        let c = store.load_config_with(|_| unreachable!()).unwrap();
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
        assert_eq!(c.tepside, ["claude", "codex", "antigravity"]);
        let original = fs::read_to_string(store.settings()).unwrap();
        let mut c2 = store
            .load_config_with(|_| panic!("Existing settings must not trigger initial detection"))
            .unwrap();
        assert_eq!(c2.tepside, c.tepside);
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
        c.select_initial_tray(&detected(&["Demo", "meshy", "copilot", "Other"]));
        assert_eq!(c.tepside, ["copilot", "meshy", "Demo"]);
        c.select_initial_tray(&detected(&["Demo"]));
        assert_eq!(c.tepside, ["Demo"]);
        c.select_initial_tray(&[]);
        assert!(c.tepside.is_empty());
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
        assert_eq!(read_history(&store.history_path()).count(), 1);
        assert_eq!(store.history(now).len(), 1);
        fs::remove_file(store.history_path()).unwrap();
        fs::remove_dir(store.dir).unwrap();
    }
}
