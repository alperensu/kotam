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

const OPENERS: &[char] = &['"', '\'', '`', '(', '[', '{', '<'];
/// Words whose following value is a credential.
const CREDENTIAL_WORDS: [&str; 9] = [
    "bearer",
    "token",
    "key",
    "secret",
    "password",
    "passwd",
    "apikey",
    "authorization",
    "credential",
];

fn is_credential_word(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    CREDENTIAL_WORDS
        .iter()
        .any(|w| word.eq_ignore_ascii_case(w))
}

/// A `C:\` or `C:/` drive prefix anywhere in the token (not inside a word).
fn has_drive(token: &str) -> bool {
    let b = token.as_bytes();
    b.windows(3).enumerate().any(|(i, w)| {
        w[0].is_ascii_alphabetic()
            && w[1] == b':'
            && matches!(w[2], b'\\' | b'/')
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
    })
}

/// `%NAME%` or `$NAME` environment references that expand to a path.
fn has_env_path(token: &str) -> bool {
    let b = token.as_bytes();
    let percent = b.iter().enumerate().any(|(i, &c)| {
        c == b'%'
            && b[i + 1..].iter().position(|&d| d == b'%').is_some_and(|n| {
                n > 0
                    && b[i + 1..i + 1 + n]
                        .iter()
                        .all(|d| d.is_ascii_alphanumeric() || *d == b'_')
            })
    });
    percent || (token.contains('$') && token.contains(['\\', '/']))
}

/// A token that looks like a file path (drive letter, UNC, rooted, home or
/// relative path, environment path, `file:` URL or a path with several separators).
fn path_like(token: &str) -> bool {
    let t = token.trim_start_matches(OPENERS);
    let separators = t.chars().filter(|c| matches!(c, '\\' | '/')).count();
    (t.len() > 1 && t.starts_with(['\\', '/']))
        || t.starts_with("~/")
        || t.starts_with("~\\")
        || t.starts_with("./")
        || t.starts_with(".\\")
        || t.starts_with("../")
        || t.starts_with("..\\")
        || t.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("file:"))
        || has_drive(t)
        || has_env_path(t)
        || (separators >= 2 && t.chars().any(char::is_alphabetic))
}

/// A token holding a long run that looks like a key, token or hash: 24+
/// letters and digits, or 20+ base64/hex/URL-safe characters that include a
/// digit or a capital letter.
fn secret_like(token: &str) -> bool {
    let mut alnum = 0;
    let (mut run, mut digit, mut upper) = (0, false, false);
    for (i, c) in token.chars().enumerate() {
        alnum = if c.is_ascii_alphanumeric() {
            alnum + 1
        } else {
            0
        };
        if alnum >= 24 {
            return true;
        }
        if c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-' | '.') {
            run += 1;
            digit |= c.is_ascii_digit();
            upper |= c.is_ascii_uppercase() && run > 1 && i > 0;
            if run >= 20 && (digit || upper) {
                return true;
            }
        } else {
            (run, digit, upper) = (0, false, false);
        }
    }
    false
}

/// The host of an `http(s)://` URL without credentials, port, path and query;
/// `None` when the token is not such a URL.
fn url_host(token: &str) -> Option<String> {
    let t = token.trim_start_matches(OPENERS);
    let lower = t.get(..8).unwrap_or(t).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &t[8..]
    } else if lower.starts_with("http://") {
        &t[7..]
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = if host.starts_with('[') {
        ""
    } else {
        host.split(':').next().unwrap_or("")
    };
    let host = host.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let valid = !host.is_empty()
        && host.len() <= 80
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    Some(if valid {
        host.to_owned()
    } else {
        "…".to_owned()
    })
}

/// Whether a token must be hidden entirely.
fn sensitive(token: &str) -> bool {
    if path_like(token) || secret_like(token) {
        return true;
    }
    // `name=value` / `name:value`: a credential name hides the value, and the
    // value itself is judged without its quotes.
    let t = token.trim_start_matches(OPENERS);
    if let Some(i) = t.find(['=', ':']) {
        let (name, value) = (&t[..i], t[i + 1..].trim_start_matches(OPENERS));
        let lower = name.to_ascii_lowercase();
        if !value.is_empty()
            && (CREDENTIAL_WORDS.iter().any(|w| lower.contains(w)) || lower.contains("auth"))
        {
            return true;
        }
        if !value.is_empty() && (path_like(value) || secret_like(value)) {
            return true;
        }
    }
    false
}

/// Text of a warning that has no translation: paths, credentials and token-like
/// strings become "…", URLs keep only their domain, and the result is cut to
/// [`UNKNOWN_WARNING_CHARS`] characters (on a character boundary).
fn sanitize_unknown(s: &str) -> String {
    let mut out = String::new();
    let mut in_path = false;
    let mut after_credential = false;
    for token in s.split_whitespace() {
        let shown = if let Some(host) = url_host(token) {
            // The domain stays visible even after a credential word.
            after_credential = false;
            in_path = false;
            host
        } else {
            // A path with spaces keeps hiding the following pieces that contain a separator.
            let own = path_like(token);
            let hide = after_credential
                || own
                || sensitive(token)
                || (in_path && token.contains(['\\', '/']));
            in_path = hide && (own || in_path);
            // A credential word hides the value after it, hidden itself or not.
            after_credential = is_credential_word(token);
            if hide {
                "…".to_owned()
            } else {
                token.to_owned()
            }
        };
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&shown);
        if out.len() > UNKNOWN_WARNING_CHARS * 4 {
            break;
        }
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
    fn quoted_prefixed_and_environment_paths_are_masked() {
        assert_eq!(
            warning("open \"C:\\Users\\Ali\\x.json\" failed"),
            "open … failed"
        );
        assert_eq!(
            warning("open (C:\\Users\\Ali\\x.json) failed"),
            "open … failed"
        );
        assert_eq!(
            warning("open [C:\\Users\\Ali\\x.json] failed"),
            "open … failed"
        );
        assert_eq!(warning("open '/home/ali/x' failed"), "open … failed");
        assert_eq!(warning("path=C:\\Users\\Ali\\x failed"), "… failed");
        assert_eq!(warning("file=\"C:\\Users\\x\" failed"), "… failed");
        assert_eq!(warning("see file:///C:/Users/Ali/x"), "see …");
        assert_eq!(warning("see FILE:///etc/passwd"), "see …");
        assert_eq!(warning("see ~/x and ~\\y"), "see … and …");
        assert_eq!(
            warning("see %APPDATA%\\Kotam\\a and %appdata%"),
            "see … and …"
        );
        assert_eq!(warning("see $HOME/x"), "see …");
        assert_eq!(warning("see ..\\..\\Users\\x and ./y/z"), "see … and …");
        assert_eq!(warning("share \\\\sunucu\\paylasim\\x"), "share …");
        assert_eq!(warning("share (\\\\sunucu\\x)"), "share …");
        // A drive letter inside a word is not a path.
        assert_eq!(warning("version a:b and 12:30"), "version a:b and 12:30");
    }
    #[test]
    fn urls_keep_only_their_domain() {
        assert_eq!(
            warning("GET https://user:pw@api.example.com:8443/v1/x?key=1 failed"),
            "GET api.example.com failed"
        );
        assert_eq!(warning("see (http://Host.test/a#b)"), "see Host.test");
        assert_eq!(warning("HTTPS://UP.example/x"), "UP.example");
        assert_eq!(warning("see http://[::1]:80/x"), "see …");
        assert_eq!(warning("see https:///x"), "see …");
        assert_eq!(warning("see ftp://h/a/b"), "see …");
        // Credential words do not hide a following domain.
        assert_eq!(warning("token https://a.example/t"), "token a.example");
    }
    #[test]
    fn credentials_are_masked() {
        assert_eq!(warning("Bearer abc123 rejected"), "Bearer … rejected");
        assert_eq!(warning("BEARER abc123 rejected"), "BEARER … rejected");
        assert_eq!(
            warning("Authorization: Bearer abc rejected"),
            "Authorization: … … rejected"
        );
        assert_eq!(warning("bad token xyz end"), "bad token … end");
        assert_eq!(warning("secret: hunter2"), "secret: …");
        assert_eq!(warning("api_key=hunter2 bad"), "… bad");
        assert_eq!(warning("password=\"hunter 2\" bad"), "… 2\" bad");
        assert_eq!(warning("token:abcd bad"), "… bad");
        // 20+ characters of base64/hex-like text, also with separators.
        assert_eq!(warning("id 3f2a9c1e5b7d4a6f8c0e bad"), "id … bad");
        assert_eq!(
            warning("jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIx.sig1"),
            "jwt …"
        );
        assert_eq!(warning("sk-ant-api03-Ab-Cd_Ef-Gh-12 end"), "… end");
        assert_eq!(warning("QUJDREVGR0hJSktMTU5PUFFS+/== z"), "… z");
        assert_eq!(warning("0123456789abcdef0123 z"), "… z");
        // Ordinary long words and hyphenated lowercase text stay readable.
        assert_eq!(
            warning("rate-limit-exceeded-for-plan"),
            "rate-limit-exceeded-for-plan"
        );
        assert_eq!(warning("and/or n/a 2026/12/20"), "and/or n/a 2026/12/20");
    }
    #[test]
    fn cutting_respects_multibyte_characters() {
        let long = "ğüşiöç ".repeat(80);
        let cut = warning(&long);
        assert_eq!(cut.chars().count(), UNKNOWN_WARNING_CHARS);
        assert!(cut.ends_with('…'));
        let emoji = "😀".repeat(500);
        assert!(warning(&emoji).chars().count() <= UNKNOWN_WARNING_CHARS);
        let huge = "ö ".repeat(100_000);
        assert_eq!(warning(&huge).chars().count(), UNKNOWN_WARNING_CHARS);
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
