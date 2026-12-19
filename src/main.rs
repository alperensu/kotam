#![windows_subsystem = "windows"]
mod fetch;
mod model;
mod panel;
mod render;
mod storage;
mod sys;

use anyhow::{Context, Result};
use chrono::{Duration, Utc};
use model::{Pool, Snapshot};
use panel::Panel;
use render::Fonts;
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::mpsc::{self, Sender},
    time::Instant,
};
use storage::{Config, History, Notices, Storage};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu},
};
use windows::{
    Win32::{
        Foundation::{LPARAM, POINT, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Shell::{
                NIF_GUID, NIF_INFO, NIIF_INFO, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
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
    Fetched(Result<Snapshot>),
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
        let open = MenuItem::new("Ayrıntıları aç", true, None);
        let refresh = MenuItem::new("Şimdi yenile", true, None);
        let pool_menu = Submenu::new("Tepside gösterilenler", true);
        let interval_menu = Submenu::new("Yenileme aralığı", true);
        let intervals: Vec<_> = [2, 5, 10, 15]
            .iter()
            .map(|&n| {
                (
                    n,
                    CheckMenuItem::new(format!("{n} dk"), true, n == c.aralik_dk, None),
                )
            })
            .collect();
        for (_, i) in &intervals {
            interval_menu.append(i)?;
        }
        let notices = CheckMenuItem::new("Uyarı bildirimleri", true, c.bildirimler, None);
        let auto = CheckMenuItem::new("Windows açılınca başlat", true, c.windows_ile_baslat, None);
        let settings = MenuItem::new("Ayar dosyasını aç", true, None);
        let quit = MenuItem::new("Çıkış", true, None);
        menu.append_items(&[
            &open,
            &refresh,
            &pool_menu,
            &interval_menu,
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
        for key in &c.tepside {
            m.add_pool(key, c)?;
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
    fn sync(&self, c: &Config) {
        for (k, item) in &self.pools {
            item.set_checked(c.tepside.contains(k));
        }
        for (n, item) in &self.intervals {
            item.set_checked(*n == c.aralik_dk);
        }
        self.notices.set_checked(c.bildirimler);
        self.auto.set_checked(c.windows_ile_baslat);
    }
}
fn guid(key: &str) -> u128 {
    let mut hash = 0xcbf29ce484222325u64;
    for b in key.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    (0x6b6f74616d2d4c8au128 << 64) | hash as u128
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
fn balloon(tray: &TrayIcon, key: &str, message: &str) {
    let mut n = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: sys::tray_hwnd(tray),
        uFlags: NIF_GUID | NIF_INFO,
        guidItem: GUID::from_u128(guid(key)),
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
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
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &n);
    }
}
struct App {
    store: Storage,
    config: Config,
    fonts: Fonts,
    menus: Menus,
    icons: BTreeMap<String, TrayIcon>,
    snapshot: Snapshot,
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
        self.icons
            .retain(|key, _| self.config.tepside.contains(key));
        let now = Utc::now();
        for key in &self.config.tepside {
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
            let Ok(icon) = Icon::from_rgba(render::icon_rgba(&pix), size, size) else {
                continue;
            };
            let tip = model::tooltip(p, now, initial);
            if let Some(tray) = self.icons.get(key) {
                let _ = tray.set_icon(Some(icon));
                let _ = tray.set_tooltip(Some(tip));
            } else {
                match TrayIconBuilder::new()
                    .with_guid(guid(key))
                    .with_menu(Box::new(self.menus.menu.clone()))
                    .with_menu_on_left_click(false)
                    .with_icon(icon)
                    .with_tooltip(tip)
                    .build()
                {
                    Ok(tray) => {
                        self.icons.insert(key.clone(), tray);
                    }
                    Err(_) => self.store.log("Tepsi simgesi oluşturulamadı"),
                }
            }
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
        if self.busy {
            return;
        }
        self.busy = true;
        self.menus.refresh.set_enabled(false);
        self.redraw();
        self.schedule();
        let c = self.config.clone();
        let tx = self.tx.clone();
        let thread = self.thread;
        std::thread::spawn(move || send(&tx, thread, Event::Fetched(fetch::fetch(&c))));
    }
    fn fetched(&mut self, result: Result<Snapshot>) {
        self.busy = false;
        self.attempted = true;
        self.menus.refresh.set_enabled(true);
        let now = Utc::now();
        match result {
            Ok(s) => {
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
                self.snapshot = s;
            }
            Err(_) => {
                self.store.log("Veri çekme başarısız");
                for p in &mut self.snapshot.pools {
                    for w in &mut p.windows {
                        w.unknown = true;
                    }
                    let warning = "Canlı veri alınamadı".to_string();
                    if !p.warnings.contains(&warning) {
                        p.warnings.push(warning);
                    }
                }
            }
        }
        self.sync_icons();
        self.redraw();
    }
    fn next_notice(&mut self) {
        if !self.config.bildirimler {
            self.pending_notices.clear();
        }
        if let Some(message) = self.pending_notices.pop_front() {
            if let Some((key, icon)) = self.icons.iter().next() {
                balloon(icon, key, &message);
                if self.notice_timer == 0 {
                    self.notice_timer = unsafe { SetTimer(None, 0, 10_000, None) };
                }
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
        let mut c = self.config.clone();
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
            } else if c.tepside.len() > 1 {
                c.tepside.retain(|k| k != key);
            }
        } else if let Some((n, _)) = self.menus.intervals.iter().find(|(_, i)| id == *i.id()) {
            c.aralik_dk = *n;
        } else {
            return true;
        }
        if self.store.save_config(&c).is_ok() {
            let change = c.aralik_dk != self.config.aralik_dk;
            self.config = c;
            if change {
                self.schedule();
            }
        } else {
            if c.windows_ile_baslat != self.config.windows_ile_baslat {
                let _ = sys::set_autostart(self.config.windows_ile_baslat);
            }
            self.store.log("Ayarlar kaydedilemedi");
        }
        self.menus.sync(&self.config);
        if !self.config.bildirimler {
            self.next_notice();
        }
        self.sync_icons();
        true
    }
    fn minute(&mut self) {
        let now = Utc::now();
        if self.last_prune != now.date_naive() && self.store.prune(now).is_ok() {
            self.last_prune = now.date_naive();
        }
        self.sync_icons();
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
    let store = Storage::open()?;
    let mut config = match store.load_config() {
        Ok(c) => c,
        Err(_) => {
            store.log("Ayarlar okunamadı");
            return Err(anyhow::anyhow!("Ayarlar okunamadı"));
        }
    };
    config.windows_ile_baslat = sys::autostart_enabled();
    let now = Utc::now();
    if store.prune(now).is_err() {
        store.log("Geçmiş budanamadı");
    }
    let history = store.history(now);
    let notices = store.load_notices();
    let fonts = Fonts::load()?;
    panel::register()?;
    let menus = Menus::new(&config)?;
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
        snapshot: model::empty(None),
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
    app.sync_icons();
    app.refresh();
    let minute = unsafe { SetTimer(None, 0, 60_000, None) };
    'messages: loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        match msg.message {
            WAKE if msg.hwnd.is_invalid() => {
                while let Ok(e) = rx.try_recv() {
                    match e {
                        Event::Menu(id) => {
                            if !app.menu(id) {
                                break 'messages;
                            }
                        }
                        Event::Tray(p) => app.toggle(p, false),
                        Event::Fetched(s) => app.fetched(s),
                    }
                }
            }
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
        let _ = KillTimer(None, minute);
        let _ = KillTimer(None, app.refresh_timer);
        if app.notice_timer != 0 {
            let _ = KillTimer(None, app.notice_timer);
        }
    }
    Ok(())
}
fn debug(args: &[std::ffi::OsString]) -> Result<bool> {
    let Some(mode) = args.first().and_then(|s| s.to_str()) else {
        return Ok(false);
    };
    if !["--panel-png", "--simge-png"].contains(&mode) {
        return Ok(false);
    }
    anyhow::ensure!(
        args.len() == 4 && args[2] == "--ornek",
        "Kullanım: --panel-png <yol> --ornek <json> veya --simge-png <klasör> --ornek <json>"
    );
    let mut value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&args[3])?)?;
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
    let snapshot = model::parse(&value.to_string(), now)?;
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
