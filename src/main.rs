#![windows_subsystem = "windows"]
mod coalesce;
mod fetch;
mod i18n;
mod io;
mod model;
mod native_tray;
mod panel;
mod providers;
mod render;
mod storage;
mod sys;
mod taskbar;
mod theme;
mod tooltip;
mod widget;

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
use storage::{Config, History, Notices, Storage};
use tray_icon::menu::{
    CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::*,
    },
};

const WAKE: u32 = WM_APP + 1;
enum Event {
    Menu(MenuId),
    Detected(u64),
    Fetched(u64, Box<dyn providers::Provider>, Vec<Pool>, bool),
    Shell(usize, isize),
    Panel(usize, isize),
    Io(io::Reply),
    Taskbar(taskbar::Update),
}
#[derive(Clone)]
struct Events {
    tx: Sender<Event>,
    hwnd: isize,
}
impl Events {
    fn send(&self, event: Event) -> bool {
        if self.tx.send(event).is_err() {
            return false;
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WAKE, WPARAM(0), LPARAM(0));
        }
        true
    }
}
thread_local! {
    static WINDOW_EVENTS: std::cell::OnceCell<Events> = const { std::cell::OnceCell::new() };
}
/// False when the event could not be queued (no sink yet, or the channel is closed).
fn window_event(event: Event) -> bool {
    WINDOW_EVENTS.with(|sink| sink.get().is_some_and(|sink| sink.send(event)))
}
struct Menus {
    menu: Menu,
    open: MenuItem,
    refresh: MenuItem,
    pool_menu: Submenu,
    widget_enabled: CheckMenuItem,
    widget_menu: Submenu,
    widget_pools: BTreeMap<String, CheckMenuItem>,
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
        let widget_enabled = CheckMenuItem::new(i18n::t("widget"), true, c.gorev_cubugu, None);
        let widget_menu = Submenu::new(i18n::t("widget_pools"), true);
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
            &widget_enabled,
            &widget_menu,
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
            widget_enabled,
            widget_menu,
            widget_pools: BTreeMap::new(),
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
            let item = CheckMenuItem::new(
                model::pool_name(key),
                true,
                c.gorev_cubugu_havuzlar.iter().any(|k| k == key),
                None,
            );
            self.widget_menu.append(&item)?;
            self.widget_pools.insert(key.into(), item);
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
        self.widget_pools.retain(|key, item| {
            if keys.contains(key) {
                true
            } else {
                let _ = self.widget_menu.remove(item);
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
        self.widget_enabled.set_text(i18n::t("widget"));
        self.widget_enabled.set_checked(c.gorev_cubugu);
        self.widget_menu.set_text(i18n::t("widget_pools"));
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
/// A thread timer message for `id`; id 0 means "timer not active" and never matches.
fn timer_id_matches(is_thread_message: bool, wparam: usize, id: usize) -> bool {
    is_thread_message && id != 0 && wparam == id
}
fn timer_is(msg: &MSG, id: usize) -> bool {
    timer_id_matches(msg.hwnd.is_invalid(), msg.wParam.0, id)
}
fn rect_center(r: RECT) -> POINT {
    POINT {
        x: r.left + (r.right - r.left) / 2,
        y: r.top + (r.bottom - r.top) / 2,
    }
}
fn contains(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x <= r.right && p.y >= r.top && p.y <= r.bottom
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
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
/// Single gate for tray balloons: nothing is shown while notifications are off.
fn balloon_allowed(enabled: bool) -> bool {
    enabled
}
/// The settings-reload note is cleared only by a successful load; an I/O error
/// (`Err(false)`) keeps whatever was known, and an invalid file sets it.
fn reload_failed_after<T>(current: bool, result: &Result<Option<T>, bool>) -> bool {
    match result {
        Ok(Some(_)) => false,
        Ok(None) | Err(false) => current,
        Err(true) => true,
    }
}
/// Application warnings shown in the panel instead of balloons while notifications are off.
fn app_notes(
    enabled: bool,
    config_warnings: &[&'static str],
    fallback: bool,
    reload_failed: bool,
) -> Vec<&'static str> {
    if balloon_allowed(enabled) {
        return Vec::new();
    }
    let mut notes = pending_warnings(&[], config_warnings);
    if fallback {
        notes.push("widget_fallback");
    }
    if reload_failed {
        notes.push("settings_reload_failed");
    }
    notes.dedup();
    notes
}
const ICON_GRACE: std::time::Duration = std::time::Duration::from_secs(120);
const GUID_RETRY: std::time::Duration = std::time::Duration::from_secs(60);
/// True when no tray icon has been installed for `ICON_GRACE`.
fn icons_lost(since: &mut Option<Instant>, visible: bool, now: Instant) -> bool {
    if visible {
        *since = None;
        false
    } else {
        now.duration_since(*since.get_or_insert(now)) >= ICON_GRACE
    }
}
/// Run the first event immediately, then coalesce any suppressed events
/// into one dispatch at the end of the one-second window.
#[derive(Default)]
struct Debounce {
    last: Option<Instant>,
    pending: bool,
}
impl Debounce {
    fn request(&mut self, now: Instant) -> bool {
        self.pending = true;
        self.take_due(now)
    }
    fn take_due(&mut self, now: Instant) -> bool {
        if self.pending
            && self
                .last
                .is_none_or(|t| now.duration_since(t).as_secs() >= 1)
        {
            self.last = Some(now);
            self.pending = false;
            true
        } else {
            false
        }
    }
}
const SHELL_CHANGES: [usize; 3] = [widget::RESTART, widget::CHANGED, widget::THEME];
fn record_widget_failure(failures: &mut VecDeque<Instant>, now: Instant) -> bool {
    failures.retain(|t| now.duration_since(*t).as_secs() <= 30);
    failures.push_back(now);
    failures.len() >= 3
}
struct App {
    io: io::Worker,
    exe: PathBuf,
    shell: taskbar::State,
    config: Config,
    fonts: Fonts,
    menus: Menus,
    icons: BTreeMap<String, native_tray::Tray>,
    no_guid: BTreeMap<String, Instant>,
    next_icon_id: u32,
    widget: Option<widget::Widget>,
    observer: widget::Observer,
    widget_timer: usize,
    fallback: bool,
    fallback_notified: bool,
    reload_failed: bool,
    reload_notified: bool,
    widget_failures: VecDeque<Instant>,
    shell_debounce: [Debounce; 3],
    debounce_timer: usize,
    widget_hidden: bool,
    no_icon_since: Option<Instant>,
    failed: bool,
    shown_warnings: Vec<&'static str>,
    reload_pending: bool,
    next_source_id: u64,
    snapshot: Snapshot,
    sources: Vec<Source>,
    history: Vec<History>,
    notices: Notices,
    panel: Option<Panel>,
    busy: bool,
    attempted: bool,
    events: Events,
    refresh_timer: usize,
    notice_timer: usize,
    pending_notices: VecDeque<String>,
    closed_on_tray: Option<Instant>,
    /// A panel event changed something; one redraw follows when the queue is drained.
    redraw_pending: bool,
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
    if config.gorev_cubugu || keys.is_empty() {
        keys.push("kotam".into());
    }
    keys
}
impl Source {
    fn new(id: u64, provider: Box<dyn providers::Provider>) -> Self {
        Self {
            id,
            key: provider.key().into(),
            started: None,
            provider: Some(provider),
            pools: Vec::new(),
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
    fn widget_update(&mut self, update_data: bool) {
        let selected = widget::keys(&self.config, &self.snapshot);
        let old_fallback = self.fallback;
        if !self.config.gorev_cubugu || selected.is_empty() {
            self.widget = None;
            self.widget_hidden = false;
            self.fallback = false;
            self.fallback_notified = false;
            self.widget_failures.clear();
        } else {
            if self.widget.as_ref().is_some_and(|w| !w.alive()) {
                self.widget = None;
            }
            let created = self.widget.is_none();
            if created
                && self
                    .widget_failures
                    .back()
                    .is_some_and(|t| t.elapsed().as_secs() < 2)
            {
                self.animation_timer();
                return;
            }
            if created {
                self.widget = widget::Widget::new().ok();
            }
            let result = match self.widget.as_mut() {
                Some(w) if created || update_data => w.sync(
                    &mut self.fonts,
                    &self.snapshot,
                    &selected,
                    Utc::now(),
                    &self.shell,
                ),
                Some(w) => w.reposition(&mut self.fonts, false, &self.shell),
                None => Err(anyhow::anyhow!("Widget unavailable")),
            };
            match result {
                Ok(visible) => {
                    self.fallback = false;
                    self.fallback_notified = false;
                    self.widget_failures.clear();
                    if !visible && !self.widget_hidden {
                        self.io.log("Görev çubuğu göstergesi için yeterli yer yok");
                    }
                    self.widget_hidden = !visible;
                }
                Err(_) => {
                    self.widget = None;
                    self.fallback |=
                        record_widget_failure(&mut self.widget_failures, Instant::now());
                    if self.fallback && !old_fallback {
                        self.io.log("Görev çubuğu göstergesi oluşturulamadı");
                    }
                }
            }
        }
        self.animation_timer();
        if self.fallback != old_fallback && !self.config.bildirimler {
            self.redraw();
        }
    }
    fn animation_timer(&mut self) {
        let active = self.widget.as_ref().is_some_and(widget::Widget::active);
        unsafe {
            if active && self.widget_timer == 0 {
                self.widget_timer = SetTimer(None, 0, 16, None);
            } else if !active && self.widget_timer != 0 {
                let _ = KillTimer(None, self.widget_timer);
                self.widget_timer = 0;
            }
        }
    }
    fn animation_frame(&mut self) {
        if let Some(w) = &mut self.widget
            && w.draw(&mut self.fonts).is_err()
        {
            self.widget = None;
            self.sync_icons();
        }
        self.animation_timer();
    }
    fn apply_shell_change(&mut self, event: usize) {
        match event {
            widget::RESTART => {
                taskbar::nudge();
                self.shell.clear_edge();
                self.widget = None;
                self.icons.clear();
                self.no_guid.clear();
                self.sync_icons();
            }
            widget::CHANGED => self.sync_icons(),
            widget::THEME => {
                // Settings changes (auto-hide, work area) need a fresh measurement too.
                taskbar::nudge();
                if theme::refresh() {
                    theme::menu_theme();
                    if let Some(p) = &mut self.panel {
                        p.update_theme();
                    }
                    self.sync_icons();
                    self.redraw();
                }
            }
            _ => {}
        }
    }
    fn flush_shell_changes(&mut self) {
        let now = Instant::now();
        for (index, code) in SHELL_CHANGES.into_iter().enumerate() {
            if self.shell_debounce[index].take_due(now) {
                self.apply_shell_change(code);
            }
        }
        let pending = self.shell_debounce.iter().any(|d| d.pending);
        unsafe {
            if pending && self.debounce_timer == 0 {
                self.debounce_timer = SetTimer(None, 0, 100, None);
            } else if !pending && self.debounce_timer != 0 {
                let _ = KillTimer(None, self.debounce_timer);
                self.debounce_timer = 0;
            }
        }
    }
    fn shell_event(&mut self, event: usize, value: isize) {
        let (event, value) = widget::latest(event, value);
        widget::dequeued(event);
        if let Some(index) = SHELL_CHANGES.iter().position(|&code| code == event) {
            if self.shell_debounce[index].request(Instant::now()) {
                self.apply_shell_change(event);
            }
            return;
        }
        match event {
            widget::LEFT => {
                if let Some(w) = &mut self.widget {
                    let _ = w.hover(&mut self.fonts, None);
                    if let Some(bounds) = w.bounds() {
                        self.toggle(false, Some(rect_center(bounds)));
                    }
                }
            }
            widget::TRAY_LEFT => {
                let anchor = self.tray_anchor();
                self.toggle(false, Some(anchor));
            }
            widget::RIGHT | widget::TRAY_RIGHT => {
                if let Some(w) = &mut self.widget {
                    let _ = w.hover(&mut self.fonts, None);
                }
                self.show_menu(None);
                self.close_panel("gösterge sağ tıklandı", false);
            }
            widget::MOVE | widget::LEAVE => {
                if let Some(w) = &mut self.widget {
                    let _ = w.hover(
                        &mut self.fonts,
                        (event == widget::MOVE && self.panel.is_none())
                            .then_some(value as i16 as i32),
                    );
                }
            }
            _ => {}
        }
    }
    /// Returns true when the anchored menu produced a command selection.
    fn show_menu(&self, anchor: Option<(HWND, POINT)>) -> bool {
        let mut chosen = false;
        unsafe {
            let hwnd = anchor.map_or(self.observer.0, |(owner, _)| owner);
            if let Some((_, point)) = anchor {
                // Use the same native menu and muda command handler, with bottom
                // alignment so it opens directly above the settings button.
                self.menus
                    .menu
                    .attach_menu_subclass_for_hwnd(hwnd.0 as isize);
                let menu = HMENU(self.menus.menu.hpopupmenu() as *mut _);
                let selected = TrackPopupMenu(
                    menu,
                    TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
                    point.x,
                    point.y,
                    None,
                    hwnd,
                    None,
                );
                if selected.0 > 0 {
                    chosen = true;
                    SendMessageW(
                        hwnd,
                        WM_COMMAND,
                        Some(WPARAM(selected.0 as usize)),
                        Some(LPARAM(0)),
                    );
                }
                self.menus
                    .menu
                    .detach_menu_subclass_from_hwnd(hwnd.0 as isize);
            } else {
                let _ = SetForegroundWindow(hwnd);
                self.menus
                    .menu
                    .show_context_menu_for_hwnd(hwnd.0 as isize, None);
            }
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }
        chosen
    }
    fn redraw(&mut self) {
        self.redraw_pending = false;
        self.snapshot.app_notes = app_notes(
            self.config.bildirimler,
            &self.config.warnings,
            self.fallback,
            self.reload_failed,
        );
        if let Some(p) = &mut self.panel
            && p.redraw(&mut self.fonts, &self.snapshot, &self.history, self.busy)
                .is_err()
        {
            self.io.log("Panel çizilemedi");
            self.panel = None;
        }
    }
    fn sync_icons(&mut self) {
        self.widget_update(true);
        self.sync_tray();
    }
    fn sync_tray(&mut self) {
        let selected = widget::keys(&self.config, &self.snapshot);
        let mut keys = tray_keys(&self.config, &self.snapshot);
        if self.fallback || (!self.config.gorev_cubugu && self.config.tepside.is_empty()) {
            for key in &selected {
                if !keys.contains(key) {
                    keys.push(key.clone());
                }
            }
        }
        keys.dedup();
        self.icons.retain(|key, _| keys.contains(key));
        self.no_guid.retain(|key, _| keys.contains(key));
        for (key, item) in &self.menus.widget_pools {
            let detected = self.snapshot.pools.iter().any(|p| &p.key == key);
            item.set_enabled(detected && !(selected.len() == 1 && selected.contains(key)));
            item.set_checked(selected.contains(key));
            item.set_text(if detected {
                model::pool_name(key).to_owned()
            } else {
                format!("{} · {}", model::pool_name(key), i18n::t("absent"))
            });
        }
        for (key, item) in &self.menus.pools {
            let detected = self.snapshot.pools.iter().any(|p| &p.key == key);
            item.set_enabled(
                detected
                    && !(self.config.tepside.is_empty()
                        && !self.config.gorev_cubugu
                        && selected.len() == 1
                        && selected.contains(key)),
            );
            item.set_checked(keys.contains(key));
            item.set_text(if detected {
                model::pool_name(key).to_owned()
            } else {
                format!("{} · {}", model::pool_name(key), i18n::t("absent"))
            });
        }
        let now = Utc::now();
        let mut add_failed = false;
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
                x: r.left,
                y: r.top,
            });
            let size = sys::icon_size(point);
            let initial = !self.attempted;
            let Some(pix) = render::icon(
                &mut self.fonts,
                p,
                now,
                initial,
                size,
                theme::current().taskbar,
            ) else {
                continue;
            };
            let rgba = render::icon_rgba(&pix);
            let tip = if key == "kotam" {
                "Kotam".into()
            } else {
                i18n::tooltip(p, now, initial)
            };
            let logo = key == "kotam";
            let retry_guid = self
                .no_guid
                .get(key)
                .is_none_or(|t| t.elapsed() >= GUID_RETRY);
            if let Some(tray) = self.icons.get_mut(key) {
                if tray
                    .update(size, &rgba, logo, &tip, point.is_some())
                    .is_ok()
                {
                    if !self.no_guid.contains_key(key) || !retry_guid {
                        continue;
                    }
                } else {
                    self.icons.remove(key);
                }
            }
            if retry_guid {
                let id = guid_for(&self.exe, key);
                self.next_icon_id += 1;
                match native_tray::Tray::new(
                    self.observer.0,
                    self.next_icon_id,
                    Some(id),
                    size,
                    &rgba,
                    logo,
                    &tip,
                ) {
                    Ok(tray) => {
                        self.no_guid.remove(key);
                        // Fill the rectangle cache in the turn the icon is added.
                        let _ = tray.rect();
                        self.icons.insert(key.clone(), tray);
                        continue;
                    }
                    Err(e) => {
                        add_failed |= e.downcast_ref::<native_tray::AddFailed>().is_some();
                        self.no_guid.insert(key.clone(), Instant::now());
                        self.io.log(
                            "GUID ile tepsi simgesi eklenemedi; GUID olmadan yeniden deneniyor",
                        );
                    }
                }
            }
            if self.icons.get_mut(key).is_some_and(|tray| {
                tray.update(size, &rgba, logo, &tip, point.is_some())
                    .is_ok()
            }) {
                continue;
            }
            self.icons.remove(key);
            self.next_icon_id += 1;
            match native_tray::Tray::new(
                self.observer.0,
                self.next_icon_id,
                None,
                size,
                &rgba,
                logo,
                &tip,
            ) {
                Ok(tray) => {
                    let _ = tray.rect();
                    self.icons.insert(key.clone(), tray);
                }
                Err(e) => {
                    add_failed |= e.downcast_ref::<native_tray::AddFailed>().is_some();
                    self.io.log("Tepsi simgesi oluşturulamadı");
                }
            }
        }
        self.notify_reload_failed();
        if self.fallback && !self.fallback_notified && self.notify(i18n::t("widget_fallback")) {
            self.fallback_notified = true;
        }
        let visible =
            !self.icons.is_empty() || self.widget.as_ref().is_some_and(widget::Widget::visible);
        if icons_lost(
            &mut self.no_icon_since,
            visible || !add_failed,
            Instant::now(),
        ) {
            self.io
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
        balloon_allowed(self.config.bildirimler)
            && self.icons.values().any(|tray| tray.balloon(message))
    }
    // A reload failure that happened while notifications were off is shown once
    // as a balloon when they are turned on.
    fn notify_reload_failed(&mut self) {
        if self.reload_failed
            && !self.reload_notified
            && self.notify(i18n::t("settings_reload_failed"))
        {
            self.reload_notified = true;
        }
    }
    // Warnings are shown once per change of the warning set; one that could not be
    // shown yet (no tray icon) is retried later.
    fn notify_config(&mut self) {
        self.notify_reload_failed();
        let current = self.config.warnings.clone();
        self.shown_warnings.retain(|w| current.contains(w));
        for warning in pending_warnings(&self.shown_warnings, &current) {
            if self.notify(i18n::t(warning)) {
                self.shown_warnings.push(warning);
            }
        }
    }
    fn update_config(&mut self, c: Config, providers: Vec<Box<dyn providers::Provider>>) {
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
        for provider in providers {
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
        self.config = c;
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
    fn io_reply(&mut self, reply: io::Reply) {
        match reply {
            io::Reply::Config { reload, result } => {
                if reload {
                    self.reload_pending = false;
                }
                self.reload_failed = reload_failed_after(self.reload_failed, &result);
                match result {
                    Ok(Some(loaded)) => {
                        self.reload_notified = false;
                        self.update_config(loaded.config, loaded.providers)
                    }
                    Ok(None) => (),
                    Err(invalid) => {
                        if invalid {
                            self.reload_notified = self.notify(i18n::t("settings_reload_failed"));
                        }
                        self.menus.sync(&self.config);
                        self.sync_tray();
                        self.redraw();
                    }
                }
                if !self.config.bildirimler {
                    self.next_notice();
                }
                self.refresh_sources();
            }
            io::Reply::History(entries) => {
                self.history.extend(entries);
                self.history
                    .retain(|h| h.time >= Utc::now() - Duration::hours(24));
                self.redraw();
            }
            io::Reply::Notices(lang, messages) => {
                if lang == i18n::current() && self.config.bildirimler {
                    self.pending_notices.extend(messages);
                    if self.notice_timer == 0 {
                        self.next_notice();
                    }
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
            self.io.log("Çekim zaman aşımı");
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
        if !self.reload_pending {
            self.reload_pending = true;
            self.io.reload();
        }
    }
    fn refresh_sources(&mut self) {
        self.expire_fetches();
        let now = Instant::now();
        for source in &mut self.sources {
            if now < source.next {
                continue;
            }
            let Some(mut provider) = source.provider.take() else {
                continue;
            };
            source.next = now + provider.interval();
            source.started = Some(now);
            let id = source.id;
            let events = self.events.clone();
            std::thread::spawn(move || {
                let detected = provider.detect();
                let pools = if detected {
                    events.send(Event::Detected(id));
                    provider.read(&providers::NativeIo, Utc::now())
                } else {
                    Vec::new()
                };
                events.send(Event::Fetched(id, provider, pools, detected));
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
    fn detected(&mut self, id: u64) {
        if let Some(source) = self.sources.iter_mut().find(|s| s.id == id)
            && source.pools.is_empty()
        {
            source.pools.push(Pool {
                key: source.key.clone(),
                ..Default::default()
            });
            self.merge_sources();
            self.sync_icons();
            self.redraw();
        }
    }
    fn fetched(
        &mut self,
        id: u64,
        provider: Box<dyn providers::Provider>,
        pools: Vec<Pool>,
        detected: bool,
    ) {
        let Some(index) = self.sources.iter().position(|s| s.id == id) else {
            return;
        };
        self.sources[index].next = if detected {
            Instant::now() + provider.interval()
        } else {
            Instant::now()
        };
        let mut pools = self.sources[index].complete(provider, pools);
        if !detected {
            self.merge_sources();
            self.update_busy();
            self.sync_icons();
            self.redraw();
            return;
        }
        self.merge_sources();
        pools.retain(|p| self.snapshot.pools.iter().any(|other| other.key == p.key));
        self.update_busy();
        self.attempted |= detected;
        self.menus.refresh.set_enabled(!self.busy);
        let now = Utc::now();
        let s = Snapshot {
            pools,
            measured: Some(now),
            ..Default::default()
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
                self.io.log(&format!("{} {values}", p.key));
            }
        }
        self.io.append(s.clone(), now);
        let messages = self.notices.update(&s, now, self.config.bildirimler);
        self.io
            .save_notices(self.notices.clone(), i18n::current(), messages);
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
                self.io.log("Bildirim gösterilemedi");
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
    /// Where a tray click happened: the pointer when it is on a tray icon, otherwise
    /// (keyboard activation) the icon's last known rectangle. Never asks the shell.
    fn tray_anchor(&self) -> POINT {
        let pt = cursor();
        let rects: Vec<RECT> = self
            .icons
            .values()
            .filter_map(native_tray::Tray::cached_rect)
            .collect();
        if rects.iter().any(|r| contains(r, pt)) {
            return pt;
        }
        rects.first().map_or(pt, |r| rect_center(*r))
    }
    /// Opens or closes the panel; `anchor` picks the monitor (the pointer when `None`).
    fn toggle(&mut self, force: bool, anchor: Option<POINT>) {
        if let Some(p) = &mut self.panel {
            if force && p.closing() {
                self.panel = None;
            } else {
                if !force && !p.closing() {
                    self.io.log("Panel kapandı: gösterge tekrar tıklandı");
                    if p.close() {
                        self.panel = None;
                    }
                }
                return;
            }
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
        if let Some(w) = &mut self.widget {
            let _ = w.hover(&mut self.fonts, None);
        }
        match Panel::open(anchor.unwrap_or_else(cursor), self.shell.hidden()) {
            Ok(mut p) => {
                if p.redraw(&mut self.fonts, &self.snapshot, &self.history, self.busy)
                    .is_ok()
                {
                    match p.show() {
                        Ok(foreground) => {
                            if !foreground {
                                self.io.log("Panel ön planı alamadı; dış tıklama izleniyor");
                            }
                            self.panel = Some(p);
                        }
                        Err(_) => self.io.log("Panel açılamadı: odak zamanlayıcısı"),
                    }
                } else {
                    self.io.log("Panel çizilemedi");
                }
            }
            Err(_) => self.io.log("Panel açılamadı"),
        }
    }
    /// Draws the panel once for everything the drained event queue changed.
    fn flush_redraw(&mut self) {
        if std::mem::take(&mut self.redraw_pending) {
            self.redraw();
        }
    }
    fn panel_event(&mut self, code: usize, value: isize) {
        let (code, value) = panel::latest(code, value);
        let Some(p) = &mut self.panel else { return };
        match code {
            panel::CLOSE | panel::FOCUS_LOST | panel::ESCAPE
                if p.hwnd.0 as isize == value && !p.closing() =>
            {
                if code != panel::FOCUS_LOST || unsafe { GetForegroundWindow() } != p.hwnd {
                    self.close_panel(
                        match code {
                            panel::FOCUS_LOST => "odak kaybı",
                            panel::ESCAPE => "Esc",
                            _ => "pencere kapatma",
                        },
                        code == panel::FOCUS_LOST,
                    );
                }
            }
            panel::POLL if p.hwnd.0 as isize == value => {
                if p.poll_outside_click() {
                    self.close_panel("dış tıklama", true);
                } else if p.sync_foreground() {
                    self.redraw_pending = true;
                }
            }
            panel::REFRESH if !p.closing() => match p.button_hit(value, self.busy) {
                Some(render::Button::Refresh) => self.refresh(),
                Some(render::Button::Settings) => {
                    p.set_hover(&mut self.fonts, None, self.busy);
                    p.finish_open();
                    let anchor = (p.hwnd, p.menu_anchor());
                    p.begin_menu();
                    let _ = self.show_menu(Some(anchor));
                    match self.panel.as_mut().map(|p| p.end_menu()) {
                        Some(panel::MenuEnd::Lost) => {
                            self.close_panel("odak kaybı", true);
                            return;
                        }
                        Some(panel::MenuEnd::Unfocused) => self
                            .io
                            .log("Panel menü sonrası ön planı alamadı; dış tıklama izleniyor"),
                        _ => {}
                    }
                    self.redraw();
                }
                None => {
                    if p.click_card(value, &self.snapshot) {
                        self.redraw_pending = true;
                    }
                }
            },
            panel::KEY if !p.closing() => {
                if p.key(value, &self.snapshot) {
                    self.redraw_pending = true;
                }
            }
            panel::EXPAND if p.hwnd.0 as isize == value && !p.closing() => {
                p.animation_step();
                self.redraw_pending = true;
            }
            panel::ACTIVATION if p.hwnd.0 as isize == value && !p.closing() => {
                if p.sync_foreground() {
                    self.redraw_pending = true;
                }
            }
            panel::SCROLL if !p.closing() => {
                p.scroll = (p.scroll - value as f32 / 120.0 * 48.0).clamp(0.0, p.max_scroll);
                self.redraw_pending = true;
            }
            panel::HOVER | panel::UNHOVER if !p.closing() => {
                if p.set_hover(
                    &mut self.fonts,
                    (code == panel::HOVER).then_some(value),
                    self.busy,
                ) {
                    self.redraw_pending = true;
                }
            }
            panel::FADE if p.hwnd.0 as isize == value && p.fade() => {
                self.panel = None;
            }
            _ => {}
        }
    }
    fn close_panel(&mut self, reason: &str, check_tray: bool) {
        let Some(p) = &mut self.panel else { return };
        if p.closing() {
            return;
        }
        if check_tray {
            let pt = cursor();
            if self
                .widget
                .as_ref()
                .and_then(widget::Widget::bounds)
                .into_iter()
                .chain(self.icons.values().filter_map(native_tray::Tray::rect))
                .any(|r| pt.x >= r.left && pt.x <= r.right && pt.y >= r.top && pt.y <= r.bottom)
            {
                self.closed_on_tray = Some(Instant::now());
            }
        }
        self.io.log(&format!("Panel kapandı: {reason}"));
        if p.close() {
            self.panel = None;
        }
    }
    fn menu(&mut self, id: MenuId) -> bool {
        if id == *self.menus.quit.id() {
            return false;
        }
        if id == *self.menus.open.id() {
            self.toggle(true, None);
            return true;
        }
        if id == *self.menus.refresh.id() {
            self.refresh();
            return true;
        }
        if id == *self.menus.settings.id() {
            self.io.open_settings();
            return true;
        }
        let selected = widget::keys(&self.config, &self.snapshot);
        let change: io::Change = if id == *self.menus.notices.id() {
            io::Change::Notices(self.menus.notices.is_checked())
        } else if id == *self.menus.auto.id() {
            io::Change::Auto(self.menus.auto.is_checked())
        } else if id == *self.menus.widget_enabled.id() {
            io::Change::Widget(self.menus.widget_enabled.is_checked())
        } else if let Some((key, item)) =
            self.menus.widget_pools.iter().find(|(_, i)| id == *i.id())
        {
            io::Change::WidgetPool(key.clone(), item.is_checked(), selected)
        } else if let Some((key, item)) = self.menus.pools.iter().find(|(_, i)| id == *i.id()) {
            io::Change::TrayPool(key.clone(), item.is_checked(), selected)
        } else if let Some((n, _)) = self.menus.intervals.iter().find(|(_, i)| id == *i.id()) {
            io::Change::Interval(*n)
        } else if let Some((language, _)) = self.menus.languages.iter().find(|(_, i)| id == *i.id())
        {
            io::Change::Language((*language).into())
        } else {
            return true;
        };
        self.io.change(change);
        true
    }
    fn minute(&mut self) {
        let now = Utc::now();
        self.io.prune(now);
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
    let (store, loaded, history, notices, fonts, config_modified, now, exe) =
        std::thread::spawn(|| -> Result<_> {
            let store = Storage::open()?;
            let loaded = io::Loaded::new(store.load_config()?);
            let now = Utc::now();
            if store.prune(now).is_err() {
                store.log("Geçmiş budanamadı");
            }
            let history = store.history(now);
            let notices = store.load_notices();
            let fonts = Fonts::load()?;
            let modified = store.config_modified();
            let exe = std::env::current_exe()?;
            Ok((store, loaded, history, notices, fonts, modified, now, exe))
        })
        .join()
        .map_err(|_| anyhow::anyhow!("Initialization failed"))?
        .inspect_err(|_| message_box("Kotam başlatılamadı. / Could not start Kotam."))?;
    let config = loaded.config;
    i18n::install(&config.dil);
    theme::refresh();
    tooltip::init();
    theme::menu_theme();
    panel::register()?;
    let menus = Menus::new(&config)?;
    let sources = loaded
        .providers
        .into_iter()
        .enumerate()
        .map(|(index, provider)| Source::new(index as u64, provider))
        .collect::<Vec<_>>();
    let next_source_id = sources.len() as u64;
    let mut msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut msg, None, WM_APP, WM_APP, PM_NOREMOVE);
    }
    let (tx, rx) = mpsc::channel();
    let observer = widget::Observer::new()?;
    let events = Events {
        tx,
        hwnd: observer.0.0 as isize,
    };
    WINDOW_EVENTS.with(|sink| {
        let _ = sink.set(events.clone());
    });
    let mt = events.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        mt.send(Event::Menu(e.id));
    })));
    let (io, writer) = io::Worker::start(store, config_modified, now.date_naive(), events.clone());
    taskbar::start(events.clone());
    let mut app = App {
        io,
        exe,
        shell: taskbar::State::default(),
        config,
        fonts,
        menus,
        icons: BTreeMap::new(),
        no_guid: BTreeMap::new(),
        next_icon_id: 0,
        widget: None,
        observer,
        widget_timer: 0,
        fallback: false,
        fallback_notified: false,
        reload_failed: false,
        reload_notified: false,
        widget_failures: VecDeque::new(),
        shell_debounce: Default::default(),
        debounce_timer: 0,
        widget_hidden: false,
        no_icon_since: None,
        failed: false,
        shown_warnings: Vec::new(),
        reload_pending: false,
        next_source_id,
        snapshot: Snapshot::default(),
        sources,
        history,
        notices,
        panel: None,
        busy: false,
        attempted: false,
        events,
        refresh_timer: 0,
        notice_timer: 0,
        pending_notices: VecDeque::new(),
        closed_on_tray: None,
        redraw_pending: false,
    };
    app.sync_icons();
    app.refresh();
    app.notify_config();
    let heartbeat = unsafe { SetTimer(None, 0, 1000, None) };
    let minute = unsafe { SetTimer(None, 0, 60_000, None) };
    let position_timer = unsafe { SetTimer(None, 0, 2000, None) };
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
                Event::Detected(id) => app.detected(id),
                Event::Fetched(id, provider, pools, detected) => {
                    app.fetched(id, provider, pools, detected)
                }
                Event::Io(reply) => app.io_reply(reply),
                Event::Shell(code, value) => app.shell_event(code, value),
                Event::Panel(code, value) => app.panel_event(code, value),
                Event::Taskbar(update) => {
                    if app.shell.update(update) {
                        let fallback = app.fallback;
                        app.widget_update(false);
                        if fallback != app.fallback {
                            app.sync_tray();
                        }
                    }
                }
            }
        }
        app.flush_redraw();
        app.flush_shell_changes();
        match msg.message {
            WAKE if msg.hwnd == app.observer.0 => {}
            WM_TIMER if timer_is(&msg, app.debounce_timer) => {}
            WM_TIMER if timer_is(&msg, heartbeat) => app.expire_fetches(),
            WM_TIMER if timer_is(&msg, position_timer) => {
                let fallback = app.fallback;
                app.widget_update(false);
                if fallback != app.fallback
                    || app.icons.is_empty()
                    || app.no_guid.values().any(|t| t.elapsed() >= GUID_RETRY)
                    || (app.fallback && !app.fallback_notified && app.config.bildirimler)
                    || (app.reload_failed && !app.reload_notified && app.config.bildirimler)
                {
                    app.sync_tray();
                }
            }
            WM_TIMER if timer_is(&msg, app.widget_timer) => app.animation_frame(),
            WM_TIMER if timer_is(&msg, app.refresh_timer) => app.refresh(),
            WM_TIMER if timer_is(&msg, minute) => app.minute(),
            WM_TIMER if timer_is(&msg, app.notice_timer) => app.next_notice(),
            _ => unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
    }
    unsafe {
        let _ = KillTimer(None, heartbeat);
        let _ = KillTimer(None, minute);
        let _ = KillTimer(None, position_timer);
        if app.debounce_timer != 0 {
            let _ = KillTimer(None, app.debounce_timer);
        }
        if app.widget_timer != 0 {
            let _ = KillTimer(None, app.widget_timer);
        }
        let _ = KillTimer(None, app.refresh_timer);
        if app.notice_timer != 0 {
            let _ = KillTimer(None, app.notice_timer);
        }
    }
    let failed = app.failed;
    drop(app); // detach the widget before waiting for pending disk writes
    drop(rx);
    let _ = writer.join();
    anyhow::ensure!(!failed, "Tepsi simgesi eklenemedi");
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
        ..Default::default()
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
        render::PanelStyle::preview(theme::current().apps),
    )?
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
        render::icon(&mut fonts, pool, now, false, 32, theme::current().taskbar)
            .context("Simge oluşturulamadı")?
            .save_png(parent.join(format!("simge-{}-32.png", icon_file_key(&key))))?;
    }
    Ok(())
}
struct DebugArgs {
    path: PathBuf,
    example: String,
    lang: String,
    light: bool,
    expand: Option<String>,
}
const DEBUG_USAGE: &str = "Kullanım: --panel-png <yol> --ornek <json> [--dil tr|en] [--acik] [--genislet <anahtar>] veya --simge-png <klasör> --ornek <json> [--dil tr|en] [--acik]";
fn debug_args(args: &[std::ffi::OsString]) -> Result<DebugArgs> {
    let text = |a: &std::ffi::OsString| a.to_str().map(str::to_owned);
    let mode = args.first().and_then(text).unwrap_or_default();
    anyhow::ensure!(args.len() >= 2 && !args[1].is_empty(), "{DEBUG_USAGE}");
    let mut parsed = DebugArgs {
        path: PathBuf::from(&args[1]),
        example: String::new(),
        lang: "tr".into(),
        light: false,
        expand: None,
    };
    let mut rest = args[2..].iter();
    let mut seen: Vec<String> = Vec::new();
    while let Some(raw) = rest.next() {
        // A non-UTF-8 argument is an error, never a silent end of the options.
        let flag = text(raw).ok_or_else(|| anyhow::anyhow!("{DEBUG_USAGE}"))?;
        // A repeated flag is an error, never a silent overwrite.
        anyhow::ensure!(!seen.contains(&flag), "{DEBUG_USAGE}");
        seen.push(flag.clone());
        let mut value = || rest.next().and_then(text);
        match flag.as_str() {
            "--acik" => parsed.light = true,
            "--ornek" => {
                parsed.example = value()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("{DEBUG_USAGE}"))?;
            }
            "--dil" => {
                parsed.lang = value()
                    .filter(|l| l == "tr" || l == "en")
                    .ok_or_else(|| anyhow::anyhow!("{DEBUG_USAGE}"))?;
            }
            "--genislet" if mode == "--panel-png" => {
                parsed.expand = Some(
                    value()
                        .filter(|k| !k.is_empty() && k.len() <= 128)
                        .ok_or_else(|| anyhow::anyhow!("{DEBUG_USAGE}"))?,
                );
            }
            _ => anyhow::bail!("{DEBUG_USAGE}"),
        }
    }
    anyhow::ensure!(!parsed.example.is_empty(), "{DEBUG_USAGE}");
    Ok(parsed)
}
fn debug(args: &[std::ffi::OsString]) -> Result<bool> {
    let Some(mode) = args.first().and_then(|s| s.to_str()) else {
        return Ok(false);
    };
    if mode == "--canli-png" {
        live_png(args)?;
        return Ok(true);
    }
    if !["--panel-png", "--simge-png", "--gosterge-png"].contains(&mode) {
        return Ok(false);
    }
    let DebugArgs {
        path,
        example,
        lang,
        light,
        expand,
    } = debug_args(args)?;
    i18n::install(&lang);
    let mut value: serde_json::Value =
        providers::read_json(std::path::Path::new(&example)).map_err(|e| anyhow::anyhow!("{e}"))?;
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
    snapshot.measured = Some(now);
    if let Some(key) = &expand {
        anyhow::ensure!(
            snapshot.pools.iter().any(|p| &p.key == key),
            "--genislet: örnekte '{key}' havuzu yok"
        );
    }
    let mut fonts = Fonts::load()?;
    let theme = theme::Theme::new(light, &[]);
    if mode == "--gosterge-png" {
        widget::png(&mut fonts, &snapshot, now, &path, light)?;
    } else if mode == "--panel-png" {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        render::panel(
            &mut fonts,
            &snapshot,
            &history,
            now,
            1.0,
            30_000.0,
            0.0,
            false,
            render::PanelStyle {
                expanded: expand.as_deref(),
                ..render::PanelStyle::preview(theme)
            },
        )?
        .image
        .save_png(&path)?;
    } else if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("png"))
    {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        render::icon_sheet(&mut fonts, &snapshot, now, theme)
            .context("Simge sayfası oluşturulamadı")?
            .save_png(path)?;
    } else {
        std::fs::create_dir_all(&path)?;
        for (index, p) in snapshot.pools.iter().enumerate() {
            let key = if model::KNOWN.contains(&p.key.as_str()) {
                p.key.clone()
            } else {
                format!("havuz-{index}")
            };
            for size in [16, 24, 32] {
                render::icon(&mut fonts, p, now, false, size, theme)
                    .context("Simge oluşturulamadı")?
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
    fn debug_arguments_accept_the_expanded_card_option() {
        let args = |v: &[&str]| v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        let ok = debug_args(&args(&[
            "--panel-png",
            "p.png",
            "--ornek",
            "o.json",
            "--dil",
            "en",
            "--genislet",
            "codex",
            "--acik",
        ]))
        .unwrap();
        assert_eq!(ok.expand.as_deref(), Some("codex"));
        assert_eq!((ok.lang.as_str(), ok.light), ("en", true));
        let plain = debug_args(&args(&["--panel-png", "p.png", "--ornek", "o.json"])).unwrap();
        assert!(plain.expand.is_none() && plain.lang == "tr" && !plain.light);
        // The option exists only for the panel; other flags and missing values fail.
        assert!(
            debug_args(&args(&[
                "--simge-png",
                "d",
                "--ornek",
                "o.json",
                "--genislet",
                "x"
            ]))
            .is_err()
        );
        assert!(
            debug_args(&args(&[
                "--panel-png",
                "p.png",
                "--ornek",
                "o.json",
                "--genislet"
            ]))
            .is_err()
        );
        assert!(debug_args(&args(&["--panel-png", "p.png"])).is_err());
        // The expanded-card key is at most 128 bytes.
        let long = "x".repeat(129);
        assert!(
            debug_args(&args(&[
                "--panel-png",
                "p.png",
                "--ornek",
                "o.json",
                "--genislet",
                &long
            ]))
            .is_err()
        );
        let max = "x".repeat(128);
        assert!(
            debug_args(&args(&[
                "--panel-png",
                "p.png",
                "--ornek",
                "o.json",
                "--genislet",
                &max
            ]))
            .is_ok()
        );
        // A repeated flag fails: the first (even invalid) value is never overwritten.
        assert!(
            debug_args(&args(&[
                "--panel-png",
                "p.png",
                "--ornek",
                "a.json",
                "--ornek",
                "b.json"
            ]))
            .is_err()
        );
        assert!(
            debug_args(&args(&[
                "--panel-png",
                "p.png",
                "--ornek",
                "o.json",
                "--dil",
                "tr",
                "--dil",
                "en"
            ]))
            .is_err()
        );
        assert!(debug_args(&args(&["--panel-png", "p.png", "--acik", "--acik"])).is_err());
        // A non-UTF-8 argument fails instead of ending option parsing silently.
        use std::os::windows::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_wide(&[0xD800]);
        let mut with_bad = args(&["--panel-png", "p.png", "--ornek", "o.json"]);
        with_bad.push(bad.clone());
        with_bad.push("--bilinmeyen".into());
        assert!(debug_args(&with_bad).is_err());
        let mut bad_value = args(&["--panel-png", "p.png", "--ornek"]);
        bad_value.push(bad.clone());
        assert!(debug_args(&bad_value).is_err());
        let mut bad_then_good = args(&["--panel-png", "p.png", "--ornek"]);
        bad_then_good.push(bad);
        bad_then_good.extend(args(&["--ornek", "good.json"]));
        assert!(debug_args(&bad_then_good).is_err());
        assert!(
            debug_args(&args(&[
                "--panel-png",
                "p.png",
                "--ornek",
                "o.json",
                "--dil",
                "de"
            ]))
            .is_err()
        );
    }
    #[test]
    fn reload_note_survives_io_errors_and_clears_on_success() {
        let ok: Result<Option<u8>, bool> = Ok(Some(1));
        let none: Result<Option<u8>, bool> = Ok(None);
        assert!(!reload_failed_after(true, &ok));
        assert!(reload_failed_after(true, &none));
        assert!(!reload_failed_after(false, &none));
        assert!(reload_failed_after(true, &Err::<Option<u8>, _>(false)));
        assert!(!reload_failed_after(false, &Err::<Option<u8>, _>(false)));
        assert!(reload_failed_after(false, &Err::<Option<u8>, _>(true)));
    }

    #[test]
    fn inactive_timer_id_never_matches() {
        assert!(!timer_id_matches(true, 0, 0));
        assert!(timer_id_matches(true, 7, 7));
        assert!(!timer_id_matches(false, 7, 7));
        assert!(!timer_id_matches(true, 7, 8));
    }

    #[test]
    fn shell_events_are_debounced_and_widget_failures_need_three_attempts() {
        use std::time::Duration;
        let now = Instant::now();
        let mut debounce = Debounce::default();
        assert!(debounce.request(now));
        assert!(!debounce.request(now + Duration::from_millis(400)));
        assert!(!debounce.request(now + Duration::from_millis(999)));
        assert!(!debounce.take_due(now + Duration::from_millis(999)));
        assert!(debounce.take_due(now + Duration::from_secs(1)));
        assert!(!debounce.take_due(now + Duration::from_secs(2)));
        assert!(debounce.request(now + Duration::from_secs(2)));
        assert!(!debounce.request(now + Duration::from_millis(2100)));
        assert!(debounce.request(now + Duration::from_secs(3)));
        assert!(!debounce.take_due(now + Duration::from_secs(4)));
        let mut failures = VecDeque::new();
        assert!(!record_widget_failure(&mut failures, now));
        assert!(!record_widget_failure(
            &mut failures,
            now + Duration::from_secs(2)
        ));
        assert!(record_widget_failure(
            &mut failures,
            now + Duration::from_secs(4)
        ));
        assert!(!record_widget_failure(
            &mut failures,
            now + Duration::from_secs(35)
        ));
    }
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
    fn balloons_are_gated_by_the_setting() {
        assert!(!balloon_allowed(false));
        assert!(balloon_allowed(true));
    }
    #[test]
    fn app_notes_appear_only_while_notifications_are_off() {
        assert!(app_notes(true, &["settings_corrupt"], true, true).is_empty());
        assert!(app_notes(false, &[], false, false).is_empty());
        assert_eq!(
            app_notes(false, &["settings_corrupt", "settings_corrupt"], true, true),
            [
                "settings_corrupt",
                "widget_fallback",
                "settings_reload_failed"
            ]
        );
        assert_eq!(app_notes(false, &[], true, false), ["widget_fallback"]);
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
