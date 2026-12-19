use super::*;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    os::windows::fs::MetadataExt,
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
// Each rollout file is scanned backwards and the scan stops at the first
// (physically last) event that carries a valid timestamp. Across files the
// event with the newest timestamp wins.
type Measurement = Option<(Option<Time>, Pool)>;

fn measurement(limits: &Value) -> Pool {
    let mut pool = Pool {
        key: "codex".into(),
        plan: plan(&limits["plan_type"]).chars().take(200).collect(),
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
    pool
}
struct CachedFile {
    mtime: std::time::SystemTime,
    len: u64,
    // End of the last complete line; an appended region is scanned from here.
    complete_to: u64,
    boundary: u64,
    best: Measurement,
}
#[derive(Default)]
pub struct SessionCache {
    files: HashMap<PathBuf, CachedFile>,
}

// Keeps the physically later dated measurement of a file; undated events are
// only a fallback.
fn merge_measurement(newer: Measurement, older: Measurement) -> Measurement {
    match (&newer, &older) {
        (Some((Some(_), _)), _) => newer,
        (_, Some((Some(_), _))) => older,
        (Some(_), _) => newer,
        _ => older,
    }
}

// Scans `[start, end)` from the end towards `start`. Returns the end of the last
// complete line when the scan finished (or stopped at a dated event), `None`
// on a read error or timeout.
fn scan_range(
    file: &mut fs::File,
    start: u64,
    end: u64,
    newest: &mut Measurement,
    timed_out: &dyn Fn() -> bool,
) -> Option<u64> {
    const BLOCK: usize = 64 * 1024;
    const LINE_LIMIT: usize = 1024 * 1024;
    let mut offset = end;
    let mut block = vec![0; BLOCK];
    let mut line = Vec::new();
    let mut oversized = false;
    let mut complete_to = start;
    let mut seen_newline = false;
    let mut done = false;
    // Returns true when the line was a valid, dated rate_limits event.
    let mut consider = |line: &mut Vec<u8>| -> bool {
        line.reverse();
        let mut dated = false;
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
                    *newest = Some((stamp, measurement(limits)));
                }
                dated = stamp.is_some();
            }
        }
        line.clear();
        dated
    };
    'blocks: while offset > start && !timed_out() {
        let count = (offset - start).min(BLOCK as u64) as usize;
        offset -= count as u64;
        if file.seek(SeekFrom::Start(offset)).is_err()
            || file.read_exact(&mut block[..count]).is_err()
        {
            return None;
        }
        for (index, &byte) in block[..count].iter().enumerate().rev() {
            if byte == b'\n' {
                if !seen_newline {
                    seen_newline = true;
                    complete_to = offset + index as u64 + 1;
                }
                if !oversized && consider(&mut line) {
                    done = true;
                    break 'blocks;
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
    if !done && offset == start && !oversized && consider(&mut line) {
        done = true;
    }
    (done || offset == start).then_some(complete_to)
}
fn boundary(file: &mut fs::File, end: u64) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let start = end.saturating_sub(64);
    let mut bytes = [0; 64];
    let tail = &mut bytes[..(end - start) as usize];
    file.seek(SeekFrom::Start(start)).ok()?;
    file.read_exact(tail).ok()?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    tail.hash(&mut hash);
    Some(hash.finish())
}
fn scan_sessions(root: &Path, now: Time, cache: &mut SessionCache) -> Pool {
    let started = Instant::now();
    let timed_out = || started.elapsed() > Duration::from_secs(20);
    let mut files = Vec::new();
    const REPARSE_POINT: u32 = 0x400;
    const ENTRY_LIMIT: usize = 50_000;
    const FILE_LIMIT: usize = 10_000;
    const DEPTH_LIMIT: usize = 6;
    let mut visited = 0;
    let mut dirs = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        if timed_out() {
            return unknown("codex", Error::Timeout);
        }
        if !fs::symlink_metadata(&dir)
            .is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE_POINT == 0)
        {
            continue;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                visited += 1;
                if timed_out() {
                    return unknown("codex", Error::Timeout);
                }
                if visited > ENTRY_LIMIT || files.len() >= FILE_LIMIT {
                    return unknown("codex", "session scan limit reached");
                }
                if let Ok(meta) = fs::symlink_metadata(entry.path()) {
                    if meta.file_attributes() & REPARSE_POINT != 0 {
                        continue;
                    }
                    if meta.is_dir() && depth < DEPTH_LIMIT {
                        dirs.push((entry.path(), depth + 1));
                    } else if meta.is_file()
                        && entry.path().extension().is_some_and(|s| s == "jsonl")
                    {
                        files.push((meta.modified().ok(), entry.path()));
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
        if !fs::symlink_metadata(&path)
            .is_ok_and(|m| m.is_file() && m.file_attributes() & REPARSE_POINT == 0)
        {
            continue;
        }
        let Ok(mut file) = fs::File::open(&path) else {
            continue;
        };
        let Ok(metadata) = file.metadata() else {
            continue;
        };
        let (mtime, len) = (metadata.modified().ok(), metadata.len());
        let saved = cache
            .files
            .get(&path)
            .filter(|c| boundary(&mut file, c.complete_to) == Some(c.boundary))
            .map(|c| (c.mtime, c.len, c.complete_to, c.best.clone()));
        let mut found = None;
        // End of the last complete line when the cache entry must be (re)written.
        let mut update = None;
        match saved {
            Some((saved_mtime, saved_len, _, best))
                if Some(saved_mtime) == mtime && saved_len == len =>
            {
                found = best;
            }
            // The file only grew: scan just the appended part.
            Some((_, saved_len, from, best)) if len > saved_len && from <= saved_len => {
                update = scan_range(&mut file, from, len, &mut found, &timed_out);
                found = merge_measurement(found, best);
            }
            _ => {
                update = scan_range(&mut file, 0, len, &mut found, &timed_out);
            }
        }
        if let (Some(complete_to), Some(mtime)) = (update, mtime)
            && let Some(boundary) = boundary(&mut file, complete_to)
        {
            cache.files.insert(
                path,
                CachedFile {
                    mtime,
                    len,
                    complete_to,
                    boundary,
                    best: found.clone(),
                },
            );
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
    let Some((stamp, mut pool)) = newest else {
        return unknown(
            "codex",
            if timed_out() {
                Error::Timeout.to_string()
            } else {
                "no core rate_limits measurement".into()
            },
        );
    };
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
    fn event(stamp: &str, used: u32) -> String {
        format!(
            r#"{{"timestamp":"{stamp}","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":{used}}},"secondary":{{"used_percent":{used}}}}}}}}}"#
        )
    }
    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("test-codex-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }
    fn used(root: &Path, cache: &mut SessionCache) -> Option<f64> {
        let now = "2026-12-19T20:00:00Z".parse().unwrap();
        scan_sessions(root, now, cache)
            .windows
            .first()
            .and_then(|w| w.used)
    }
    #[test]
    fn appended_part_only_is_read_for_grown_file() {
        let root = temp_root("incremental");
        let path = root.join("events.jsonl");
        let first = format!(
            "{}\n{}\n",
            event("2026-12-19T19:50:00Z", 10),
            event("2026-12-19T19:55:00Z", 20)
        );
        fs::write(&path, &first).unwrap();
        let mut cache = SessionCache::default();
        assert_eq!(used(&root, &mut cache), Some(20.0));
        assert_eq!(cache.files[&path].complete_to, first.len() as u64);
        // An unchanged committed boundary permits incremental reading.
        let mut bytes = first.into_bytes();
        bytes.extend_from_slice(b"{\"not an event\":true}\n");
        fs::write(&path, &bytes).unwrap();
        assert_eq!(used(&root, &mut cache), Some(20.0));
        // A dated event in the appended part replaces the cached one.
        bytes.extend_from_slice(event("2026-12-19T19:58:00Z", 30).as_bytes());
        bytes.push(b'\n');
        fs::write(&path, &bytes).unwrap();
        assert_eq!(used(&root, &mut cache), Some(30.0));
        // A longer replacement with a different committed boundary invalidates the cache.
        let replacement = format!(
            "{}\n{}\n",
            event("2026-12-19T19:41:00Z", 5),
            "x".repeat(bytes.len())
        );
        fs::write(&path, replacement).unwrap();
        assert_eq!(used(&root, &mut cache), Some(5.0));
        // A shrunk or rewritten file is scanned in full again.
        fs::write(&path, format!("{}\n", event("2026-12-19T19:41:00Z", 5))).unwrap();
        assert_eq!(used(&root, &mut cache), Some(5.0));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn partial_last_line_is_completed_by_the_next_scan() {
        let root = temp_root("partial");
        let path = root.join("events.jsonl");
        let full = event("2026-12-19T19:55:00Z", 40);
        let (head, tail) = full.split_at(full.len() / 2);
        let first = format!("{}\n{head}", event("2026-12-19T19:50:00Z", 10));
        fs::write(&path, &first).unwrap();
        let mut cache = SessionCache::default();
        assert_eq!(used(&root, &mut cache), Some(10.0));
        fs::write(&path, format!("{first}{tail}\n")).unwrap();
        assert_eq!(used(&root, &mut cache), Some(40.0));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn stops_at_first_dated_event_and_newest_stamp_wins_across_files() {
        let root = temp_root("files");
        // Physically last dated event of a file is its measurement.
        fs::write(
            root.join("c.jsonl"),
            format!(
                "{}\n{}\n{{\n",
                event("2026-12-19T19:58:00Z", 99),
                event("2026-12-19T19:20:00Z", 5)
            ),
        )
        .unwrap();
        let mut file = fs::File::open(root.join("c.jsonl")).unwrap();
        let len = file.metadata().unwrap().len();
        let mut found = None;
        assert!(scan_range(&mut file, 0, len, &mut found, &|| false).is_some());
        assert_eq!(found.unwrap().1.windows[0].used, Some(5.0));
        drop(file);
        fs::remove_file(root.join("c.jsonl")).unwrap();
        // Across files the event with the newest timestamp wins, whatever the file order.
        fs::write(
            root.join("a.jsonl"),
            format!(
                "{}\n{}\n",
                event("2026-12-19T19:30:00Z", 11),
                event("2026-12-19T19:50:00Z", 22)
            ),
        )
        .unwrap();
        fs::write(
            root.join("b.jsonl"),
            format!("{}\n{{\n", event("2026-12-19T19:40:00Z", 33)),
        )
        .unwrap();
        assert_eq!(used(&root, &mut SessionCache::default()), Some(22.0));
        fs::remove_dir_all(root).unwrap();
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
