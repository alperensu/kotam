use super::*;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    time::Instant,
};

pub struct Codex {
    pub sessions: PathBuf,
    pub snapshots: PathBuf,
    pub account: Option<String>,
    pub cache: SessionCache,
}
impl Provider for Codex {
    fn key(&self) -> &str {
        "codex"
    }
    fn detect(&self) -> bool {
        self.sessions.parent().is_some_and(Path::is_dir) || self.snapshots.is_file()
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(60)
    }
    fn read(&mut self, _: &dyn Io, now: Time) -> Vec<Pool> {
        vec![self.read_one(now)]
    }
}
impl Codex {
    fn read_one(&mut self, now: Time) -> Pool {
        if let Ok(data) = read_json(&self.snapshots)
            && let Some(pool) = parse_snapshot(&data, self.account.as_deref(), now)
        {
            return pool;
        }
        if self.account.is_some() {
            return unknown("codex", "selected CodexBar account unavailable");
        }
        let mut pool = scan_sessions(&self.sessions, now, &mut self.cache);
        pool.warnings.push("active account not verified".into());
        pool
    }
}
fn parse_snapshot(value: &Value, account: Option<&str>, now: Time) -> Option<Pool> {
    let swift = value["version"] == 1 && value["records"].is_array();
    let swift_records;
    let records = if swift {
        swift_records = value["records"]
            .as_array()?
            .iter()
            .filter_map(|r| Some((r["id"].as_str()?.to_owned(), r.clone())))
            .collect::<serde_json::Map<String, Value>>();
        &swift_records
    } else {
        value["snapshots"].as_object()?
    };
    if records.is_empty() {
        return None;
    }
    if account.is_none() && records.len() > 1 {
        return Some(unknown("codex", "multiple CodexBar accounts"));
    }
    let record = match account {
        Some(id) => records.get(id)?,
        None => records.values().next()?,
    };
    if record["limitReached"].as_bool() == Some(true) {
        return Some(unknown("codex", "limitReached sentinel"));
    }
    if !record["error"].is_null()
        && record["error"].as_str() != Some("")
        && record["error"].as_bool() != Some(false)
    {
        return Some(unknown("codex", "CodexBar fetch failed"));
    }
    let source = if swift { &record["snapshot"] } else { record };
    let timestamp = |v: &Value| {
        if swift {
            v.as_f64().and_then(|n| epoch(n + 978307200.0))
        } else {
            iso(v)
        }
    };
    let mut pool = Pool {
        key: "codex".into(),
        plan: plan(&source["plan"]),
        ..Default::default()
    };
    let keys = if swift {
        [("primary", "primary"), ("secondary", "weekly")]
    } else {
        [("primaryWindow", "primary"), ("secondaryWindow", "weekly")]
    };
    for (key, label) in keys {
        let w = &source[key];
        if w.is_object() {
            add_window(
                &mut pool,
                label,
                &w["usedPercent"],
                timestamp(&w[if swift { "resetsAt" } else { "resetAt" }]),
                if swift {
                    w["windowMinutes"].as_f64()
                } else {
                    w["limitWindowSeconds"].as_f64().map(|s| s / 60.0)
                },
            );
        }
    }
    if pool.windows.is_empty() {
        return None;
    }
    if pool.windows.len() < 2 {
        pool.warnings.push("one core window is missing".into());
    }
    reject_all_zero(&mut pool);
    measured_age(&mut pool, timestamp(&source["updatedAt"]), now);
    Some(pool)
}
fn add_window(
    pool: &mut Pool,
    label: &str,
    used: &Value,
    reset: Option<Time>,
    minutes: Option<f64>,
) {
    let minutes = minutes.filter(|m| *m > 0.0);
    let name = match minutes {
        Some(m) if m >= 1440.0 => format!("{label} ({}-day)", (m / 1440.0 * 100.0).round() / 100.0),
        Some(m) => format!("{label} ({}-hour)", (m / 60.0 * 100.0).round() / 100.0),
        None => label.into(),
    };
    let mut w = window(name, percent(used), reset);
    w.length_minutes = minutes;
    pool.windows.push(w);
}
// Rollouts can contain out-of-order timestamps. Reverse traversal keeps the
// most recent physical entries available first while comparing event timestamps.
type Measurement = Option<(Option<Time>, Value)>;
#[derive(Default)]
pub struct SessionCache {
    files: HashMap<PathBuf, (std::time::SystemTime, u64, Measurement)>,
}

fn scan_file(mut file: fs::File, newest: &mut Measurement, timed_out: impl Fn() -> bool) -> bool {
    const BLOCK: usize = 64 * 1024;
    const LINE_LIMIT: usize = 1024 * 1024;
    let Ok(mut offset) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    let mut block = vec![0; BLOCK];
    let mut line = Vec::new();
    let mut oversized = false;
    let mut consider = |line: &mut Vec<u8>| {
        line.reverse();
        if line.windows(13).any(|w| w == b"\"rate_limits\"")
            && let Ok(event) = serde_json::from_slice::<Value>(line)
        {
            let payload = &event["payload"];
            let limits = &payload["rate_limits"];
            if event["type"] == "event_msg"
                && payload["type"] == "token_count"
                && limits.is_object()
                && (limits["limit_id"].is_null() || limits["limit_id"] == "codex")
            {
                let stamp = iso(&event["timestamp"]);
                if newest.as_ref().is_none_or(|(t, _)| stamp > *t) {
                    *newest = Some((stamp, limits.clone()));
                }
            }
        }
        line.clear();
    };
    while offset > 0 && !timed_out() {
        let count = offset.min(BLOCK as u64) as usize;
        offset -= count as u64;
        if file.seek(SeekFrom::Start(offset)).is_err()
            || file.read_exact(&mut block[..count]).is_err()
        {
            return false;
        }
        for &byte in block[..count].iter().rev() {
            if byte == b'\n' {
                if !oversized {
                    consider(&mut line);
                }
                line.clear();
                oversized = false;
            } else if !oversized {
                if line.len() == LINE_LIMIT {
                    line.clear();
                    oversized = true;
                } else {
                    line.push(byte);
                }
            }
        }
    }
    if offset == 0 && !oversized {
        consider(&mut line);
    }
    offset == 0
}
fn scan_sessions(root: &Path, now: Time, cache: &mut SessionCache) -> Pool {
    let started = Instant::now();
    let timed_out = || started.elapsed() > Duration::from_secs(20);
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        if timed_out() {
            return unknown("codex", Error::Timeout);
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if timed_out() {
                    return unknown("codex", Error::Timeout);
                }
                if let Ok(kind) = entry.file_type() {
                    if kind.is_dir() {
                        dirs.push(entry.path());
                    } else if kind.is_file()
                        && entry.path().extension().is_some_and(|s| s == "jsonl")
                    {
                        files.push((
                            entry.metadata().and_then(|m| m.modified()).ok(),
                            entry.path(),
                        ));
                    }
                }
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    files.truncate(40);
    cache
        .files
        .retain(|path, _| files.iter().any(|(_, p)| p == path));
    let mut newest: Measurement = None;
    for (_, path) in files {
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        let Ok(metadata) = file.metadata() else {
            continue;
        };
        let mut found = None;
        if let Some((mtime, len, saved)) = cache.files.get(&path)
            && metadata.modified().ok() == Some(*mtime)
            && metadata.len() == *len
        {
            found = saved.clone();
        } else if scan_file(file, &mut found, timed_out)
            && let Ok(mtime) = metadata.modified()
        {
            cache
                .files
                .insert(path, (mtime, metadata.len(), found.clone()));
        }
        if let Some((stamp, limits)) = found
            && newest.as_ref().is_none_or(|(t, _)| stamp > *t)
        {
            newest = Some((stamp, limits));
        }
        if timed_out() {
            break;
        }
    }
    let Some((stamp, limits)) = newest else {
        return unknown(
            "codex",
            if timed_out() {
                Error::Timeout.to_string()
            } else {
                "no core rate_limits measurement".into()
            },
        );
    };
    let mut pool = Pool {
        key: "codex".into(),
        plan: plan(&limits["plan_type"]),
        ..Default::default()
    };
    for (key, label) in [("primary", "primary"), ("secondary", "weekly")] {
        let w = &limits[key];
        if w.is_object() {
            add_window(
                &mut pool,
                label,
                &w["used_percent"],
                w["resets_at"].as_f64().and_then(epoch),
                w["window_minutes"].as_f64(),
            );
        }
    }
    if pool.windows.len() < 2 {
        pool.warnings
            .push("latest core rate_limits fields are missing/empty".into());
    }
    measured_age(&mut pool, stamp, now);
    pool
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_line_and_zero_usage() {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("test-codex-bounded-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("events.jsonl");
        let event = r#"{"timestamp":"2026-12-19T19:59:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":0},"secondary":{"used_percent":0}}}}"#;
        let mut bytes = event.as_bytes().to_vec();
        bytes.push(b'\n');
        bytes.extend(std::iter::repeat_n(b'x', 1024 * 1024 + 10));
        bytes.extend_from_slice(b"\n{");
        fs::write(&path, bytes).unwrap();
        let now = "2026-12-19T20:00:00Z".parse().unwrap();
        let mut cache = SessionCache::default();
        for _ in 0..2 {
            let p = scan_sessions(&root, now, &mut cache);
            assert_eq!(p.windows[0].left(now), Some(100.0));
            assert_eq!(p.age, Some(1.0));
        }
        assert_eq!(cache.files.len(), 1);
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn latest_dated_event_survives_bad_final_line() {
        let now = "2026-12-19T20:00:00Z".parse().unwrap();
        let p = scan_sessions(
            Path::new("tests/ornekler/codex/sessions"),
            now,
            &mut SessionCache::default(),
        );
        assert_eq!(p.plan, "Plus");
        assert_eq!(p.age, Some(1.0));
        assert_eq!(p.windows[0].used, Some(45.0));
        assert_eq!(p.windows[1].length_minutes, Some(10080.0));
    }
    #[test]
    fn snapshot_rules() {
        let now = "2026-12-19T20:00:00Z".parse().unwrap();
        assert!(parse_snapshot(&Value::Null, None, now).is_none());
        let v = serde_json::json!({"snapshots":{"a":{"limitReached":true},"b":{}}});
        assert!(parse_snapshot(&v, None, now).unwrap().windows.is_empty());
        assert!(
            parse_snapshot(&v, Some("a"), now)
                .unwrap()
                .windows
                .is_empty()
        );
        let v = serde_json::json!({"snapshots":{"a":{"updatedAt":"2026-12-19T19:00:00Z","primaryWindow":{"usedPercent":20,"limitWindowSeconds":18000}}}});
        assert!(parse_snapshot(&v, None, now).unwrap().windows[0].unknown);
        let data: Value = read_json(Path::new("tests/ornekler/codex/snapshots.json")).unwrap();
        let mut source = Codex {
            sessions: "tests/ornekler/codex/sessions".into(),
            snapshots: "tests/ornekler/codex/snapshots.json".into(),
            account: None,
            cache: SessionCache::default(),
        };
        assert!(source.detect());
        assert_eq!(source.read_one(now).windows[0].used, Some(12.0));
        assert_eq!(parse_snapshot(&data, None, now).unwrap().age, Some(2.0));
        assert!(
            !Codex {
                sessions: "tests/ornekler/absent/sessions".into(),
                snapshots: "tests/ornekler/absent.json".into(),
                account: None,
                cache: SessionCache::default(),
            }
            .detect()
        );
    }
}
