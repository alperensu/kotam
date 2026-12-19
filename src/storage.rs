use crate::model::{self, Snapshot, Time};
use anyhow::{Context, Result};
use chrono::Duration;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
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
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomConfig {
    pub ad: String,
    pub komut: Vec<String>,
    pub aralik_dk: u32,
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
        }
    }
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
        let path = self.settings();
        let mut c: Config = if path.exists() {
            toml::from_str(&fs::read_to_string(&path)?)?
        } else {
            Config::default()
        };
        if ![2, 5, 10, 15].contains(&c.aralik_dk) {
            c.aralik_dk = 5;
        }
        c.tepside.sort();
        c.tepside.dedup();
        if !path.exists() {
            self.save_config(&c)?;
        }
        Ok(c)
    }
    pub fn save_config(&self, c: &Config) -> Result<()> {
        atomic(&self.settings(), toml::to_string_pretty(c)?.as_bytes())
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
                    time: if w.left(now).is_some() {
                        p.observed.unwrap_or(now)
                    } else {
                        now
                    },
                    pool: p.key.clone(),
                    window: w.name.clone(),
                    used: w.used,
                    unknown: w.left(now).is_none(),
                })
            })
            .collect();
        let mut f = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.history_path())?;
        for h in &entries {
            serde_json::to_writer(&mut f, h)?;
            f.write_all(b"\n")?;
        }
        Ok(entries)
    }
    pub fn load_notices(&self) -> Notices {
        fs::read(self.dir.join("bildirimler.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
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
}
fn read_history(path: &Path) -> impl Iterator<Item = History> {
    fs::File::open(path)
        .ok()
        .into_iter()
        .flat_map(|f| BufReader::new(f).lines().map_while(Result::ok))
        .filter_map(|s| serde_json::from_str(&s).ok())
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
impl Notices {
    pub fn update(&mut self, s: &Snapshot, now: Time, enabled: bool) -> Vec<String> {
        let mut messages = Vec::new();
        for p in &s.pools {
            for w in &p.windows {
                let Some(left) = w.left(now) else { continue };
                let used = 100.0 - left;
                let state = self
                    .states
                    .entry(p.key.clone())
                    .or_default()
                    .entry(w.name.clone())
                    .or_default();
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
