#![windows_subsystem = "windows"]
mod fetch;
mod i18n;
mod model;
mod panel;
mod providers;
mod render;
mod storage;
mod sys;

use anyhow::{Context, Result};
use chrono::{Duration, Utc};
use model::{Pool, Snapshot};
use panel::Panel;
use render::Fonts;
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc::{self, Sender},
    time::Instant,
};
use storage::{Config, History, InvalidConfig, Notices, Storage};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Shell::{
                NIF_GUID, NIF_INFO, NIIF_INFO, NIM_MODIFY, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
                Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::GUID,
};

const WAKE: u32 = WM_APP + 1;
enum Event {
    Menu(MenuId),
    Tray(POINT),
    Fetched(u64, Box<dyn providers::Provider>, Vec<Pool>),
}
fn send(tx: &Sender<Event>, thread: u32, event: Event) {
    if tx.send(event).is_ok() {
        unsafe {
            let _ = PostThreadMessageW(thread, WAKE, WPARAM(0), LPARAM(0));
        }
    }
}
struct Menus {
    menu: Menu,
    open: MenuItem,
    refresh: MenuItem,
    pool_menu: Submenu,
    interval_menu: Submenu,
    language_menu: Submenu,
    languages: Vec<(&'static str, CheckMenuItem)>,
    pools: BTreeMap<String, CheckMenuItem>,
    intervals: Vec<(u32, CheckMenuItem)>,
    notices: CheckMenuItem,
    auto: CheckMenuItem,
    settings: MenuItem,
    quit: MenuItem,
}
impl Menus {
    fn new(c: &Config) -> Result<Self> {
        let menu = Menu::new();
        let open = MenuItem::new(i18n::t("open"), true, None);
        let refresh = MenuItem::new(i18n::t("refresh_now"), true, None);
        let pool_menu = Submenu::new(i18n::t("tray"), true);
        let interval_menu = Submenu::new(i18n::t("interval"), true);
        let language_menu = Submenu::new(i18n::t("language"), true);
        let languages: Vec<_> = [
            ("otomatik", i18n::t("auto")),
            ("tr", "Türkçe"),
            ("en", "English"),
        ]
        .into_iter()
        .map(|(key, label)| (key, CheckMenuItem::new(label, true, c.dil == key, None)))
        .collect();
        for (_, item) in &languages {
            language_menu.append(item)?;
        }
        let intervals: Vec<_> = [2, 5, 10, 15]
            .iter()
            .map(|&n| {
                (
                    n,
                    CheckMenuItem::new(
                        i18n::duration(i64::from(n) * 60),
                        true,
                        n == c.aralik_dk,
                        None,
                    ),
                )
            })
            .collect();
        for (_, i) in &intervals {
            interval_menu.append(i)?;
        }
        let notices = CheckMenuItem::new(i18n::t("notices"), true, c.bildirimler, None);
        let auto = CheckMenuItem::new(i18n::t("autostart"), true, c.windows_ile_baslat, None);
        let settings = MenuItem::new(i18n::t("settings"), true, None);
        let quit = MenuItem::new(i18n::t("quit"), true, None);
        menu.append_items(&[
            &open,
            &refresh,
            &pool_menu,
            &interval_menu,
            &language_menu,
            &notices,
            &auto,
            &PredefinedMenuItem::separator(),
            &settings,
            &quit,
        ])?;
        let mut m = Self {
            menu,
            open,
            refresh,
            pool_menu,
            interval_menu,
            language_menu,
            languages,
            pools: BTreeMap::new(),
            intervals,
            notices,
            auto,
            settings,
            quit,
        };
        for key in model::KNOWN {
            m.add_pool(key, c)?;
        }
        for (_, key) in providers::custom_keys(c) {
            m.add_pool(&key, c)?;
        }
        Ok(m)
    }
    fn add_pool(&mut self, key: &str, c: &Config) -> Result<()> {
        if !self.pools.contains_key(key) {
            let item = CheckMenuItem::new(
                model::pool_name(key),
                true,
                c.tepside.iter().any(|k| k == key),
                None,
            );
            self.pool_menu.append(&item)?;
            self.pools.insert(key.into(), item);
        }
        Ok(())
    }
    fn sync_pools(&mut self, pools: &[Pool], c: &Config) {
        let keys: HashSet<_> = model::KNOWN
            .into_iter()
            .map(str::to_owned)
            .chain(pools.iter().map(|p| p.key.clone()))
            .collect();
        self.pools.retain(|key, item| {
            if keys.contains(key) {
                true
            } else {
                let _ = self.pool_menu.remove(item);
                false
            }
        });
        for p in pools {
            let _ = self.add_pool(&p.key, c);
        }
    }
    fn sync(&self, c: &Config) {
        self.open.set_text(i18n::t("open"));
        self.refresh.set_text(i18n::t("refresh_now"));
        self.pool_menu.set_text(i18n::t("tray"));
        self.interval_menu.set_text(i18n::t("interval"));
        self.language_menu.set_text(i18n::t("language"));
        self.notices.set_text(i18n::t("notices"));
        self.auto.set_text(i18n::t("autostart"));
        self.settings.set_text(i18n::t("settings"));
        self.quit.set_text(i18n::t("quit"));
        for (key, item) in &self.languages {
            item.set_checked(c.dil == *key);
            if *key == "otomatik" {
                item.set_text(i18n::t("auto"));
            }
        }
        for (k, item) in &self.pools {
            item.set_checked(c.tepside.contains(k));
        }
        for (n, item) in &self.intervals {
            item.set_checked(*n == c.aralik_dk);
            item.set_text(i18n::duration(i64::from(*n) * 60));
        }
        self.notices.set_checked(c.bildirimler);
        self.auto.set_checked(c.windows_ile_baslat);
    }
}
fn guid_for(path: &std::path::Path, key: &str) -> u128 {
    use std::os::windows::ffi::OsStrExt;
    let mut hash = 0xcbf29ce484222325u64;
    for b in path
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .chain([0, 0])
        .chain(key.bytes())
    {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    (0x6b6f74616d2d4c8au128 << 64) | hash as u128
}
fn guid(key: &str) -> Option<u128> {
    Some(guid_for(&std::env::current_exe().ok()?, key))
}
// Modal box: only for fatal errors while starting. It blocks the message loop,
// so notifications and settings warnings use tray balloons instead.
fn message_box(message: &str) {
    let wide: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(
            None,
            windows::core::PCWSTR(wide.as_ptr()),
            windows::core::w!("Kotam"),
            MB_OK | MB_ICONWARNING,
        );
    }
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
// `tray-icon` does not expose the numeric id of an icon registered without a GUID;
// it is found by asking the shell which id belongs to the icon's window.
fn legacy_icon_id(hwnd: HWND) -> Option<u32> {
    (1..=4096).find(|&id| {
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: id,
            ..Default::default()
        };
        unsafe { Shell_NotifyIconGetRect(&identifier).is_ok() }
    })
}
// Shows a tray balloon through `tray`; `guid_key` is set when the icon was
// registered with the GUID of that key.
fn balloon(tray: &TrayIcon, guid_key: Option<&str>, message: &str) -> bool {
    let hwnd = sys::tray_hwnd(tray);
    let mut n = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    if let Some(id) = guid_key.and_then(guid) {
        n.uFlags |= NIF_GUID;
        n.guidItem = GUID::from_u128(id);
    } else if let Some(id) = legacy_icon_id(hwnd) {
        n.uID = id;
    } else {
        return false;
    }
    for (dst, src) in n.szInfoTitle.iter_mut().zip("Kotam".encode_utf16()) {
        *dst = src;
    }
    for (dst, src) in n
        .szInfo
        .iter_mut()
        .zip(model::truncate_utf16(message, 255).encode_utf16())
    {
        *dst = src;
    }
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &n).as_bool() }
}
/// Configuration warnings that were not shown yet (a changed set shows only the new ones).
fn pending_warnings(shown: &[&'static str], current: &[&'static str]) -> Vec<&'static str> {
    let mut pending = Vec::new();
    for warning in current {
        if !shown.contains(warning) && !pending.contains(warning) {
            pending.push(*warning);
        }
    }
    pending
}
const ICON_GRACE: std::time::Duration = std::time::Duration::from_secs(120);
const GUID_GRACE: std::time::Duration = std::time::Duration::from_secs(20);
/// True when no tray icon has been installed for `ICON_GRACE`.
fn icons_lost(since: &mut Option<Instant>, visible: bool, now: Instant) -> bool {
    if visible {
        *since = None;
        false
    } else {
        now.duration_since(*since.get_or_insert(now)) >= ICON_GRACE
    }
}
struct App {
    store: Storage,
    config: Config,
    fonts: Fonts,
    menus: Menus,
    icons: BTreeMap<String, TrayIcon>,
    guid_icons: HashSet<String>,
    // Icons whose GUID registration failed; they are created without a GUID.
    no_guid: HashSet<String>,
    // First time an icon was seen without a shell registration.
    icon_pending: BTreeMap<String, Instant>,
    no_icon_since: Option<Instant>,
    failed: bool,
    shown_warnings: Vec<&'static str>,
    config_modified: Option<std::time::SystemTime>,
    next_source_id: u64,
    snapshot: Snapshot,
    sources: Vec<Source>,
    history: Vec<History>,
    notices: Notices,
    panel: Option<Panel>,
    busy: bool,
    attempted: bool,
    tx: Sender<Event>,
    thread: u32,
    refresh_timer: usize,
    notice_timer: usize,
    pending_notices: VecDeque<String>,
    last_prune: chrono::NaiveDate,
    closed_on_tray: Option<Instant>,
}
struct Source {
    id: u64,
    key: String,
    started: Option<Instant>,
    provider: Option<Box<dyn providers::Provider>>,
    pools: Vec<Pool>,
    next: Instant,
}
fn tray_keys(config: &Config, snapshot: &Snapshot) -> Vec<String> {
    let mut keys: Vec<_> = config
        .tepside
        .iter()
        .filter(|key| snapshot.pools.iter().any(|p| &p.key == *key))
        .cloned()
        .collect();
    if keys.is_empty() {
        keys.push("kotam".into());
    }
    keys
}
impl Source {
    fn new(id: u64, provider: Box<dyn providers::Provider>) -> Self {
        let pools = if provider.detect() {
            vec![Pool {
                key: provider.key().into(),
                ..Default::default()
            }]
        } else {
            Vec::new()
        };
        Self {
            id,
            key: provider.key().into(),
            started: None,
            provider: Some(provider),
            pools,
            next: Instant::now(),
        }
    }
    fn complete(
        &mut self,
        provider: Box<dyn providers::Provider>,
        mut pools: Vec<Pool>,
    ) -> Vec<Pool> {
        if pools.len() == 1
            && pools[0].key == provider.key()
            && pools[0].windows.is_empty()
            && !pools[0].warnings.is_empty()
            && !self.pools.is_empty()
            && self.pools.iter().all(|p| p.key != provider.key())
        {
            let warnings = pools[0].warnings.clone();
            pools = self
                .pools
                .iter()
                .map(|p| Pool {
                    key: p.key.clone(),
                    warnings: warnings.clone(),
                    ..Default::default()
                })
                .collect();
        }
        for p in &mut pools {
            if p.windows.is_empty()
                && !p.warnings.is_empty()
                && let Some(previous) = self.pools.iter().find(|old| old.key == p.key)
            {
                if p.plan.is_empty() {
                    p.plan.clone_from(&previous.plan);
                }
                p.windows = previous
                    .windows
                    .iter()
                    .map(|w| model::Window {
                        name: w.name.clone(),
                        length_minutes: w.length_minutes,
                        unknown: true,
                        ..Default::default()
                    })
                    .collect();
            }
        }
        self.started = None;
        self.provider = Some(provider);
        self.pools = pools.clone();
        pools
    }
}
impl App {
    fn redraw(&mut self) {
        if let Some(p) = &mut self.panel
            && p.redraw(&mut self.fonts, &self.snapshot, &self.history, self.busy)
                .is_err()
        {
            self.store.log("Panel çizilemedi");
            self.panel = None;
        }
    }
    fn sync_icons(&mut self) {
        let keys = tray_keys(&self.config, &self.snapshot);
        self.icons.retain(|key, _| keys.contains(key));
        self.guid_icons.retain(|key| self.icons.contains_key(key));
        self.icon_pending
            .retain(|key, _| self.icons.contains_key(key));
        // An icon without a shell registration is kept: `tray-icon` registers it again
        // on TaskbarCreated, and the next round checks again. Only a GUID registration
        // that stays rejected is replaced by one without a GUID.
        let mut rejected = Vec::new();
        for (key, icon) in &self.icons {
            if icon.rect().is_some() {
                self.icon_pending.remove(key);
            } else {
                let since = *self
                    .icon_pending
                    .entry(key.clone())
                    .or_insert_with(Instant::now);
                if self.guid_icons.contains(key) && since.elapsed() >= GUID_GRACE {
                    rejected.push(key.clone());
                }
            }
        }
        for key in rejected {
            self.store
                .log("GUID ile tepsi simgesi kaydedilemedi; GUID olmadan yeniden denenecek");
            self.icons.remove(&key);
            self.guid_icons.remove(&key);
            self.icon_pending.remove(&key);
            self.no_guid.insert(key);
        }
        for (key, item) in &self.menus.pools {
            let detected = self.snapshot.pools.iter().any(|p| &p.key == key);
            item.set_enabled(detected);
            item.set_text(if detected {
                model::pool_name(key).to_owned()
            } else {
                format!("{} · {}", model::pool_name(key), i18n::t("absent"))
            });
        }
        let now = Utc::now();
        for key in &keys {
            let empty = Pool {
                key: key.clone(),
                ..Default::default()
            };
            let p = self
                .snapshot
                .pools
                .iter()
                .find(|p| p.key == *key)
                .unwrap_or(&empty);
            let point = self.icons.get(key).and_then(|i| i.rect()).map(|r| POINT {
                x: r.position.x as i32,
                y: r.position.y as i32,
            });
            let size = sys::icon_size(point);
            let initial = !self.attempted;
            let pix = render::icon(&mut self.fonts, p, now, initial, size);
            let rgba = render::icon_rgba(&pix);
            let Ok(icon) = Icon::from_rgba(rgba.clone(), size, size) else {
                continue;
            };
            let tip = if key == "kotam" {
                "Kotam".into()
            } else {
                i18n::tooltip(p, now, initial)
            };
            if let Some(tray) = self.icons.get(key) {
                let _ = tray.set_icon(Some(icon));
                let _ = tray.set_tooltip(Some(tip));
                continue;
            }
            let builder = |icon: Icon| {
                TrayIconBuilder::new()
                    .with_menu(Box::new(self.menus.menu.clone()))
                    .with_menu_on_left_click(false)
                    .with_icon(icon)
                    .with_tooltip(tip.clone())
            };
            if !self.no_guid.contains(key)
                && let Some(id) = guid(key)
            {
                match builder(icon).with_guid(id).build() {
                    Ok(tray) => {
                        self.guid_icons.insert(key.clone());
                        self.icons.insert(key.clone(), tray);
                        continue;
                    }
                    Err(_) => self
                        .store
                        .log("GUID ile tepsi simgesi eklenemedi; GUID olmadan yeniden deneniyor"),
                }
            }
            if let Ok(icon) = Icon::from_rgba(rgba, size, size) {
                match builder(icon).build() {
                    Ok(tray) => {
                        self.icons.insert(key.clone(), tray);
                    }
                    Err(_) => self.store.log("Tepsi simgesi oluşturulamadı"),
                }
            }
        }
        let visible = self.icons.values().any(|i| i.rect().is_some());
        if icons_lost(&mut self.no_icon_since, visible, Instant::now()) {
            self.store
                .log("2 dakikadır hiçbir tepsi simgesi kurulamadı; uygulama kapanıyor");
            self.failed = true;
            unsafe {
                PostQuitMessage(1);
            }
        }
    }
    // Shows a balloon through a tray icon that the shell knows, preferring one
    // registered with its GUID. Returns false when nothing could be shown.
    fn notify(&self, message: &str) -> bool {
        let icons = || self.icons.iter().filter(|(_, icon)| icon.rect().is_some());
        let Some((key, tray)) = icons()
            .find(|(key, _)| self.guid_icons.contains(*key))
            .or_else(|| icons().next())
        else {
            return false;
        };
        balloon(
            tray,
            self.guid_icons.contains(key).then_some(key.as_str()),
            message,
        )
    }
    // Warnings are shown once per change of the warning set; one that could not be
    // shown yet (no tray icon) is retried later.
    fn notify_config(&mut self) {
        let current = self.config.warnings.clone();
        self.shown_warnings.retain(|w| current.contains(w));
        for warning in pending_warnings(&self.shown_warnings, &current) {
            if self.notify(i18n::t(warning)) {
                self.shown_warnings.push(warning);
            }
        }
    }
    fn update_config(&mut self, mut c: Config) {
        let old = &self.config;
        // Preserve session state and in-flight reads for providers unaffected by settings.
        let custom_changed = |key: &str| {
            let a = providers::custom_keys(old)
                .into_iter()
                .find(|(_, k)| k == key)
                .map(|(c, _)| c);
            let b = providers::custom_keys(&c)
                .into_iter()
                .find(|(_, k)| k == key)
                .map(|(c, _)| c);
            a != b
        };
        let mut previous = std::mem::take(&mut self.sources);
        for provider in providers::sources(&c) {
            let key = provider.key();
            let changed = match key {
                "codex" => old.codex_hesap != c.codex_hesap,
                "copilot" => old.copilot_gh_kullanici != c.copilot_gh_kullanici,
                "meshy" => old.meshy_aylik_kredi != c.meshy_aylik_kredi,
                key if !model::KNOWN.contains(&key) => custom_changed(key),
                _ => false,
            };
            if !changed && let Some(index) = previous.iter().position(|s| s.key == key) {
                self.sources.push(previous.remove(index));
            } else {
                self.next_source_id += 1;
                self.sources
                    .push(Source::new(self.next_source_id, provider));
            }
        }
        if c.dil != old.dil {
            i18n::install(&c.dil);
            self.pending_notices.clear();
        }
        let schedule = c.aralik_dk != old.aralik_dk;
        c.windows_ile_baslat = sys::autostart_enabled();
        self.config = c;
        self.config_modified = self.store.config_modified();
        self.menus.sync(&self.config);
        if schedule {
            self.schedule();
        }
        self.merge_sources();
        self.update_busy();
        self.sync_icons();
        self.notify_config();
        self.redraw();
    }
    fn reload_config(&mut self) {
        let modified = self.store.config_modified();
        if modified == self.config_modified {
            return;
        }
        match self.store.reload_config() {
            Ok(c) => self.update_config(c),
            Err(e) => {
                // Keep the last valid settings; the file is left as the user wrote it
                // and this version of it is reported only once.
                self.config_modified = modified;
                if e.downcast_ref::<InvalidConfig>().is_some() {
                    self.store
                        .log("Ayarlar okunamadı; son geçerli ayarlar kullanılıyor");
                    self.notify(i18n::t("settings_reload_failed"));
                } else {
                    self.store.log("Ayarlar yeniden yüklenemedi");
                }
            }
        }
    }
    fn update_busy(&mut self) {
        self.busy = self
            .sources
            .iter()
            .any(|s| s.started.is_some_and(|t| t.elapsed().as_secs() < 40));
        self.menus.refresh.set_enabled(!self.busy);
    }
    fn expire_fetches(&mut self) {
        let mut changed = false;
        for s in &mut self.sources {
            if s.started.is_some_and(|t| t.elapsed().as_secs() >= 40) {
                s.started = None;
                for pool in &mut s.pools {
                    pool.warnings.push(providers::Error::Timeout.to_string());
                    for w in &mut pool.windows {
                        w.unknown = true;
                    }
                }
                changed = true;
            }
        }
        if changed {
            self.store.log("Çekim zaman aşımı");
            self.merge_sources();
            self.update_busy();
            self.sync_icons();
            self.redraw();
        }
    }
    fn schedule(&mut self) {
        unsafe {
            if self.refresh_timer != 0 {
                let _ = KillTimer(None, self.refresh_timer);
            }
            self.refresh_timer = SetTimer(None, 0, self.config.aralik_dk * 60_000, None);
        }
    }
    fn refresh(&mut self) {
        self.reload_config();
        self.expire_fetches();
        let now = Instant::now();
        for source in &mut self.sources {
            if now < source.next {
                continue;
            }
            let Some(mut provider) = source.provider.take() else {
                continue;
            };
            if !provider.detect() {
                source.pools.clear();
                source.provider = Some(provider);
                continue;
            }
            if source.pools.is_empty() {
                source.pools.push(Pool {
                    key: provider.key().into(),
                    ..Default::default()
                });
            }
            source.next = now + provider.interval();
            source.started = Some(now);
            let id = source.id;
            let tx = self.tx.clone();
            let thread = self.thread;
            std::thread::spawn(move || {
                let pools = provider.read(&providers::NativeIo, Utc::now());
                send(&tx, thread, Event::Fetched(id, provider, pools));
            });
        }
        self.merge_sources();
        self.update_busy();
        self.sync_icons();
        self.redraw();
        self.schedule();
    }
    fn merge_sources(&mut self) {
        let mut pools: Vec<Pool> = Vec::new();
        for source in &self.sources {
            for pool in &source.pools {
                if let Some(previous) = pools.iter_mut().find(|p| p.key == pool.key) {
                    *previous = pool.clone();
                } else {
                    pools.push(pool.clone());
                }
            }
        }
        providers::limit_custom_pools(&mut pools);
        self.menus.sync_pools(&pools, &self.config);
        self.snapshot.pools = pools;
    }
    fn fetched(&mut self, id: u64, provider: Box<dyn providers::Provider>, pools: Vec<Pool>) {
        let Some(index) = self.sources.iter().position(|s| s.id == id) else {
            return;
        };
        let mut pools = self.sources[index].complete(provider, pools);
        self.merge_sources();
        pools.retain(|p| self.snapshot.pools.iter().any(|other| other.key == p.key));
        self.update_busy();
        self.attempted = true;
        self.menus.refresh.set_enabled(!self.busy);
        let now = Utc::now();
        let s = Snapshot {
            pools,
            measured: Some(now),
        };
        for p in &s.pools {
            let _ = self.menus.add_pool(&p.key, &self.config);
            // Raw output, paths, warnings or other potentially sensitive data are excluded.
            if model::KNOWN.contains(&p.key.as_str()) {
                let values = p
                    .windows
                    .iter()
                    .map(|w| {
                        w.left(now)
                            .map_or_else(|| "?".into(), |v| format!("{v:.0}%"))
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                self.store.log(&format!("{} {values}", p.key));
            }
        }
        match self.store.append(&s, now) {
            Ok(entries) => self.history.extend(entries),
            Err(_) => self.store.log("Geçmiş kaydedilemedi"),
        }
        self.history.retain(|h| h.time >= now - Duration::hours(24));
        let messages = self.notices.update(&s, now, self.config.bildirimler);
        if self.store.save_notices(&self.notices).is_ok() {
            self.pending_notices.extend(messages);
            if self.notice_timer == 0 {
                self.next_notice();
            }
        } else {
            self.store.log("Bildirim durumu kaydedilemedi");
        }
        self.merge_sources();
        self.snapshot.measured = Some(now);
        self.sync_icons();
        self.redraw();
    }
    fn next_notice(&mut self) {
        if !self.config.bildirimler {
            self.pending_notices.clear();
        }
        if let Some(message) = self.pending_notices.pop_front() {
            if !self.notify(&message) {
                self.store.log("Bildirim gösterilemedi");
            }
            if self.notice_timer == 0 {
                self.notice_timer = unsafe { SetTimer(None, 0, 10_000, None) };
            }
        } else if self.notice_timer != 0 {
            unsafe {
                let _ = KillTimer(None, self.notice_timer);
            }
            self.notice_timer = 0;
        }
    }
    fn toggle(&mut self, point: POINT, force: bool) {
        if self.panel.is_some() {
            if !force {
                self.panel = None;
            }
            return;
        }
        if !force
            && self
                .closed_on_tray
                .take()
                .is_some_and(|t| t.elapsed().as_millis() < 350)
        {
            return;
        }
        if self
            .snapshot
            .measured
            .is_none_or(|t| (Utc::now() - t).num_seconds() > 60)
        {
            self.refresh();
        }
        match Panel::open(point) {
            Ok(mut p) => {
                if p.redraw(&mut self.fonts, &self.snapshot, &self.history, self.busy)
                    .is_ok()
                {
                    p.show();
                    self.panel = Some(p);
                } else {
                    self.store.log("Panel çizilemedi");
                }
            }
            Err(_) => self.store.log("Panel açılamadı"),
        }
    }
    fn panel_event(&mut self, code: usize, value: isize) {
        let Some(p) = &mut self.panel else { return };
        match code {
            panel::CLOSE if p.hwnd.0 as isize == value => {
                let pt = cursor();
                if self.icons.values().filter_map(TrayIcon::rect).any(|r| {
                    pt.x as f64 >= r.position.x
                        && pt.x as f64 <= r.position.x + r.size.width as f64
                        && pt.y as f64 >= r.position.y
                        && pt.y as f64 <= r.position.y + r.size.height as f64
                }) {
                    self.closed_on_tray = Some(Instant::now());
                }
                self.panel = None;
            }
            panel::REFRESH if p.button_hit(value, self.busy) => self.refresh(),
            panel::SCROLL => {
                p.scroll = (p.scroll - value as f32 / 120.0 * 48.0).clamp(0.0, p.max_scroll);
                self.redraw();
            }
            panel::HOVER | panel::UNHOVER => {
                let hover = code == panel::HOVER && p.button_hit(value, self.busy);
                if hover != p.hover {
                    p.hover = hover;
                    self.redraw();
                }
            }
            panel::FADE if p.hwnd.0 as isize == value => p.fade(),
            _ => {}
        }
    }
    fn menu(&mut self, id: MenuId) -> bool {
        if id == *self.menus.quit.id() {
            return false;
        }
        if id == *self.menus.open.id() {
            self.toggle(cursor(), true);
            return true;
        }
        if id == *self.menus.refresh.id() {
            self.refresh();
            return true;
        }
        if id == *self.menus.settings.id() {
            sys::open_path(&self.store.settings());
            return true;
        }
        let previous_autostart = sys::autostart_enabled();
        let result = self.store.change_config(|c| {
            if id == *self.menus.notices.id() {
                c.bildirimler = self.menus.notices.is_checked();
            } else if id == *self.menus.auto.id() {
                let on = self.menus.auto.is_checked();
                if sys::set_autostart(on).is_ok() {
                    c.windows_ile_baslat = on;
                } else {
                    self.store.log("Windows başlangıç kaydı değiştirilemedi");
                }
            } else if let Some((key, item)) = self.menus.pools.iter().find(|(_, i)| id == *i.id()) {
                if item.is_checked() {
                    if !c.tepside.contains(key) {
                        c.tepside.push(key.clone());
                    }
                } else {
                    c.tepside.retain(|k| k != key);
                }
            } else if let Some((n, _)) = self.menus.intervals.iter().find(|(_, i)| id == *i.id()) {
                c.aralik_dk = *n;
            } else if let Some((language, _)) =
                self.menus.languages.iter().find(|(_, i)| id == *i.id())
            {
                c.dil = (*language).into();
            }
        });
        match result {
            Ok(c) => {
                self.update_config(c);
                self.refresh();
            }
            Err(e) => {
                if previous_autostart != sys::autostart_enabled() {
                    let _ = sys::set_autostart(previous_autostart);
                }
                if e.downcast_ref::<InvalidConfig>().is_some() {
                    // The file on disk is unusable: it is not overwritten.
                    self.config_modified = self.store.config_modified();
                    self.notify(i18n::t("settings_reload_failed"));
                }
                self.store.log("Ayarlar kaydedilemedi");
                self.menus.sync(&self.config);
            }
        }
        if !self.config.bildirimler {
            self.next_notice();
        }
        true
    }
    fn minute(&mut self) {
        let now = Utc::now();
        if self.last_prune != now.date_naive() && self.store.prune(now).is_ok() {
            self.last_prune = now.date_naive();
        }
        self.sync_icons();
        self.notify_config();
        self.redraw();
    }
}
fn run() -> Result<()> {
    if !sys::single_instance()? {
        return Ok(());
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let store = Storage::open().inspect_err(|_| {
        message_box("Depolama açılamadı. / Could not open storage.");
    })?;
    let mut config = match store.load_config() {
        Ok(c) => c,
        Err(_) => {
            store.log("Ayarlar okunamadı");
            message_box("Ayarlar okunamadı. / Could not read settings.");
            return Err(anyhow::anyhow!("Ayarlar okunamadı"));
        }
    };
    config.windows_ile_baslat = sys::autostart_enabled();
    i18n::install(&config.dil);
    let now = Utc::now();
    if store.prune(now).is_err() {
        store.log("Geçmiş budanamadı");
    }
    let history = store.history(now);
    let notices = store.load_notices();
    let fonts = Fonts::load().inspect_err(|_| {
        store.log("Yazı tipi yüklenemedi");
        message_box("Yazı tipi yüklenemedi. / Could not load font.");
    })?;
    panel::register()?;
    let menus = Menus::new(&config)?;
    let sources = providers::sources(&config)
        .into_iter()
        .enumerate()
        .map(|(index, provider)| Source::new(index as u64, provider))
        .collect::<Vec<_>>();
    let next_source_id = sources.len() as u64;
    let config_modified = store.config_modified();
    let mut msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut msg, None, WM_APP, WM_APP, PM_NOREMOVE);
    }
    let thread = unsafe { GetCurrentThreadId() };
    let (tx, rx) = mpsc::channel();
    let mt = tx.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        send(&mt, thread, Event::Menu(e.id))
    })));
    let tt = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            position,
            ..
        } = e
        {
            send(
                &tt,
                thread,
                Event::Tray(POINT {
                    x: position.x as i32,
                    y: position.y as i32,
                }),
            );
        }
    }));
    let mut app = App {
        store,
        config,
        fonts,
        menus,
        icons: BTreeMap::new(),
        guid_icons: HashSet::new(),
        no_guid: HashSet::new(),
        icon_pending: BTreeMap::new(),
        no_icon_since: None,
        failed: false,
        shown_warnings: Vec::new(),
        config_modified,
        next_source_id,
        snapshot: Snapshot::default(),
        sources,
        history,
        notices,
        panel: None,
        busy: false,
        attempted: false,
        tx,
        thread,
        refresh_timer: 0,
        notice_timer: 0,
        pending_notices: VecDeque::new(),
        last_prune: now.date_naive(),
        closed_on_tray: None,
    };
    app.refresh();
    app.notify_config();
    let heartbeat = unsafe { SetTimer(None, 0, 1000, None) };
    let minute = unsafe { SetTimer(None, 0, 60_000, None) };
    'messages: loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        // Thread messages can be lost during a native modal menu loop.
        // Drain on every message, including the one-second watchdog timer.
        while let Ok(e) = rx.try_recv() {
            match e {
                Event::Menu(id) => {
                    if !app.menu(id) {
                        break 'messages;
                    }
                }
                Event::Tray(p) => app.toggle(p, false),
                Event::Fetched(id, provider, pools) => app.fetched(id, provider, pools),
            }
        }
        match msg.message {
            WAKE if msg.hwnd.is_invalid() => {}
            WM_TIMER if msg.hwnd.is_invalid() && msg.wParam.0 == heartbeat => app.expire_fetches(),
            panel::PANEL_EVENT if msg.hwnd.is_invalid() => {
                app.panel_event(msg.wParam.0, msg.lParam.0)
            }
            WM_TIMER if msg.hwnd.is_invalid() && msg.wParam.0 == app.refresh_timer => app.refresh(),
            WM_TIMER if msg.hwnd.is_invalid() && msg.wParam.0 == minute => app.minute(),
            WM_TIMER if msg.hwnd.is_invalid() && msg.wParam.0 == app.notice_timer => {
                app.next_notice()
            }
            _ => unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
    }
    unsafe {
        let _ = KillTimer(None, heartbeat);
        let _ = KillTimer(None, minute);
        let _ = KillTimer(None, app.refresh_timer);
        if app.notice_timer != 0 {
            let _ = KillTimer(None, app.notice_timer);
        }
    }
    anyhow::ensure!(!app.failed, "Tepsi simgesi eklenemedi");
    Ok(())
}
fn live_args(args: &[std::ffi::OsString]) -> Result<(PathBuf, Option<&str>)> {
    anyhow::ensure!(
        args.len() == 2
            || (args.len() == 4 && args[2] == "--dil" && (args[3] == "tr" || args[3] == "en")),
        "Kullanım: --canli-png <yol> [--dil tr|en]"
    );
    anyhow::ensure!(!args[1].is_empty(), "PNG yolu boş");
    Ok((
        PathBuf::from(&args[1]),
        args.get(3).and_then(|s| s.to_str()),
    ))
}
fn live_snapshot(config: &Config, io: &dyn providers::Io) -> Snapshot {
    let mut pools: Vec<Pool> = Vec::new();
    for mut provider in providers::sources(config) {
        if provider.detect() {
            for pool in provider.read(io, Utc::now()) {
                if let Some(previous) = pools.iter_mut().find(|p| p.key == pool.key) {
                    *previous = pool;
                } else {
                    pools.push(pool);
                }
            }
        }
    }
    providers::limit_custom_pools(&mut pools);
    Snapshot {
        pools,
        measured: Some(Utc::now()),
    }
}
fn icon_file_key(key: &str) -> String {
    let mut name = String::new();
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            name.push(char::from(b));
        } else {
            name.push_str(&format!("%{b:02X}"));
        }
    }
    name
}
fn live_png(args: &[std::ffi::OsString]) -> Result<()> {
    let (path, lang) = live_args(args)?;
    let store = Storage::open()?;
    let config = store.load_config()?;
    i18n::install(lang.unwrap_or(&config.dil));
    let snapshot = live_snapshot(&config, &providers::NativeIo);
    let now = Utc::now();
    let mut fonts = Fonts::load()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent)?;
    render::panel(
        &mut fonts,
        &snapshot,
        &store.history(now),
        now,
        1.0,
        30_000.0,
        0.0,
        false,
        false,
    )
    .image
    .save_png(&path)?;
    for key in tray_keys(&config, &snapshot) {
        let empty = Pool {
            key: key.clone(),
            ..Default::default()
        };
        let pool = snapshot
            .pools
            .iter()
            .find(|p| p.key == key)
            .unwrap_or(&empty);
        render::icon(&mut fonts, pool, now, false, 32)
            .save_png(parent.join(format!("simge-{}-32.png", icon_file_key(&key))))?;
    }
    Ok(())
}
fn debug(args: &[std::ffi::OsString]) -> Result<bool> {
    let Some(mode) = args.first().and_then(|s| s.to_str()) else {
        return Ok(false);
    };
    if mode == "--canli-png" {
        live_png(args)?;
        return Ok(true);
    }
    if !["--panel-png", "--simge-png"].contains(&mode) {
        return Ok(false);
    }
    anyhow::ensure!(
        (args.len() == 4 || (args.len() == 6 && args[4] == "--dil")) && args[2] == "--ornek",
        "Kullanım: --panel-png <yol> --ornek <json> veya --simge-png <klasör> --ornek <json>"
    );
    i18n::install(args.get(5).and_then(|s| s.to_str()).unwrap_or("tr"));
    let mut value: serde_json::Value =
        providers::read_json(std::path::Path::new(&args[3])).map_err(|e| anyhow::anyhow!("{e}"))?;
    let now = value
        .as_object_mut()
        .and_then(|m| m.remove("_ornek_zamani"))
        .and_then(|v| v.as_str()?.parse().ok())
        .unwrap_or_else(Utc::now);
    let history: Vec<History> = value
        .as_object_mut()
        .and_then(|m| m.remove("_ornek_gecmis"))
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    let mut snapshot = model::parse(&value.to_string(), now)?;
    snapshot.pools.retain(|p| value[&p.key].is_object());
    let path = PathBuf::from(&args[1]);
    let mut fonts = Fonts::load()?;
    if mode == "--panel-png" {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        render::panel(
            &mut fonts, &snapshot, &history, now, 1.0, 30_000.0, 0.0, false, false,
        )
        .image
        .save_png(&path)?;
    } else if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("png"))
    {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        render::icon_sheet(&mut fonts, &snapshot, now).save_png(path)?;
    } else {
        std::fs::create_dir_all(&path)?;
        for (index, p) in snapshot.pools.iter().enumerate() {
            let key = if model::KNOWN.contains(&p.key.as_str()) {
                p.key.clone()
            } else {
                format!("havuz-{index}")
            };
            for size in [16, 24, 32] {
                render::icon(&mut fonts, p, now, false, size)
                    .save_png(path.join(format!("{key}-{size}.png")))?;
            }
        }
    }
    Ok(true)
}
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = debug(&args)
        .and_then(|done| if done { Ok(()) } else { run() })
        .context("Kotam başlatılamadı");
    if result.is_err() {
        std::process::exit(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_workflow_separates_build_and_publish_permissions() {
        let workflow = include_str!("../.github/workflows/release.yml").replace("\r\n", "\n");
        let (build, publish) = workflow.split_once("  release:\n").unwrap();
        assert!(build.contains("contents: read"));
        assert!(!build.contains("contents: write"));
        assert!(build.contains("persist-credentials: false"));
        assert!(build.contains("cargo build --locked --release"));
        assert!(build.contains("actions/upload-artifact@"));
        assert!(publish.contains("needs: build"));
        assert!(publish.contains("contents: write"));
        assert!(publish.contains("actions/download-artifact@"));
        assert!(publish.contains("gh release create"));
        assert!(!publish.contains("cargo ") && !publish.contains("actions/checkout"));
        let ci = include_str!("../.github/workflows/ci.yml");
        assert!(ci.contains("contents: read") && ci.contains("persist-credentials: false"));
        for line in workflow
            .lines()
            .chain(ci.lines())
            .filter(|line| line.contains("uses: "))
        {
            let hash = line.split_once('@').unwrap().1;
            assert_eq!(hash.len(), 40);
            assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
    #[test]
    fn tray_guid_depends_on_executable_and_key() {
        let path = std::path::Path::new(r"C:\Tools\kotam.exe");
        assert_eq!(guid_for(path, "codex"), guid_for(path, "codex"));
        assert_ne!(guid_for(path, "codex"), guid_for(path, "claude"));
        assert_ne!(
            guid_for(path, "codex"),
            guid_for(std::path::Path::new(r"C:\Downloads\kotam.exe"), "codex")
        );
    }
    #[test]
    fn warnings_are_shown_only_when_the_set_changes() {
        assert_eq!(pending_warnings(&[], &["a", "b"]), ["a", "b"]);
        assert!(pending_warnings(&["a", "b"], &["a", "b"]).is_empty());
        assert!(pending_warnings(&["a", "b"], &["b"]).is_empty());
        assert_eq!(pending_warnings(&["a", "b"], &["a", "c"]), ["c"]);
        assert_eq!(pending_warnings(&[], &["a", "a"]), ["a"]);
    }
    #[test]
    fn app_quits_only_after_two_minutes_without_any_icon() {
        let start = Instant::now();
        let mut since = None;
        assert!(!icons_lost(&mut since, false, start));
        assert!(!icons_lost(&mut since, false, start + ICON_GRACE / 2));
        // An icon appears (for example after TaskbarCreated): the countdown restarts.
        assert!(!icons_lost(&mut since, true, start + ICON_GRACE / 2));
        assert!(since.is_none());
        let later = start + ICON_GRACE;
        assert!(!icons_lost(&mut since, false, later));
        assert!(!icons_lost(&mut since, false, later + ICON_GRACE / 2));
        assert!(icons_lost(&mut since, false, later + ICON_GRACE));
    }
    #[test]
    fn live_png_arguments() {
        let args = |values: &[&str]| {
            values
                .iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>()
        };
        let a = args(&["--canli-png", "panel with spaces.png"]);
        assert_eq!(
            live_args(&a).unwrap(),
            (PathBuf::from("panel with spaces.png"), None)
        );
        let a = args(&["--canli-png", "panel.png", "--dil", "en"]);
        assert_eq!(live_args(&a).unwrap().1, Some("en"));
        let a = args(&["--canli-png", "panel.png", "--dil", "tr"]);
        assert_eq!(live_args(&a).unwrap().1, Some("tr"));
        for values in [
            vec!["--canli-png"],
            vec!["--canli-png", ""],
            vec!["--canli-png", "panel.png", "--dil"],
            vec!["--canli-png", "panel.png", "--dil", "de"],
            vec!["--canli-png", "panel.png", "--ornek", "example.json"],
        ] {
            assert!(live_args(&args(&values)).is_err());
        }
        assert_eq!(icon_file_key("../x"), "%2E%2E%2Fx");
    }
}
