use chrono::{DateTime, Months, Utc};
use serde_json::Value;

pub const KNOWN: [&str; 5] = ["claude", "codex", "antigravity", "copilot", "meshy"];
pub type Time = DateTime<Utc>;

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub pools: Vec<Pool>,
    pub measured: Option<Time>,
    /// Application-level warnings (i18n keys) drawn at the top of the panel.
    pub app_notes: Vec<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub struct Pool {
    pub key: String,
    pub plan: String,
    pub age: Option<f64>,
    pub observed: Option<Time>,
    pub warnings: Vec<String>,
    pub windows: Vec<Window>,
}

#[derive(Clone, Debug, Default)]
pub struct Window {
    pub name: String,
    pub used: Option<f64>,
    pub reset: Option<Time>,
    pub remaining: Option<f64>,
    pub entitlement: Option<f64>,
    pub length_minutes: Option<f64>,
    pub unlimited: bool,
    pub unknown: bool,
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
fn bad_warning(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    [
        "stale",
        "window expired",
        "live fetch failed",
        "current quota is unknown",
        "current windows are unknown",
        "quota unknown",
    ]
    .iter()
    .any(|p| s.contains(p))
}
pub fn pool_name(key: &str) -> &str {
    match key {
        "claude" => "Claude",
        "codex" => "Codex (ChatGPT)",
        "antigravity" => "Gemini (Antigravity)",
        "copilot" => "Copilot",
        "meshy" => "Meshy",
        _ => key,
    }
}
pub fn short_name(key: &str) -> &str {
    match key {
        "codex" => "Codex",
        "antigravity" => "Gemini",
        "meshy" => "Meshy",
        _ => pool_name(key),
    }
}
pub fn empty(now: Option<Time>) -> Snapshot {
    Snapshot {
        measured: now,
        app_notes: Vec::new(),
        pools: KNOWN
            .iter()
            .map(|key| Pool {
                key: (*key).into(),
                ..Default::default()
            })
            .collect(),
    }
}
pub fn parse(json: &str, now: Time) -> anyhow::Result<Snapshot> {
    let root: Value = serde_json::from_str(json)?;
    let map = root
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Geçersiz veri biçimi"))?;
    let mut result = empty(Some(now));
    result.pools.extend(
        map.keys()
            .filter(|k| {
                !KNOWN.contains(&k.as_str()) && *k != "_ornek_zamani" && *k != "_ornek_gecmis"
            })
            .map(|key| Pool {
                key: key.clone(),
                ..Default::default()
            }),
    );
    for pool in &mut result.pools {
        let Some(v) = map.get(&pool.key).filter(|v| v.is_object()) else {
            continue;
        };
        pool.plan = match v["plan"].as_str().unwrap_or_default() {
            "max" => "Max".into(),
            "plus" => "Plus".into(),
            "pro" => "Pro".into(),
            p => p.to_owned(),
        };
        pool.age = v["age_minutes"].as_f64().filter(|n| *n >= 0.0);
        let warnings = strings(&v["warnings"]);
        let pool_unknown =
            v["stale"].as_bool() == Some(true) || v["expired"].as_bool() == Some(true);
        pool.warnings = warnings.clone();
        if let Some(windows) = v["windows"].as_array() {
            for w in windows {
                let Some(name) = w["name"].as_str() else {
                    continue;
                };
                let used = w["used_percent"]
                    .as_f64()
                    .filter(|n| (0.0..=100.0).contains(n));
                let remaining = w["remaining"].as_f64().filter(|n| *n >= 0.0);
                let entitlement = w["entitlement"].as_f64();
                let unlimited = w["unlimited"].as_bool() == Some(true);
                let credit_balance = pool.key == "meshy"
                    && w["used_percent"].is_null()
                    && entitlement.is_none()
                    && remaining.is_some();
                let reset = w["resets_at"]
                    .as_str()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|t| t.with_timezone(&Utc));
                let window_warnings = strings(&w["warnings"]);
                let targeted_or_global = warnings.iter().any(|warning| {
                    if !bad_warning(warning) {
                        return false;
                    }
                    let lower = warning.to_ascii_lowercase();
                    if let Some((label, _)) = lower.split_once(" window expired")
                        && windows.iter().any(|other| {
                            other["name"]
                                .as_str()
                                .is_some_and(|other_name| other_name.eq_ignore_ascii_case(label))
                        })
                    {
                        return name.eq_ignore_ascii_case(label);
                    }
                    true
                });
                let unknown = pool_unknown
                    || targeted_or_global
                    || (used.is_none() && !unlimited && !credit_balance)
                    || w["stale"].as_bool() == Some(true)
                    || w["expired"].as_bool() == Some(true)
                    || reset.is_some_and(|t| t <= now)
                    || (!w["resets_at"].is_null() && reset.is_none())
                    || window_warnings.iter().any(|s| bad_warning(s));
                pool.warnings.extend(window_warnings);
                pool.windows.push(Window {
                    name: name.into(),
                    used,
                    reset,
                    remaining,
                    entitlement,
                    length_minutes: w["length_minutes"].as_f64(),
                    unlimited,
                    unknown,
                });
            }
        }
        // This parser consumes exported observations; native provider measurements
        // bypass it and retain real zero usage.
        if ["claude", "codex"].contains(&pool.key.as_str()) {
            crate::providers::reject_all_zero(pool);
        }
    }
    Ok(result)
}
impl Window {
    pub fn known(&self, now: Time) -> bool {
        !self.unknown && self.reset.is_none_or(|t| t > now)
    }
    pub fn left(&self, now: Time) -> Option<f64> {
        if !self.known(now) || self.unlimited {
            None
        } else {
            self.used.map(|u| 100.0 - u)
        }
    }
    pub fn credit_balance(&self, now: Time) -> Option<f64> {
        if self.known(now) && !self.unlimited && self.entitlement.is_none() && self.used.is_none() {
            self.remaining
        } else {
            None
        }
    }
    pub fn extra(&self) -> bool {
        self.name.eq_ignore_ascii_case("extra usage") && self.reset.is_none()
    }
    pub fn label(&self) -> String {
        crate::i18n::label(self)
    }
    pub fn length(&self) -> Option<f64> {
        if let Some(minutes) = self.length_minutes.filter(|n| *n > 0.0) {
            return Some(minutes * 60.0);
        }
        let name = self.name.to_ascii_lowercase();
        if name.contains("5-hour") {
            Some(18_000.0)
        } else if name.contains("7-day") || name.contains("weekly") {
            Some(604_800.0)
        } else if name.contains("monthly") {
            let end = self.reset?;
            Some((end - end.checked_sub_months(Months::new(1))?).num_seconds() as f64)
        } else {
            None
        }
    }
    pub fn elapsed(&self, now: Time) -> Option<f64> {
        let remaining = (self.reset? - now).num_seconds() as f64 / self.length()?;
        Some(1.0 - remaining.clamp(0.0, 1.0))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Full,
    Balanced,
    Eco,
    Unknown,
}
impl Mode {
    pub fn label(self) -> &'static str {
        crate::i18n::mode(self)
    }
}
impl Pool {
    pub fn narrowest(&self, now: Time) -> Option<&Window> {
        self.windows
            .iter()
            .filter(|w| !w.extra() && w.left(now).is_some())
            .min_by(|a, b| a.left(now).unwrap().total_cmp(&b.left(now).unwrap()))
    }
    pub fn mode(&self, now: Time) -> Mode {
        let mut pace: Option<f64> = None;
        for w in &self.windows {
            if w.extra() || w.length().is_none() {
                continue;
            }
            let Some(left) = w.left(now) else {
                continue;
            };
            if left <= 10.0 {
                return Mode::Eco;
            }
            if let Some(elapsed) = w.elapsed(now) {
                let ratio = (left / 100.0) / (1.0 - elapsed);
                pace = Some(pace.map_or(ratio, |p| p.min(ratio)));
            }
        }
        match pace {
            Some(p) if p < 0.5 => Mode::Eco,
            Some(p) if p < 1.0 => Mode::Balanced,
            Some(_) => Mode::Full,
            None => Mode::Unknown,
        }
    }
}
pub fn truncate_utf16(s: &str, limit: usize) -> String {
    let mut remaining = limit;
    s.chars()
        .take_while(|c| {
            if c.len_utf16() > remaining {
                false
            } else {
                remaining -= c.len_utf16();
                true
            }
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{clock, duration, reset_label, tooltip, warning as translate_warning};
    use chrono::Local;
    fn now() -> Time {
        "2026-12-19T20:00:00Z".parse().unwrap()
    }
    fn pool(s: &str) -> Pool {
        parse(s, now()).unwrap().pools.remove(0)
    }
    #[test]
    fn parse_full() {
        let s = parse(include_str!("../tests/ornekler/ornek-tam.json"), now()).unwrap();
        assert_eq!(s.pools.len(), 6);
        assert_eq!(s.pools[0].windows.len(), 3);
        assert_eq!(s.pools[1].plan, "Plus");
        assert_eq!(s.pools[2].windows[0].label(), "Gemini 5 saatlik");
        assert_eq!(s.pools[3].windows[0].remaining, Some(60.0));
        assert_eq!(s.pools[4].windows[0].left(now()), None);
        assert_eq!(s.pools[4].windows[0].credit_balance(now()), Some(439.0));
        assert_eq!(s.pools[5].windows[0].label(), "Argon haftalık");
    }
    #[test]
    fn missing_invalid() {
        let s = parse(
            include_str!("../tests/ornekler/ornek-eksik-bozuk.json"),
            now(),
        )
        .unwrap();
        assert!(s.pools[0].windows.is_empty());
        assert_eq!(s.pools[1].windows[0].left(now()), None);
        assert_eq!(s.pools[1].windows[1].left(now()), Some(76.0));
        assert!(s.pools[2].windows.is_empty());
    }
    #[test]
    fn unknown_rules() {
        for s in [
            r#"{"claude":{"stale":true,"windows":[{"name":"x","used_percent":50}]}}"#,
            r#"{"claude":{"windows":[{"name":"x","stale":true,"used_percent":50}]}}"#,
            r#"{"claude":{"windows":[{"name":"x","used_percent":50,"expired":true}]}}"#,
            r#"{"claude":{"windows":[{"name":"x","used_percent":50,"resets_at":"2026-12-19T19:59:59Z"}]}}"#,
            r#"{"claude":{"windows":[{"name":"x","used_percent":0},{"name":"y","used_percent":0}]}}"#,
            r#"{"claude":{"warnings":["live fetch failed"],"windows":[{"name":"x","used_percent":35}]}}"#,
            r#"{"claude":{"windows":[{"name":"x","used_percent":35,"warnings":["window expired"]}]}}"#,
            r#"{"claude":{"warnings":["snapshot stale"],"windows":[{"name":"x","used_percent":35}]}}"#,
        ] {
            assert!(pool(s).narrowest(now()).is_none(), "{s}");
        }
        assert_eq!(
            translate_warning("claude", "active account not verified"),
            "Etkin hesap doğrulanamadı; oturum ölçümü kullanılıyor"
        );
    }
    #[test]
    fn window_specific_warning() {
        let p = pool(
            r#"{"claude":{"warnings":["5-hour window expired -- current quota is unknown"],"windows":[{"name":"5-hour","used_percent":60},{"name":"7-day","used_percent":25}]}}"#,
        );
        assert_eq!(p.windows[0].left(now()), None);
        assert_eq!(p.windows[1].left(now()), Some(75.0));
    }
    #[test]
    fn pace_and_narrowest() {
        let mut p = pool(
            r#"{"claude":{"windows":[{"name":"5-hour","used_percent":22,"resets_at":"2026-12-19T23:00:00Z"},{"name":"weekly","used_percent":50,"resets_at":"2026-12-21T20:00:00Z"}]}}"#,
        );
        assert_eq!(p.narrowest(now()).unwrap().name, "weekly");
        assert_eq!(p.mode(now()), Mode::Full);
        p.windows[0].used = Some(50.0);
        assert_eq!(p.mode(now()), Mode::Balanced);
        p.windows[0].used = Some(80.0);
        assert_eq!(p.mode(now()), Mode::Eco);
        p.windows[0].used = Some(90.0);
        assert_eq!(p.mode(now()), Mode::Eco);
        p.windows[0].reset = None;
        assert_eq!(p.mode(now()), Mode::Eco);
    }
    #[test]
    fn mode_ignores_unknown_windows() {
        let mut p = pool(
            r#"{"claude":{"windows":[{"name":"5-hour","used_percent":22,"resets_at":"2026-12-19T23:00:00Z"},{"name":"weekly","used_percent":99,"resets_at":"2026-12-24T20:00:00Z","stale":true}]}}"#,
        );
        assert_eq!(p.mode(now()), Mode::Full);
        p.windows[0].unknown = true;
        assert_eq!(p.mode(now()), Mode::Unknown);
    }
    #[test]
    fn time_formats_lengths() {
        assert_eq!(duration(11160), "3 sa 6 dk");
        assert_eq!(duration(435600), "5 gün 1 sa");
        use chrono::{Datelike, Timelike};
        let local = now().with_timezone(&Local);
        assert_eq!(
            clock(now()),
            format!("{:02}:{:02}", local.hour(), local.minute())
        );
        let later: Time = "2026-12-24T12:00:00Z".parse().unwrap();
        let local = later.with_timezone(&Local);
        assert_eq!(
            reset_label(later, now()),
            format!(
                "{} Ara {:02}:{:02}",
                local.day(),
                local.hour(),
                local.minute()
            )
        );
        let mut w = Window {
            name: "premium (monthly)".into(),
            reset: Some("2027-03-01T00:00:00Z".parse().unwrap()),
            ..Default::default()
        };
        assert_eq!(w.length(), Some(28.0 * 86400.0));
        w.name = "Argon 7-day".into();
        assert_eq!(w.length(), Some(604800.0));
        w.name = "5-hour".into();
        assert_eq!(w.length(), Some(18000.0));
        w.name = "extra usage".into();
        assert_eq!(w.length(), None);
    }
    #[test]
    fn tooltip_limit() {
        let p = Pool {
            key: "claude".into(),
            windows: vec![Window {
                name: "🧪".repeat(200),
                used: Some(50.0),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(tooltip(&p, now(), false).encode_utf16().count() <= 127);
    }
    #[test]
    fn tooltip_leaves_out_extra_usage() {
        let p = Pool {
            key: "claude".into(),
            windows: vec![
                Window {
                    name: "5-hour".into(),
                    used: Some(40.0),
                    ..Default::default()
                },
                Window {
                    name: "extra usage".into(),
                    used: Some(0.0),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let text = tooltip(&p, now(), false);
        assert!(text.contains("60"));
        assert!(!text.contains("100"));
    }
}
