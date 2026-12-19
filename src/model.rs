use chrono::{DateTime, Local, Months, Utc};
use serde_json::Value;

pub const KNOWN: [&str; 5] = ["claude", "codex", "antigravity", "copilot", "meshy"];
pub type Time = DateTime<Utc>;

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub pools: Vec<Pool>,
    pub measured: Option<Time>,
}

#[derive(Clone, Debug, Default)]
pub struct Pool {
    pub key: String,
    pub plan: String,
    pub age: Option<f64>,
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
pub fn translate_warning(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    if lower.contains("active account not verified") {
        "Etkin hesap doğrulanamadı; oturum ölçümü kullanılıyor".into()
    } else if lower.contains("live fetch failed") {
        "Canlı veri alınamadı".into()
    } else if lower.contains("window expired") {
        let name = lower
            .split_once(" window expired")
            .map(|(name, _)| name)
            .unwrap_or_default();
        if name.is_empty() {
            "Limit penceresinin süresi doldu".into()
        } else {
            let window = Window {
                name: s[..name.len()].into(),
                ..Default::default()
            };
            format!("{} limit penceresinin süresi doldu", window.label())
        }
    } else if lower.contains("stale") {
        "Veri güncelliğini yitirdi".into()
    } else if lower.contains("could not read cache") {
        "Önbellek okunamadı".into()
    } else if lower.contains("no cachedusageutilization") {
        "Önbellekte kullanım ölçümü bulunamadı; /usage hiç çalışmamış olabilir".into()
    } else if lower.contains("multiple codexbar accounts") {
        "Birden fazla CodexBar hesabı var; etkin hesap seçilemedi".into()
    } else if lower.contains("limitreached sentinel") {
        "LimitReached bildirimi ölçülmüş bir yüzde içermiyor".into()
    } else if lower.contains("codexbar fetch failed") {
        "CodexBar verisi alınamadı; güncel limit bilinmiyor".into()
    } else if lower.contains("one core window is missing") {
        "Ana limit pencerelerinden biri eksik; havuzun tamamı ölçülemedi".into()
    } else if lower.contains("selected codexbar account unavailable") {
        "Seçili CodexBar hesabına erişilemedi; oturum ölçümü devre dışı".into()
    } else if lower.contains("no core rate_limits measurement")
        || lower.contains("latest core rate_limits fields")
    {
        "Oturum dosyalarında geçerli limit ölçümü bulunamadı".into()
    } else if lower.contains("no meshy key") {
        "Meshy erişim anahtarı veri kaynağında bulunamadı".into()
    } else if lower.contains("meshy balance unreachable") {
        "Meshy kredi bakiyesi alınamadı".into()
    } else if lower.contains("agy not found") {
        "Antigravity agy komutu bulunamadı".into()
    } else if lower.contains("agy /usage did not return success")
        || lower.contains("agy /usage failed")
    {
        "Antigravity kullanım verisi alınamadı".into()
    } else if lower.contains("agy /usage was not handled") {
        "Antigravity /usage komutunu tanımadı; yanıt yok sayıldı".into()
    } else if lower.contains("agy /usage returned no known gemini buckets") {
        "Antigravity yanıtında bilinen Gemini limitleri bulunamadı".into()
    } else if lower == "gh not found" {
        "GitHub CLI bulunamadı".into()
    } else if lower.contains("gh token for the copilot account unavailable") {
        "Copilot hesabına erişilemedi".into()
    } else if lower.contains("gh api copilot_internal/user failed")
        || lower.contains("copilot quota failed")
    {
        "Copilot kullanım verisi alınamadı".into()
    } else if lower.contains("copilot premium quota fields missing") {
        "Copilot premium limit alanları eksik veya geçersiz".into()
    } else {
        s.to_owned()
    }
}
pub fn pool_name(key: &str) -> &str {
    match key {
        "claude" => "Claude",
        "codex" => "Codex (ChatGPT)",
        "antigravity" => "Gemini (Antigravity)",
        "copilot" => "Copilot",
        "meshy" => "Meshy 3B",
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
            p => p.replace(" credits", " kredi"),
        };
        pool.age = v["age_minutes"].as_f64().filter(|n| *n >= 0.0);
        let warnings = strings(&v["warnings"]);
        let pool_unknown =
            v["stale"].as_bool() == Some(true) || v["expired"].as_bool() == Some(true);
        pool.warnings = warnings.iter().map(|s| translate_warning(s)).collect();
        if let Some(windows) = v["windows"].as_array() {
            for w in windows {
                let Some(name) = w["name"].as_str() else {
                    continue;
                };
                let used = w["used_percent"]
                    .as_f64()
                    .filter(|n| (0.0..=100.0).contains(n));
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
                    || used.is_none()
                    || w["stale"].as_bool() == Some(true)
                    || w["expired"].as_bool() == Some(true)
                    || reset.is_some_and(|t| t <= now)
                    || (!w["resets_at"].is_null() && reset.is_none())
                    || window_warnings.iter().any(|s| bad_warning(s));
                pool.warnings
                    .extend(window_warnings.iter().map(|s| translate_warning(s)));
                pool.windows.push(Window {
                    name: name.into(),
                    used,
                    reset,
                    remaining: w["remaining"].as_f64(),
                    entitlement: w["entitlement"].as_f64(),
                    unknown,
                });
            }
        }
        if pool.key != "meshy" && pool.windows.iter().all(|w| w.used == Some(0.0)) {
            for w in &mut pool.windows {
                w.unknown = true;
            }
        }
    }
    Ok(result)
}
impl Window {
    pub fn left(&self, now: Time) -> Option<f64> {
        if self.unknown || self.reset.is_some_and(|t| t <= now) {
            None
        } else {
            self.used.map(|u| 100.0 - u)
        }
    }
    pub fn extra(&self) -> bool {
        self.name.eq_ignore_ascii_case("extra usage") && self.reset.is_none()
    }
    pub fn label(&self) -> String {
        let low = self.name.to_ascii_lowercase();
        if low == "extra usage" {
            "Ek kullanım".into()
        } else if low == "credits used" {
            "Kredi".into()
        } else if low.contains("monthly") {
            if low.contains("premium") {
                "Aylık premium".into()
            } else {
                self.name.replace("monthly", "aylık")
            }
        } else if low == "5-hour" || low == "primary (5-hour)" {
            "5 saatlik".into()
        } else if low == "7-day" || low == "weekly (7-day)" || low == "weekly" {
            "Haftalık".into()
        } else {
            self.name
                .replace("5-hour", "5 saatlik")
                .replace("7-day", "haftalık")
                .replace("weekly", "haftalık")
        }
    }
    pub fn length(&self) -> Option<f64> {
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
        match self {
            Self::Full => "Tam",
            Self::Balanced => "Dengeli",
            Self::Eco => "Eko",
            Self::Unknown => "Dengeli?",
        }
    }
}
impl Pool {
    pub fn narrowest(&self, now: Time) -> Option<&Window> {
        self.windows
            .iter()
            .filter(|w| w.left(now).is_some())
            .min_by(|a, b| a.left(now).unwrap().total_cmp(&b.left(now).unwrap()))
    }
    pub fn mode(&self, now: Time) -> Mode {
        let mut pace: Option<f64> = None;
        let mut unknown = false;
        for w in &self.windows {
            if w.extra() || w.length().is_none() {
                continue;
            }
            let Some(left) = w.left(now) else {
                unknown = true;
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
            _ if unknown => Mode::Unknown,
            Some(p) if p < 1.0 => Mode::Balanced,
            Some(_) => Mode::Full,
            None => Mode::Unknown,
        }
    }
}
pub fn duration(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    let days = minutes / 1440;
    let hours = minutes / 60 % 24;
    let mins = minutes % 60;
    if days > 0 {
        if hours > 0 {
            format!("{days} gün {hours} sa")
        } else {
            format!("{days} gün")
        }
    } else if hours > 0 {
        if mins > 0 {
            format!("{hours} sa {mins} dk")
        } else {
            format!("{hours} sa")
        }
    } else {
        format!("{mins} dk")
    }
}
pub fn clock(t: Time) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}
pub fn reset_label(t: Time, now: Time) -> String {
    use chrono::Datelike;
    let local = t.with_timezone(&Local);
    if (t - now).num_seconds() < 86400 {
        clock(t)
    } else {
        format!(
            "{} {} {}",
            local.day(),
            [
                "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara"
            ][local.month0() as usize],
            clock(t)
        )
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
pub fn tooltip(pool: &Pool, now: Time, initial: bool) -> String {
    let mut s = short_name(&pool.key).to_owned();
    if initial {
        s.push_str(" · …");
    } else if pool.windows.is_empty() {
        s.push_str(" · bilinmiyor");
    }
    for w in &pool.windows {
        if initial {
            break;
        }
        let label = if w.label() == "5 saatlik" {
            "5 saat".into()
        } else {
            w.label()
        };
        s.push_str(&format!(" · {label}"));
        if let Some(left) = w.left(now) {
            s.push_str(&format!(" %{left:.0}"));
            if let Some(t) = w.reset {
                s.push_str(&format!(" ({})", duration((t - now).num_seconds())));
            }
        } else {
            s.push_str(" bilinmiyor");
        }
    }
    truncate_utf16(&s, 127)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(s.pools[4].windows[0].left(now()), Some(100.0));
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
            translate_warning("active account not verified"),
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
}
