use crate::model::{Mode, Pool, Time, Window};
use chrono::{Datelike, Local};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Tr,
    En,
}
static TURKISH: AtomicBool = AtomicBool::new(true);
pub fn select(setting: &str, ui_language: u16) -> Lang {
    match setting {
        "tr" => Lang::Tr,
        "en" => Lang::En,
        _ if ui_language & 0x03ff == 0x1f => Lang::Tr,
        _ => Lang::En,
    }
}
pub fn install(setting: &str) {
    let lang = select(setting, unsafe {
        windows::Win32::Globalization::GetUserDefaultUILanguage()
    });
    TURKISH.store(lang == Lang::Tr, Ordering::Relaxed);
}
pub fn current() -> Lang {
    if TURKISH.load(Ordering::Relaxed) {
        Lang::Tr
    } else {
        Lang::En
    }
}
impl Lang {
    fn pair(self, tr: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Tr => tr,
            Self::En => en,
        }
    }
    pub fn duration(self, seconds: i64) -> String {
        if seconds < 60 {
            return self.pair("1 dk'dan az", "<1m").into();
        }
        let minutes = seconds / 60;
        let (days, hours, mins) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
        let day = self.pair(" gün", "d");
        let hour = self.pair(" sa", "h");
        let minute = self.pair(" dk", "m");
        if days > 0 {
            if hours > 0 {
                format!("{days}{day} {hours}{hour}")
            } else {
                format!("{days}{day}")
            }
        } else if hours > 0 {
            if mins > 0 {
                format!("{hours}{hour} {mins}{minute}")
            } else {
                format!("{hours}{hour}")
            }
        } else {
            format!("{mins}{minute}")
        }
    }
    pub fn reset_label(self, t: Time, now: Time) -> String {
        let local = t.with_timezone(&Local);
        if (t - now).num_seconds() < 86400 {
            return format!("{} · {}", clock(t), self.duration((t - now).num_seconds()));
        }
        let months = match self {
            Self::Tr => [
                "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
            ],
            Self::En => [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ],
        };
        let month = months[local.month0() as usize];
        let day = local.day();
        match self {
            Self::Tr => format!("{day} {month} {}", clock(t)),
            Self::En => format!("{month} {day} {}", clock(t)),
        }
    }
}
pub fn t(key: &str) -> &'static str {
    let (tr, en) = match key {
        "settings_corrupt" => (
            "Ayarlar okunamadı; bozuk dosya yedeklendi, varsayılanlar kullanılıyor.",
            "Settings could not be read; backed up the invalid file and using defaults.",
        ),
        "settings_reload_failed" => (
            "Ayarlar okunamadı; son geçerli ayarlar kullanılıyor. Dosyayı düzeltince yeniden yüklenir.",
            "Settings could not be read; using the last valid settings. They reload once the file is fixed.",
        ),
        "meshy_credit_invalid" => (
            "meshy_aylik_kredi 0 ile 1 000 000 000 arasında olmalı; yok sayıldı.",
            "meshy_aylik_kredi must be above 0 and at most 1,000,000,000; it was ignored.",
        ),
        "empty_custom" => (
            "Boş adlı özel sağlayıcı reddedildi.",
            "Custom provider with an empty name was rejected.",
        ),
        "custom_limit" => (
            "En fazla 20 özel havuz desteklenir.",
            "Up to 20 custom pools are supported.",
        ),
        "open" => ("Ayrıntıları aç", "Open details"),
        "refresh_now" => ("Şimdi yenile", "Refresh now"),
        "tray" => ("Tepside ayrı simge göster", "Separate tray icons"),
        "widget" => ("Görev çubuğu göstergesi", "Taskbar widget"),
        "widget_pools" => ("Göstergede gösterilenler", "Shown in widget"),
        "widget_fallback" => (
            "Görev çubuğu göstergesi açılamadı; kota simgeleri tepside gösteriliyor.",
            "Taskbar widget unavailable; quota icons are shown in the tray.",
        ),
        "interval" => ("Yenileme aralığı", "Refresh interval"),
        "notices" => ("Uyarı bildirimleri", "Quota notifications"),
        "autostart" => ("Windows açılınca başlat", "Start with Windows"),
        "settings" => ("Ayar dosyasını aç", "Open settings file"),
        "quit" => ("Çıkış", "Exit"),
        "language" => ("Dil / Language", "Language / Dil"),
        "auto" => ("Otomatik", "Automatic"),
        "absent" => ("Algılanmadı", "Not detected"),
        "unknown" => ("bilinmiyor", "unknown"),
        "unlimited" => ("Sınırsız", "Unlimited"),
        "waiting" => ("Yeni ölçüm bekleniyor", "Waiting for new measurement"),
        "no_data" => ("Veri alınamadı", "Data unavailable"),
        "waiting_data" => ("Veri bekleniyor", "Waiting for data"),
        "settings_short" => ("Ayarlar", "Settings"),
        "refresh" => ("Yenile", "Refresh"),
        "refreshing" => ("Yenileniyor…", "Refreshing…"),
        "trend" => (
            "Son 24 saat · en dar pencere",
            "Last 24 hours · tightest window",
        ),
        "legend" => (
            "Çizgi: eşit harcamada olması gereken kalan",
            "Line: expected remaining at an even pace",
        ),
        "empty" => (
            "Desteklenen bir yapay zeka aracı bulunamadı",
            "No supported AI tool was detected",
        ),
        "supported" => (
            "Claude Code, Codex, Antigravity, GitHub Copilot (gh), Meshy",
            "Claude Code, Codex, Antigravity, GitHub Copilot (gh), Meshy",
        ),
        "custom" => (
            "Ayar dosyasından özel komut ekleyebilirsiniz",
            "You can add a custom command in the settings file",
        ),
        "extra_unknown" => ("Ek kullanım bilinmiyor", "Extra usage unknown"),
        "full" => ("Tam", "Full"),
        "balanced" => ("Dengeli", "Balanced"),
        "eco" => ("Eko", "Eco"),
        _ => ("", ""),
    };
    current().pair(tr, en)
}
pub fn mode(mode: Mode) -> &'static str {
    t(match mode {
        Mode::Full => "full",
        Mode::Balanced => "balanced",
        Mode::Eco => "eco",
        Mode::Unknown => "",
    })
}
pub fn label(w: &Window) -> String {
    let name = &w.name;
    let low = name.to_ascii_lowercase();
    if current() == Lang::En {
        return match low.as_str() {
            "5-hour" | "primary (5-hour)" => "5-hour".into(),
            "7-day" | "weekly (7-day)" | "weekly" => "Weekly".into(),
            "extra usage" => "Extra usage".into(),
            "credits used" => "Credits".into(),
            "premium (monthly)" => "Monthly premium".into(),
            _ => name.clone(),
        };
    }
    match low.as_str() {
        "extra usage" => "Ek kullanım".into(),
        "credits used" => "Kredi".into(),
        "premium (monthly)" => "Aylık premium".into(),
        "5-hour" | "primary (5-hour)" => "5 saatlik".into(),
        "7-day" | "weekly (7-day)" | "weekly" => "Haftalık".into(),
        _ => name
            .replace("5-hour", "5 saatlik")
            .replace("7-day", "haftalık")
            .replace("weekly", "haftalık")
            .replace("monthly", "aylık"),
    }
}
pub fn clock(t: Time) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}
pub fn duration(seconds: i64) -> String {
    current().duration(seconds)
}
pub fn reset_label(t: Time, now: Time) -> String {
    current().reset_label(t, now)
}
pub fn tooltip_percent(left: f64) -> String {
    match current() {
        Lang::Tr => format!("%{left:.0}"),
        Lang::En => format!("{left:.0}%"),
    }
}
pub fn extra(used: f64) -> String {
    match current() {
        Lang::Tr => format!("Ek kullanım %{used:.0} kullanıldı"),
        Lang::En => format!("Extra usage {used:.0}% used"),
    }
}
pub fn reset(t: Time, now: Time) -> String {
    let span = duration((t - now).num_seconds());
    let date = if (t - now).num_seconds() < 86400 {
        clock(t)
    } else {
        reset_label(t, now)
    };
    match current() {
        Lang::Tr => format!("Sıfırlanma {span} sonra · {date}"),
        Lang::En => format!("Resets in {span} · {date}"),
    }
}
pub fn count(n: f64, total: Option<f64>, credits: bool) -> String {
    let value = total.map_or_else(|| format!("{n:.0}"), |total| format!("{n:.0}/{total:.0}"));
    match (current(), credits) {
        (Lang::Tr, true) => format!("{value} kredi kaldı"),
        (Lang::Tr, false) => format!("{value} istek kaldı"),
        (Lang::En, true) => format!("{value} credits left"),
        (Lang::En, false) => format!("{value} requests left"),
    }
}
pub fn credits(n: f64) -> String {
    match current() {
        Lang::Tr => format!("{n:.0} kredi"),
        Lang::En => format!("{n:.0} credits"),
    }
}
pub fn age(age: f64) -> String {
    match current() {
        Lang::Tr => format!("veri {age:.0} dk önce"),
        Lang::En => format!("data {age:.0}m ago"),
    }
}
pub fn updated(time: Time) -> String {
    let clock = clock(time);
    match current() {
        Lang::Tr => format!("Güncellendi {clock}"),
        Lang::En => format!("Updated {clock}"),
    }
}
pub fn notice(label: &str, threshold: Option<u32>) -> String {
    match (current(), threshold) {
        (Lang::Tr, None) => format!("{label} limit yenilendi"),
        (Lang::En, None) => format!("{label} quota reset"),
        (Lang::Tr, Some(20)) => format!("{label} limiti %20'nin altında"),
        (Lang::Tr, Some(n)) => format!("{label} limiti %{n}'un altında"),
        (Lang::En, Some(n)) => format!("{label} quota below {n}%"),
    }
}
pub fn warning(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    if let Some(minutes) = lower
        .strip_prefix("claude rate limited; retry in ")
        .and_then(|s| s.strip_suffix(" min"))
        .and_then(|s| s.parse::<u64>().ok())
    {
        return match current() {
            Lang::Tr => {
                format!("Claude hız sınırına takıldı; {minutes} dk sonra yeniden denenecek")
            }
            Lang::En => format!("Claude rate limited; retry in {minutes} min"),
        };
    }
    let pair = if lower.contains("active account not verified") {
        (
            "Etkin hesap doğrulanamadı; oturum ölçümü kullanılıyor",
            "Active account not verified; using session measurement",
        )
    } else if lower.contains("open claude code") {
        (
            "Claude Code'u bir kez açın, oturum yenilensin",
            "Open Claude Code once to renew the session",
        )
    } else if lower == "http 429" {
        (
            "HTTP 429 · sonraki deneme 15 dakika ertelendi",
            "HTTP 429 · retry delayed for 15 minutes",
        )
    } else if lower.contains("live fetch failed") {
        ("Canlı veri alınamadı", "Live fetch failed")
    } else if lower.contains("window expired") {
        ("Yeni ölçüm bekleniyor", "Waiting for new measurement")
    } else if lower.contains("stale") {
        ("Veri güncelliğini yitirdi", "Data is stale")
    } else if lower.contains("could not read cache") {
        ("Önbellek okunamadı", "Could not read cache")
    } else if lower.contains("no cachedusageutilization") {
        (
            "Önbellekte kullanım ölçümü bulunamadı",
            "No cached usage measurement",
        )
    } else if lower.contains("multiple codexbar accounts") {
        (
            "Birden fazla CodexBar hesabı var; ayardan hesap seçin",
            "Multiple CodexBar accounts; select an account in settings",
        )
    } else if lower.contains("limitreached sentinel") {
        (
            "LimitReached bildirimi ölçülmüş bir yüzde içermiyor",
            "LimitReached sentinel has no measured percentage",
        )
    } else if lower.contains("codexbar fetch failed") {
        ("CodexBar verisi alınamadı", "CodexBar fetch failed")
    } else if lower.contains("one core window is missing")
        || lower.contains("latest core rate_limits fields")
    {
        (
            "Ana limit pencereleri eksik",
            "Core quota windows are missing",
        )
    } else if lower.contains("selected codexbar account unavailable") {
        (
            "Seçili CodexBar hesabına erişilemedi",
            "Selected CodexBar account unavailable",
        )
    } else if lower.contains("no core rate_limits measurement") {
        (
            "Oturum dosyalarında geçerli limit ölçümü bulunamadı",
            "No core rate-limit measurement in session files",
        )
    } else if lower.contains("no meshy key") {
        ("Meshy erişim anahtarı bulunamadı", "Meshy key missing")
    } else if lower.contains("meshy balance unreachable") {
        (
            "Meshy kredi bakiyesi alınamadı",
            "Meshy balance unavailable",
        )
    } else if lower.contains("agy not found") {
        (
            "Antigravity agy komutu bulunamadı",
            "Antigravity agy command not found",
        )
    } else if lower.contains("agy /usage did not return success")
        || lower.contains("agy /usage failed")
    {
        (
            "Antigravity kullanımı alınamadı",
            "Antigravity usage unavailable",
        )
    } else if lower.contains("agy /usage was not handled") {
        (
            "agy /usage komutu model istemi olarak işlendi; kotayı korumak için durduruldu",
            "agy /usage was handled as a model prompt; stopped to protect quota",
        )
    } else if lower.contains("agy /usage returned no known") {
        (
            "Bilinen Gemini limitleri bulunamadı",
            "No known Gemini quotas found",
        )
    } else if lower.contains("copilot premium quota fields missing") {
        (
            "Bu GitHub hesabında Copilot kotası bulunamadı; ayar dosyasında copilot_gh_kullanici ile hesap seçin",
            "No Copilot quota found for this GitHub account; select an account with copilot_gh_kullanici in the settings file",
        )
    } else if lower == "gh request failed" {
        (
            "gh isteği başarısız; `gh auth status` ile oturumu kontrol edin",
            "gh request failed; check your session with `gh auth status`",
        )
    } else if lower.contains("copilot quota failed") || lower.contains("gh api copilot") {
        ("Copilot kullanımı alınamadı", "Copilot usage unavailable")
    } else if lower.contains("gh token for") {
        (
            "Copilot hesabına erişilemedi",
            "Copilot account unavailable",
        )
    } else if lower == "gh not found" {
        ("GitHub CLI bulunamadı", "GitHub CLI not found")
    } else if lower == "invalid data" {
        ("Geçersiz veri", "Invalid data")
    } else if lower == "command output too large" {
        ("Komut çıktısı çok büyük", "Command output too large")
    } else if lower == "command failed" {
        ("Komut başarısız", "Command failed")
    } else if lower == "request timed out" {
        ("Zaman aşımı", "Request timed out")
    } else if lower == "network unavailable" {
        ("Ağ erişilemiyor", "Network unavailable")
    } else {
        return sanitize_unknown(s);
    };
    current().pair(pair.0, pair.1).into()
}

/// Longest text an unrecognised provider warning may show.
const UNKNOWN_WARNING_CHARS: usize = 160;

/// A token that looks like a file path (drive letter, UNC, rooted or home path).
fn path_like(token: &str) -> bool {
    let b = token.as_bytes();
    (token.len() > 1 && token.starts_with(['\\', '/']))
        || token.starts_with("~/")
        || token.starts_with("~\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'\\' | b'/'))
}

/// A token holding a 24+ character run of letters and digits (key, token, hash).
fn secret_like(token: &str) -> bool {
    let mut run = 0;
    token.chars().any(|c| {
        run = if c.is_ascii_alphanumeric() {
            run + 1
        } else {
            0
        };
        run >= 24
    })
}

/// Text of a warning that has no translation: paths and token-like strings become
/// "…" and the result is cut to [`UNKNOWN_WARNING_CHARS`] characters.
fn sanitize_unknown(s: &str) -> String {
    let mut out = String::new();
    let mut in_path = false;
    for token in s.split_whitespace() {
        // A path with spaces keeps hiding the following pieces that contain a separator.
        let hide =
            path_like(token) || secret_like(token) || (in_path && token.contains(['\\', '/']));
        in_path = hide && (path_like(token) || in_path);
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(if hide { "…" } else { token });
    }
    if out.chars().count() > UNKNOWN_WARNING_CHARS {
        out = out.chars().take(UNKNOWN_WARNING_CHARS - 1).collect();
        out.push('…');
    }
    out
}
pub fn tooltip(pool: &Pool, now: Time, initial: bool) -> String {
    let mut s = crate::model::short_name(&pool.key).to_owned();
    if initial {
        s.push_str(" · …");
    } else if pool.windows.iter().all(Window::extra) {
        s.push_str(&format!(" · {}", t("unknown")));
    }
    // Claude's "extra usage" is a pay-as-you-go balance, not a quota window;
    // the panel shows it, the one-line tooltip leaves it out.
    for w in pool.windows.iter().filter(|w| !w.extra()) {
        if initial {
            break;
        }
        if pool.key == "meshy"
            && let Some(n) = w.credit_balance(now)
        {
            s.push_str(&format!(" · {}", credits(n)));
            continue;
        }
        let label = if w.label() == "5 saatlik" {
            "5 saat".into()
        } else {
            w.label()
        };
        s.push_str(&format!(" · {label}"));
        if w.unlimited && w.known(now) {
            s.push_str(&format!(" {}", t("unlimited")));
        } else if let Some(left) = w.left(now) {
            s.push_str(&format!(" {}", tooltip_percent(left)));
            if let Some(t) = w.reset {
                s.push_str(&format!(" ({})", duration((t - now).num_seconds())));
            }
        } else {
            s.push_str(&format!(" {}", t("unknown")));
        }
    }
    crate::model::truncate_utf16(&s, 127)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_warning_texts_exist() {
        for key in [
            "settings_corrupt",
            "settings_reload_failed",
            "meshy_credit_invalid",
            "empty_custom",
            "custom_limit",
        ] {
            assert!(!t(key).is_empty(), "{key}");
        }
    }
    #[test]
    fn unknown_warnings_are_masked_and_cut() {
        // Paths and token-like strings never reach the screen.
        let w = warning("failed to read C:\\Users\\Ali\\secret.json now");
        assert_eq!(w, "failed to read … now");
        assert_eq!(warning("open /home/ali/.config/x failed"), "open … failed");
        assert_eq!(warning("see \\\\server\\share\\f"), "see …");
        assert_eq!(warning("cannot open ~/.claude/a.json"), "cannot open …");
        assert_eq!(
            warning("bad key sk0123456789abcdefghijklmnopqrstuv end"),
            "bad key … end"
        );
        // A path with spaces: the following pieces with separators are hidden too.
        assert_eq!(
            warning("in C:\\Users\\Ali Veli\\Doc\\a.txt oops"),
            "in … … oops"
        );
        // Ordinary text, short identifiers and known warnings are unchanged.
        assert_eq!(warning("plain unknown text 42%"), "plain unknown text 42%");
        assert_eq!(warning("n/a for this plan"), "n/a for this plan");
        // Long unknown text is cut to 160 characters with an ellipsis.
        let long = "word ".repeat(100);
        let cut = warning(&long);
        assert_eq!(cut.chars().count(), UNKNOWN_WARNING_CHARS);
        assert!(cut.ends_with('…'));
        assert_eq!(warning("a".repeat(200).as_str()), "…");
    }
    #[test]
    fn language_and_formats() {
        assert_eq!(select("otomatik", 0x041f), Lang::Tr);
        assert_eq!(select("otomatik", 0x0409), Lang::En);
        assert_eq!(select("en", 0x041f), Lang::En);
        assert_eq!(select("tr", 0x0409), Lang::Tr);
        assert_eq!(Lang::Tr.duration(59), "1 dk'dan az");
        assert_eq!(Lang::En.duration(59), "<1m");
        assert_eq!(Lang::Tr.duration(11160), "3 sa 6 dk");
        assert_eq!(Lang::En.duration(11160), "3h 6m");
        let now = "2026-12-19T20:00:00Z".parse().unwrap();
        let t: Time = "2026-12-24T12:00:00Z".parse().unwrap();
        assert!(Lang::Tr.reset_label(t, now).contains("Ara"));
        assert!(Lang::En.reset_label(t, now).starts_with("Dec"));
    }
}
