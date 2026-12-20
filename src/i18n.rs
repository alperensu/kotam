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
pub fn warning(key: &str, s: &str) -> String {
    // Cut before any copy, so a huge custom warning costs a bounded amount.
    let s = clip_bytes(s, UNKNOWN_WARNING_BYTES);
    let lower = s.to_ascii_lowercase();
    if let Some(status) = lower
        .strip_prefix("http ")
        .filter(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<u16>().ok())
        .filter(|n| *n != 429)
    {
        return match (current(), status) {
            (Lang::Tr, ..400) => format!("Beklenmeyen yanıt (HTTP {status})"),
            (Lang::Tr, 500..) => format!("Sunucu hatası (HTTP {status})"),
            (Lang::Tr, _) => format!("İstek reddedildi (HTTP {status})"),
            (Lang::En, ..400) => format!("Unexpected response (HTTP {status})"),
            (Lang::En, 500..) => format!("Server error (HTTP {status})"),
            (Lang::En, _) => format!("Request rejected (HTTP {status})"),
        };
    }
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
    } else if lower == "session scan limit reached" {
        (
            "Oturum dosyaları çok fazla; tarama sınıra ulaştı",
            "Too many session files; scan limit reached",
        )
    } else if lower == "network unavailable" {
        ("Ağ erişilemiyor", "Network unavailable")
    } else {
        return unknown_warning(key, s);
    };
    current().pair(pair.0, pair.1).into()
}

/// Longest text an unrecognised custom-command warning may show.
const UNKNOWN_WARNING_CHARS: usize = 160;
/// Most input bytes a custom-command warning is read from.
const UNKNOWN_WARNING_BYTES: usize = 4096;

/// The longest prefix of `s` that fits `max` bytes and ends on a character boundary.
fn clip_bytes(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Unicode format (Cf) characters: bidirectional controls, zero-width and
/// joiner characters, byte-order marks and tag characters. They are invisible
/// and can reorder or hide text, so they are dropped from custom text. Variation
/// selectors and Hangul fillers are included: they render as nothing.
fn is_invisible_format(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x034F | 0x180B..=0x180F | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF
        | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3
        | 0x1D173..=0x1D17A | 0xE0000..=0xE007F | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF
        | 0x115F | 0x1160 | 0x3164 | 0xFFA0)
}

/// Text of a warning that has no translation. Built-in providers can echo
/// paths or credentials, so their raw text is never shown; a custom command's
/// text is the user's own and shown with printable characters only.
fn unknown_warning(key: &str, s: &str) -> String {
    if crate::model::KNOWN.contains(&key) {
        return current()
            .pair(
                "Sağlayıcıdan tanınmayan bir uyarı geldi",
                "The provider returned an unrecognised warning",
            )
            .into();
    }
    // Filter with a wide limit and cut here, so a trailing space at the cut
    // point can never hide that the text was shortened.
    let clean = display_safe(clip_bytes(s, UNKNOWN_WARNING_BYTES), UNKNOWN_WARNING_BYTES);
    if clean.chars().count() > UNKNOWN_WARNING_CHARS {
        let mut out: String = clean.chars().take(UNKNOWN_WARNING_CHARS - 1).collect();
        out.push('…');
        out
    } else {
        clean
    }
}

/// The one filter for text that comes from a custom command and is shown to
/// the user: control characters, line and paragraph separators and other
/// whitespace become a space; invisible format characters are removed; runs of
/// spaces collapse; the ends are trimmed; the result is cut at `max` characters.
pub(crate) fn display_safe(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in s.chars() {
        if is_invisible_format(c) {
            continue;
        }
        let c = if c.is_control() || c.is_whitespace() {
            ' '
        } else {
            c
        };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        if count >= max {
            break;
        }
        out.push(c);
        count += 1;
    }
    out.truncate(out.trim_end().len());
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
    fn built_in_unknown_warning_is_fixed_text() {
        let shown = warning(
            "claude",
            "failed to read C:\\Users\\Ali\\secret.json hunter 2",
        );
        assert!(
            shown == "Sağlayıcıdan tanınmayan bir uyarı geldi" || shown.starts_with("The provider")
        );
        assert!(!shown.contains("hunter"));
        for key in crate::model::KNOWN {
            assert_eq!(warning(key, "token abc"), warning("claude", "other"));
        }
    }
    #[test]
    fn custom_unknown_warning_is_clean_and_cut() {
        assert_eq!(warning("my", "plain text 42%"), "plain text 42%");
        assert_eq!(warning("my", "a\u{0}b\nc\u{1b}d"), "a b c d");
        let cut = warning("my", &"word ".repeat(100));
        assert_eq!(cut.chars().count(), UNKNOWN_WARNING_CHARS);
        assert!(cut.ends_with('…'));
        let multi = warning("my", &"ğüşiöç ".repeat(80));
        assert_eq!(multi.chars().count(), UNKNOWN_WARNING_CHARS);
        let emoji = warning("my", &"😀".repeat(5000));
        assert_eq!(emoji.chars().count(), UNKNOWN_WARNING_CHARS);
        let huge = warning("my", &"ö ".repeat(100_000));
        assert_eq!(huge.chars().count(), UNKNOWN_WARNING_CHARS);
        // The byte limit lands inside a multi-byte character.
        let edge = format!("{}😀tail", "a".repeat(UNKNOWN_WARNING_BYTES - 2));
        assert!(warning("my", &edge).chars().count() <= UNKNOWN_WARNING_CHARS);
    }
    #[test]
    fn unknown_warning_marks_cut_at_the_limit() {
        let spaced = warning("my", &format!("{} tail", "x".repeat(UNKNOWN_WARNING_CHARS)));
        assert!(spaced.ends_with('…'), "{spaced}");
        assert_eq!(spaced.chars().count(), UNKNOWN_WARNING_CHARS);
        let exact = warning("my", &"x".repeat(UNKNOWN_WARNING_CHARS));
        assert!(!exact.ends_with('…'));
        assert_eq!(exact.chars().count(), UNKNOWN_WARNING_CHARS);
        let trailing = warning("my", &format!("{}   ", "x".repeat(UNKNOWN_WARNING_CHARS)));
        assert!(!trailing.ends_with('…'));
    }
    #[test]
    fn http_and_scan_limit_warnings_are_translated() {
        for text in ["HTTP 500", "HTTP 503", "HTTP 404", "http 401"] {
            let shown = warning("codex", text);
            assert!(shown.contains("HTTP"), "{shown}");
            assert!(!shown.starts_with("The provider") && !shown.starts_with("Sağlayıcıdan"));
        }
        assert!(warning("claude", "HTTP 502").contains("502"));
        for (text, tr, en) in [
            (
                "HTTP 302",
                "Beklenmeyen yanıt (HTTP 302)",
                "Unexpected response (HTTP 302)",
            ),
            (
                "HTTP 101",
                "Beklenmeyen yanıt (HTTP 101)",
                "Unexpected response (HTTP 101)",
            ),
            (
                "HTTP 404",
                "İstek reddedildi (HTTP 404)",
                "Request rejected (HTTP 404)",
            ),
            (
                "HTTP 503",
                "Sunucu hatası (HTTP 503)",
                "Server error (HTTP 503)",
            ),
        ] {
            let shown = warning("codex", text);
            assert!(shown == tr || shown == en, "{shown}");
        }
        assert!(warning("meshy", "HTTP 429").contains("429"));
        let scan = warning("codex", "session scan limit reached");
        assert!(scan.contains("limit") || scan.contains("sınıra"));
        assert!(!scan.contains("tanınmayan") && !scan.contains("unrecognised"));
        // Not a plain status code: stays an unrecognised built-in warning.
        let odd = warning("claude", "HTTP 99999 x");
        assert!(
            odd == "Sağlayıcıdan tanınmayan bir uyarı geldi" || odd.starts_with("The provider")
        );
    }
    #[test]
    fn custom_warning_drops_invisible_and_blank() {
        let bidi = "ok\u{202E}evil\u{2066}\u{2069}\u{200B}\u{200F}\u{061C}\u{FEFF}\u{200D}!";
        assert_eq!(warning("my", bidi), "okevil!");
        assert_eq!(warning("my", "\u{200B}\u{202E} \t\u{2066}"), "");
        assert_eq!(warning("my", "   "), "");
    }
    #[test]
    fn display_safe_filters_every_class() {
        assert_eq!(
            display_safe("a\u{0}b\u{1b}c\u{7f}d\u{85}e", 50),
            "a b c d e"
        );
        assert_eq!(display_safe("a\u{2028}b\u{2029}c\nd\te", 50), "a b c d e");
        let removed = [
            '\u{202A}',
            '\u{202E}',
            '\u{2066}',
            '\u{2069}',
            '\u{200E}',
            '\u{200F}',
            '\u{061C}',
            '\u{200B}',
            '\u{200D}',
            '\u{2060}',
            '\u{FEFF}',
            '\u{00AD}',
            '\u{FE00}',
            '\u{FE0F}',
            '\u{E0100}',
            '\u{E01EF}',
            '\u{E0000}',
            '\u{E0041}',
            '\u{E007F}',
            '\u{115F}',
            '\u{1160}',
            '\u{3164}',
            '\u{FFA0}',
            '\u{034F}',
            '\u{180B}',
            '\u{180C}',
            '\u{180D}',
            '\u{180E}',
            '\u{180F}',
        ];
        for c in removed {
            assert_eq!(display_safe(&format!("a{c}b"), 50), "ab", "{:X}", c as u32);
        }
        assert_eq!(display_safe("  a \t\n  b   c  ", 50), "a b c");
        assert_eq!(display_safe("\u{200B} \u{3164}\t", 50), "");
        assert_eq!(display_safe("ççççç", 3), "ççç");
        assert_eq!(display_safe("ab cd", 3), "ab");
        assert_eq!(display_safe("日本語", 2), "日本");
        assert_eq!(display_safe("ok", 0), "");
    }
    #[test]
    fn warning_input_is_cut_before_matching() {
        // A built-in phrase beyond the byte limit is never seen.
        let late = format!(
            "{}live fetch failed",
            " ".repeat(UNKNOWN_WARNING_BYTES + 10)
        );
        let shown = warning("claude", &late);
        assert!(
            shown == "Sağlayıcıdan tanınmayan bir uyarı geldi" || shown.starts_with("The provider")
        );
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
