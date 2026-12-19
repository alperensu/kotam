use super::*;
use std::{
    fs,
    io::{BufRead, BufReader},
    time::Instant,
};

pub struct Codex {
    pub sessions: PathBuf,
    pub snapshots: PathBuf,
    pub account: Option<String>,
}
impl Provider for Codex {
    fn key(&self) -> &str {
        "codex"
    }
    fn detect(&self) -> bool {
        self.sessions.parent().is_some_and(Path::is_dir) || self.snapshots.is_file()
    }
    fn interval(&self) -> Duration {
        Duration::ZERO
    }
    fn read(&mut self, _: &dyn Io, now: Time) -> Vec<Pool> {
        vec![self.read_one(now)]
    }
}
impl Codex {
    fn read_one(&self, now: Time) -> Pool {
        if let Ok(data) = read_json(&self.snapshots)
            && let Some(pool) = parse_snapshot(&data, self.account.as_deref(), now)
        {
            return pool;
        }
        if self.account.is_some() {
            return unknown("codex", "selected CodexBar account unavailable");
        }
        let mut pool = scan_sessions(&self.sessions, now);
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
        Some(m) if m >= 1440.0 => format!("{label} ({}-day)", m / 1440.0),
        Some(m) => format!("{label} ({}-hour)", m / 60.0),
        None => label.into(),
    };
    let mut w = window(name, percent(used), reset);
    w.length_minutes = minutes;
    pool.windows.push(w);
}
fn scan_sessions(root: &Path, now: Time) -> Pool {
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
    let mut newest: Option<(Option<Time>, Value)> = None;
    for (_, path) in files.into_iter().take(40) {
        let Ok(file) = fs::File::open(path) else {
            continue;
        };
        for line in BufReader::new(file).lines() {
            if timed_out() {
                return unknown("codex", Error::Timeout);
            }
            let Ok(line) = line else { continue };
            if !line.contains("\"rate_limits\"") {
                continue;
            }
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let payload = &event["payload"];
            let limits = &payload["rate_limits"];
            if event["type"] != "event_msg"
                || payload["type"] != "token_count"
                || !limits.is_object()
                || (!limits["limit_id"].is_null() && limits["limit_id"] != "codex")
            {
                continue;
            }
            let stamp = iso(&event["timestamp"]);
            if newest.as_ref().is_none_or(|(t, _)| stamp >= *t) {
                newest = Some((stamp, limits.clone()));
            }
        }
    }
    let Some((stamp, limits)) = newest else {
        return unknown("codex", "no core rate_limits measurement");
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
    reject_all_zero(&mut pool);
    measured_age(&mut pool, stamp, now);
    pool
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latest_dated_event_survives_bad_final_line() {
        let now = "2026-12-19T20:00:00Z".parse().unwrap();
        let p = scan_sessions(Path::new("tests/ornekler/codex/sessions"), now);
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
        let data = read_json(Path::new("tests/ornekler/codex/snapshots.json")).unwrap();
        let source = Codex {
            sessions: "tests/ornekler/codex/sessions".into(),
            snapshots: "tests/ornekler/codex/snapshots.json".into(),
            account: None,
        };
        assert!(source.detect());
        assert_eq!(source.read_one(now).windows[0].used, Some(12.0));
        assert_eq!(parse_snapshot(&data, None, now).unwrap().age, Some(2.0));
        assert!(
            !Codex {
                sessions: "tests/ornekler/absent/sessions".into(),
                snapshots: "tests/ornekler/absent.json".into(),
                account: None
            }
            .detect()
        );
    }
}
