use crate::{
    i18n,
    model::{Pool, Snapshot, Time},
    panel::Surface,
    render::{self, Fonts},
    storage::Config,
};
use anyhow::{Result, anyhow};
use std::time::Instant;
use tiny_skia::{Color, FillRule, LineCap, PathBuilder, Pixmap, Stroke, Transform};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        System::{LibraryLoader::GetModuleHandleW, Registry::*, Threading::GetCurrentProcessId},
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

pub const RESTART: usize = 1;
pub const CHANGED: usize = 2;
pub const LEFT: usize = 3;
pub const RIGHT: usize = 4;
pub const MOVE: usize = 5;
pub const LEAVE: usize = 6;
pub const TRAY_LEFT: usize = 7;
pub const TRAY_RIGHT: usize = 8;
const CLASS: PCWSTR = w!("KotamTaskbarWidget");
const OBSERVER: PCWSTR = w!("KotamShellObserver");
const TIP: PCWSTR = w!("KotamWidgetTip");
const ANIMATION_MS: f32 = 450.0;

fn post(code: usize, value: isize) {
    crate::window_event(crate::Event::Shell(code, value));
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP => post(LEFT, 0),
        WM_RBUTTONUP => post(RIGHT, 0),
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut track);
            }
            post(MOVE, lp.0);
        }
        0x02A3 => post(LEAVE, 0),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => post(CHANGED, 0),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
static TASKBAR_CREATED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
unsafe extern "system" fn observer_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        m if Some(&m) == TASKBAR_CREATED.get() => post(RESTART, 0),
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => post(CHANGED, 0),
        crate::native_tray::CALLBACK => match lp.0 as u32 {
            WM_LBUTTONUP => post(TRAY_LEFT, 0),
            WM_RBUTTONUP => post(TRAY_RIGHT, 0),
            _ => {}
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
unsafe extern "system" fn tip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
pub struct Observer(pub HWND);
impl Observer {
    pub fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let classes: [(PCWSTR, WNDPROC); 3] = [
                (CLASS, Some(proc)),
                (OBSERVER, Some(observer_proc)),
                (TIP, Some(tip_proc)),
            ];
            for (name, callback) in classes {
                let class = WNDCLASSW {
                    lpszClassName: name,
                    lpfnWndProc: callback,
                    hInstance: instance.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW)?,
                    ..Default::default()
                };
                anyhow::ensure!(
                    RegisterClassW(&class) != 0,
                    "Widget class registration failed"
                );
            }
            TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                OBSERVER,
                w!("Kotam"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            Ok(Self(hwnd))
        }
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

pub fn keys(c: &Config, snapshot: &Snapshot) -> Vec<String> {
    let detected = |key: &str| snapshot.pools.iter().any(|p| p.key == key);
    if c.gorev_cubugu_havuzlar.is_empty() {
        crate::model::KNOWN
            .into_iter()
            .chain(snapshot.pools.iter().map(|p| p.key.as_str()))
            .filter(|k| detected(k))
            .fold(Vec::new(), |mut keys, key| {
                if keys.len() < 3 && !keys.iter().any(|k| k == key) {
                    keys.push(key.to_owned());
                }
                keys
            })
    } else {
        c.gorev_cubugu_havuzlar
            .iter()
            .filter(|k| detected(k))
            .cloned()
            .collect()
    }
}
fn theme_color(light: bool) -> [u8; 3] {
    if light { [26; 3] } else { [255; 3] }
}
pub(crate) fn light_theme() -> bool {
    let mut value = 0u32;
    let mut size = 4;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
        .is_ok()
            && value != 0
    }
}
fn credit_label(n: f64) -> String {
    if n < 1000.0 {
        return format!("{:.0}", n.floor());
    }
    let s = format!("{:.1}k", n / 1000.0).replace(".0k", "k");
    if i18n::current() == i18n::Lang::Tr {
        s.replace('.', ",")
    } else {
        s
    }
}
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Percent(f64),
    Credits(f64),
    Unlimited,
    Unknown,
}
impl Value {
    fn from_pool(p: &Pool, now: Time) -> Self {
        if let Some(v) = p.narrowest(now).and_then(|w| w.left(now)) {
            Self::Percent(v.clamp(0.0, 100.0))
        } else if p
            .windows
            .iter()
            .any(|w| !w.extra() && w.unlimited && w.known(now))
        {
            Self::Unlimited
        } else if p.key == "meshy"
            && let Some(v) = p.windows.iter().find_map(|w| w.credit_balance(now))
        {
            Self::Credits(v)
        } else {
            Self::Unknown
        }
    }
    fn ratio(&self) -> Option<f32> {
        match self {
            Self::Percent(v) => Some(*v as f32 / 100.0),
            Self::Unlimited => Some(1.0),
            _ => None,
        }
    }
    fn text(&self) -> String {
        match self {
            Self::Percent(v) => i18n::tooltip_percent(*v),
            Self::Unlimited => i18n::tooltip_percent(100.0),
            Self::Credits(n) => credit_label(*n),
            Self::Unknown => "?".into(),
        }
    }
}
fn easing(t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let bezier = |u: f32, a: f32, b: f32| {
        3.0 * (1.0 - u).powi(2) * u * a + 3.0 * (1.0 - u) * u * u * b + u * u * u
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if bezier(mid, 0.22, 0.36) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier((lo + hi) / 2.0, 1.0, 1.0)
}
fn angle(ratio: f32) -> f32 {
    ratio.clamp(0.0, 1.0) * std::f32::consts::TAU
}
struct Item {
    key: String,
    value: Value,
    from: f32,
    started: Instant,
    tip: String,
}
impl Item {
    fn ratio(&self, now: Instant) -> f32 {
        let target = self.value.ratio().unwrap_or(0.0);
        let t = now.saturating_duration_since(self.started).as_secs_f32() * 1000.0 / ANIMATION_MS;
        self.from + (target - self.from) * easing(t)
    }
    fn active(&self, now: Instant) -> bool {
        self.value.ratio().is_some_and(|v| v != self.from)
            && now.saturating_duration_since(self.started).as_millis() < ANIMATION_MS as u128
    }
}
fn items(
    snapshot: &Snapshot,
    keys: &[String],
    now: Time,
    instant: Instant,
    previous: Vec<Item>,
) -> Vec<Item> {
    keys.iter()
        .filter_map(|key| {
            let pool = snapshot.pools.iter().find(|p| p.key == *key)?;
            let value = Value::from_pool(pool, now);
            let old = previous.iter().find(|i| i.key == *key);
            let (from, started) = match old {
                Some(old) if old.value == value => (old.from, old.started),
                Some(old) => (old.ratio(instant), instant),
                None => (value.ratio().unwrap_or(0.0), instant),
            };
            Some(Item {
                key: key.clone(),
                value,
                from,
                started,
                tip: i18n::tooltip(pool, now, false),
            })
        })
        .collect()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Placement {
    rect: RECT,
    compact: bool,
}
fn placement(
    bar: RECT,
    tray: RECT,
    foreign: &[RECT],
    limit: i32,
    full: i32,
    compact: i32,
    scale: f32,
) -> Option<Placement> {
    let px = |n: f32| (n * scale).round() as i32;
    let height = bar.bottom - bar.top;
    if height <= 0 || bar.right - bar.left < height {
        return None;
    }
    let mut edge = tray.left;
    loop {
        let next = foreign
            .iter()
            .filter(|r| {
                r.left < edge
                    && r.right >= edge - 16
                    && r.right > r.left
                    && r.top < bar.bottom
                    && r.bottom > bar.top
            })
            .map(|r| r.left)
            .min();
        match next {
            Some(left) => edge = left,
            None => break,
        }
    }
    let right = edge - if edge == tray.left { px(2.0) } else { px(8.0) };
    let limit = limit.max(bar.left);
    let (width, compact) = if right - full >= limit {
        (full, false)
    } else if right - compact >= limit {
        (compact, true)
    } else {
        return None;
    };
    Some(Placement {
        rect: RECT {
            left: right - width,
            right,
            top: bar.top,
            bottom: bar.bottom,
        },
        compact,
    })
}
fn layout(fonts: &mut Fonts, items: &[Item], compact: bool, scale: f32) -> (u32, Vec<(f32, f32)>) {
    let mut x = 4.0 * scale;
    let mut spans = Vec::new();
    for i in items {
        let width = (if compact {
            18.0 * scale
        } else {
            24.0 * scale + fonts.width(&i.value.text(), 12.0 * scale, 400.0)
        })
        .ceil();
        spans.push((x, width));
        x += width + 12.0 * scale;
    }
    ((x - 8.0 * scale).ceil().max(1.0) as u32, spans)
}
fn arc(
    pm: &mut Pixmap,
    center: (f32, f32),
    scale: f32,
    start: f32,
    sweep: f32,
    rgb: [u8; 3],
    alpha: u8,
) {
    if sweep <= 0.0 {
        return;
    }
    let radius = 7.75 * scale;
    let mut p = PathBuilder::new();
    let segments = (sweep / 0.06).ceil() as usize;
    for n in 0..=segments {
        let a = start + sweep * n as f32 / segments as f32;
        let (x, y) = (center.0 + radius * a.sin(), center.1 - radius * a.cos());
        if n == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    if let Some(path) = p.finish() {
        pm.stroke_path(
            &path,
            &render::paint(rgb, alpha),
            &Stroke {
                width: 2.5 * scale,
                line_cap: LineCap::Round,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
}
#[allow(clippy::too_many_arguments)]
fn image(
    fonts: &mut Fonts,
    items: &[Item],
    height: u32,
    scale: f32,
    compact: bool,
    light: bool,
    hover: Option<usize>,
    now: Instant,
) -> Result<Pixmap> {
    let (width, spans) = layout(fonts, items, compact, scale);
    let mut pm = Pixmap::new(width, height).ok_or_else(|| anyhow!("Invalid widget dimensions"))?;
    // Nonzero alpha makes the entire widget reliably hit-testable.
    pm.fill(Color::from_rgba8(0, 0, 0, 1));
    let color = theme_color(light);
    let cy = height as f32 / 2.0;
    for (index, (i, (x, width))) in items.iter().zip(spans).enumerate() {
        if hover == Some(index)
            && let Some(path) = render::rounded_path(
                x - 4.0 * scale,
                cy - 15.0 * scale,
                width + 8.0 * scale,
                30.0 * scale,
                4.0 * scale,
            )
        {
            pm.fill_path(
                &path,
                &render::paint(
                    if light { [0; 3] } else { [255; 3] },
                    if light { 15 } else { 20 },
                ),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        let center = (x + 9.0 * scale, cy);
        if i.value == Value::Unknown {
            for n in 0..8 {
                arc(
                    &mut pm,
                    center,
                    scale,
                    angle(n as f32 / 8.0),
                    angle(0.05),
                    color,
                    56,
                );
            }
        } else {
            arc(&mut pm, center, scale, 0.0, angle(1.0), color, 56);
        }
        if let Some(target) = i.value.ratio() {
            arc(
                &mut pm,
                center,
                scale,
                0.0,
                angle(i.ratio(now)),
                render::status(Some(target as f64 * 100.0)),
                255,
            );
        }
        if let Some(path) = PathBuilder::from_circle(center.0, center.1, 3.0 * scale) {
            pm.fill_path(
                &path,
                &render::paint(render::provider(&i.key), 255),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if !compact {
            fonts.draw(
                &mut pm,
                &i.value.text(),
                (x + 24.0 * scale, cy - 6.0 * scale),
                12.0 * scale,
                400.0,
                color,
            );
        }
    }
    Ok(pm)
}
fn rect(hwnd: HWND) -> Result<RECT> {
    let mut r = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut r)?;
    }
    Ok(r)
}
pub struct Widget {
    hwnd: HWND,
    parent: HWND,
    placement: Option<Placement>,
    scale: f32,
    light: bool,
    items: Vec<Item>,
    hover: Option<usize>,
    surface: Option<Surface>,
    dimensions: (u32, u32),
    tip: Option<HWND>,
}
impl Widget {
    pub fn new() -> Result<Self> {
        let parent = unsafe { FindWindowW(w!("Shell_TrayWnd"), None)? };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                CLASS,
                w!("Kotam"),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        Ok(Self {
            hwnd,
            parent,
            placement: None,
            scale: 1.0,
            light: false,
            items: Vec::new(),
            hover: None,
            surface: None,
            dimensions: (0, 0),
            tip: None,
        })
    }
    pub fn alive(&self) -> bool {
        unsafe { IsWindow(Some(self.hwnd)).as_bool() && IsWindow(Some(self.parent)).as_bool() }
    }
    pub fn visible(&self) -> bool {
        self.placement.is_some() && self.alive()
    }
    pub fn bounds(&self) -> Option<RECT> {
        self.placement.map(|p| p.rect)
    }
    pub fn active(&self) -> bool {
        self.visible() && self.items.iter().any(|i| i.active(Instant::now()))
    }
    pub fn sync(
        &mut self,
        fonts: &mut Fonts,
        snapshot: &Snapshot,
        selected: &[String],
        now: Time,
        shell: &crate::taskbar::State,
    ) -> Result<bool> {
        let previous_tip = self
            .hover
            .and_then(|i| self.items.get(i))
            .map(|i| (i.key.clone(), i.tip.clone()));
        self.items = items(
            snapshot,
            selected,
            now,
            Instant::now(),
            std::mem::take(&mut self.items),
        );
        if previous_tip
            != self
                .hover
                .and_then(|i| self.items.get(i))
                .map(|i| (i.key.clone(), i.tip.clone()))
        {
            self.hide_tip();
        }
        self.reposition(fonts, true, shell)
    }
    /// On Windows 11 the taskbar is drawn by a full-width XAML child window
    /// (`DesktopWindowContentBridge`) owned by Explorer. A child created later
    /// lands at the bottom of the sibling z-order and is painted over, so the
    /// widget must sit above every Explorer-owned sibling. Other third-party
    /// widgets (e.g. battery indicators) may stay above us; only Explorer's own
    /// windows are checked, so two widgets never fight over the top slot.
    fn raise_above_explorer(&self) {
        unsafe {
            let mut explorer = 0;
            GetWindowThreadProcessId(self.parent, Some(&mut explorer));
            let mut child = GetWindow(self.parent, GW_CHILD).ok();
            while let Some(h) = child {
                if h == self.hwnd {
                    return;
                }
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid == explorer {
                    break;
                }
                child = GetWindow(h, GW_HWNDNEXT).ok();
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }
    pub fn reposition(
        &mut self,
        fonts: &mut Fonts,
        force: bool,
        shell: &crate::taskbar::State,
    ) -> Result<bool> {
        if !self.alive() {
            return Err(anyhow!("Taskbar disappeared"));
        }
        let bar = rect(self.parent)?;
        if bar.bottom <= bar.top || bar.right - bar.left < bar.bottom - bar.top {
            self.hide_tip();
            self.placement = None;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            return Ok(false);
        }
        let tray = unsafe { FindWindowExW(Some(self.parent), None, w!("TrayNotifyWnd"), None)? };
        let tray = rect(tray)?;
        let scale = unsafe { GetDpiForWindow(self.parent) }.max(96) as f32 / 96.0;
        let light = shell.light;
        let mut foreign = Vec::new();
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(self.parent, Some(&mut pid));
            let mut child = GetWindow(self.parent, GW_CHILD).ok();
            while let Some(h) = child {
                let mut p = 0;
                GetWindowThreadProcessId(h, Some(&mut p));
                if p != pid
                    && p != GetCurrentProcessId()
                    && IsWindowVisible(h).as_bool()
                    && let Ok(r) = rect(h)
                {
                    foreign.push(r);
                }
                child = GetWindow(h, GW_HWNDNEXT).ok();
            }
        }
        let desired = if self.items.is_empty() {
            None
        } else {
            placement(
                bar,
                tray,
                &foreign,
                shell.limit(self.parent, bar, scale),
                layout(fonts, &self.items, false, scale).0 as i32,
                layout(fonts, &self.items, true, scale).0 as i32,
                scale,
            )
        };
        let changed = self.placement != desired
            || self.light != light
            || self.scale != scale
            || desired.is_some_and(|p| rect(self.hwnd).ok() != Some(p.rect));
        self.scale = scale;
        self.light = light;
        if changed {
            self.hide_tip();
        }
        self.placement = desired;
        if let Some(p) = desired {
            if changed || force {
                self.draw(fonts)?;
                unsafe {
                    SetWindowPos(
                        self.hwnd,
                        None,
                        p.rect.left - bar.left,
                        p.rect.top - bar.top,
                        p.rect.right - p.rect.left,
                        p.rect.bottom - p.rect.top,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                    )?;
                }
            }
            self.raise_above_explorer();
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        Ok(desired.is_some())
    }
    pub fn draw(&mut self, fonts: &mut Fonts) -> Result<()> {
        let Some(p) = self.placement else {
            return Ok(());
        };
        let pm = image(
            fonts,
            &self.items,
            (p.rect.bottom - p.rect.top) as u32,
            self.scale,
            p.compact,
            self.light,
            self.hover,
            Instant::now(),
        )?;
        let dims = (pm.width(), pm.height());
        if self.surface.is_none() || self.dimensions != dims {
            self.surface = Some(Surface::new(dims.0, dims.1)?);
            self.dimensions = dims;
        }
        let surface = self
            .surface
            .as_mut()
            .ok_or_else(|| anyhow!("Widget surface unavailable"))?;
        surface.copy(&pm);
        surface.present(self.hwnd, None, 255)
    }
    pub fn hover(&mut self, fonts: &mut Fonts, x: Option<i32>) -> Result<()> {
        let Some(p) = self.placement else {
            return Ok(());
        };
        let (_, spans) = layout(fonts, &self.items, p.compact, self.scale);
        let hover = x.and_then(|x| {
            spans.iter().position(|(start, width)| {
                (x as f32) >= start - 4.0 * self.scale
                    && (x as f32) <= start + width + 4.0 * self.scale
            })
        });
        if hover == self.hover {
            return Ok(());
        }
        self.hide_tip();
        self.hover = hover;
        self.draw(fonts)?;
        if let Some(index) = hover {
            let tip = &self.items[index].tip;
            let scale = self.scale;
            let width = (fonts.width(tip, 12.0 * scale, 400.0) + 16.0 * scale).ceil() as u32;
            let height = (28.0 * scale).ceil() as u32;
            let mut pm = Pixmap::new(width, height).ok_or_else(|| anyhow!("Tooltip too large"))?;
            if let Some(path) =
                render::rounded_path(0.0, 0.0, width as f32, height as f32, 4.0 * scale)
            {
                pm.fill_path(
                    &path,
                    &render::paint(if self.light { [243; 3] } else { [31; 3] }, 255),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            fonts.draw(
                &mut pm,
                tip,
                (8.0 * scale, 8.0 * scale),
                12.0 * scale,
                400.0,
                theme_color(self.light),
            );
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_NOACTIVATE
                        | WS_EX_TOOLWINDOW
                        | WS_EX_TOPMOST
                        | WS_EX_TRANSPARENT,
                    TIP,
                    w!("Kotam"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
            self.tip = Some(hwnd);
            let mut surface = Surface::new(width, height)?;
            surface.copy(&pm);
            let x = (p.rect.left as f32 + spans[index].0 + spans[index].1 / 2.0
                - width as f32 / 2.0) as i32;
            let screen = unsafe { GetSystemMetrics(SM_CXSCREEN) };
            surface.present(
                hwnd,
                Some(POINT {
                    x: x.clamp(0, (screen - width as i32).max(0)),
                    y: p.rect.top - height as i32 - (4.0 * scale) as i32,
                }),
                255,
            )?;
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }
    pub fn hide_tip(&mut self) {
        self.hover = None;
        if let Some(hwnd) = self.tip.take() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}
impl Drop for Widget {
    fn drop(&mut self) {
        self.hide_tip();
        if self.alive() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

pub fn png(
    fonts: &mut Fonts,
    snapshot: &Snapshot,
    now: Time,
    path: &std::path::Path,
    light: bool,
) -> Result<()> {
    let selected = snapshot
        .pools
        .iter()
        .map(|p| p.key.clone())
        .collect::<Vec<_>>();
    let instant = Instant::now();
    let items = items(snapshot, &selected, now, instant, Vec::new());
    for scale in [1.0, 1.5] {
        let widget = image(
            fonts,
            &items,
            (48.0 * scale) as u32,
            scale,
            false,
            light,
            None,
            instant,
        )?;
        let mut background = Pixmap::new(widget.width() + (16.0 * scale) as u32, widget.height())
            .ok_or_else(|| anyhow!("Invalid preview dimensions"))?;
        let v = if light { 243 } else { 28 };
        background.fill(Color::from_rgba8(v, v, v, 255));
        background.draw_pixmap(
            (8.0 * scale) as i32,
            0,
            widget.as_ref(),
            &Default::default(),
            Transform::identity(),
            None,
        );
        let target = if scale == 1.0 {
            path.to_owned()
        } else {
            path.with_file_name(format!(
                "{}@1.5x.png",
                path.file_stem().unwrap_or_default().to_string_lossy()
            ))
        };
        if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        background.save_png(target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ratio_and_easing() {
        assert_eq!(angle(0.0), 0.0);
        assert_eq!(angle(1.0), std::f32::consts::TAU);
        assert_eq!(angle(0.25), std::f32::consts::FRAC_PI_2);
        assert_eq!(easing(0.0), 0.0);
        assert_eq!(easing(1.0), 1.0);
        assert!((easing(0.5) - 0.961).abs() < 0.01);
    }
    #[test]
    fn remaining_value_uses_narrowest_valid_window() {
        let now = chrono::Utc::now();
        let mut pool = Pool {
            key: "claude".into(),
            windows: vec![
                crate::model::Window {
                    used: Some(46.0),
                    ..Default::default()
                },
                crate::model::Window {
                    used: Some(51.0),
                    ..Default::default()
                },
                crate::model::Window {
                    used: Some(99.0),
                    unknown: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(Value::from_pool(&pool, now), Value::Percent(49.0));
        assert!(
            (angle(Value::from_pool(&pool, now).ratio().unwrap()) - std::f32::consts::TAU * 0.49)
                .abs()
                < 0.001
        );
        pool.windows = vec![crate::model::Window {
            unlimited: true,
            ..Default::default()
        }];
        assert_eq!(Value::from_pool(&pool, now).ratio(), Some(1.0));
        pool.windows[0].unknown = true;
        assert_eq!(Value::from_pool(&pool, now), Value::Unknown);
        pool.key = "meshy".into();
        pool.windows = vec![crate::model::Window {
            remaining: Some(439.0),
            ..Default::default()
        }];
        assert_eq!(Value::from_pool(&pool, now), Value::Credits(439.0));
        assert_eq!(Value::from_pool(&pool, now).ratio(), None);
    }
    #[test]
    fn positions() {
        let bar = RECT {
            left: 0,
            top: 1032,
            right: 1920,
            bottom: 1080,
        };
        let tray = RECT {
            left: 1603,
            right: 1920,
            ..bar
        };
        let foreign = RECT {
            left: 1474,
            right: 1601,
            ..bar
        };
        assert_eq!(
            placement(bar, tray, &[], 1120, 200, 80, 1.0)
                .unwrap()
                .rect
                .right,
            1601
        );
        let p = placement(bar, tray, &[foreign], 1120, 200, 80, 1.0).unwrap();
        assert_eq!(p.rect.right, 1466);
        assert!(!p.compact);
        assert!(
            placement(bar, tray, &[foreign], 1120, 400, 80, 1.0)
                .unwrap()
                .compact
        );
        assert!(placement(bar, tray, &[foreign], 1120, 400, 350, 1.0).is_none());
    }
    #[test]
    fn extra_usage_never_drives_widget() {
        let now = chrono::Utc::now();
        let mut p = Pool {
            key: "claude".into(),
            windows: vec![
                crate::model::Window {
                    name: "5h".into(),
                    used: Some(40.0),
                    ..Default::default()
                },
                crate::model::Window {
                    name: "weekly".into(),
                    used: Some(51.0),
                    ..Default::default()
                },
                crate::model::Window {
                    name: "extra usage".into(),
                    used: Some(90.0),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(p.narrowest(now).unwrap().name, "weekly");
        assert_eq!(Value::from_pool(&p, now), Value::Percent(49.0));
        p.windows.drain(..2);
        assert!(p.narrowest(now).is_none());
        assert_eq!(Value::from_pool(&p, now), Value::Unknown);
    }
    #[test]
    fn task_button_edge_and_foreign_chain() {
        let bar = RECT {
            left: 0,
            top: 1032,
            right: 1920,
            bottom: 1080,
        };
        let tray = RECT { left: 1600, ..bar };
        let adjacent = RECT {
            left: 1490,
            right: 1590,
            ..bar
        };
        let chain = RECT {
            left: 1390,
            right: 1480,
            ..bar
        };
        let isolated = RECT {
            left: 1100,
            right: 1300,
            ..bar
        };
        let foreign = [isolated, chain, adjacent];
        let left_aligned = placement(bar, tray, &foreign, 300 + 12, 300, 100, 1.0).unwrap();
        assert_eq!(left_aligned.rect.right, 1382);
        assert!(!left_aligned.compact);
        let centered = placement(bar, tray, &foreign, 1200 + 12, 300, 100, 1.0).unwrap();
        assert!(centered.compact);
        assert!(placement(bar, tray, &foreign, 1350 + 12, 300, 100, 1.0).is_none());
        assert!(
            placement(
                RECT {
                    bottom: bar.top,
                    ..bar
                },
                tray,
                &[],
                0,
                200,
                80,
                1.0
            )
            .is_none()
        );
        assert!(placement(RECT { right: 20, ..bar }, tray, &[], 0, 200, 80, 1.0).is_none());
    }
    #[test]
    fn themes_and_defaults() {
        assert_eq!(theme_color(false), [255; 3]);
        assert_eq!(theme_color(true), [26; 3]);
        let snapshot = Snapshot {
            pools: ["meshy", "copilot", "codex", "claude"]
                .into_iter()
                .map(|key| Pool {
                    key: key.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        assert_eq!(
            keys(&Config::default(), &snapshot),
            ["claude", "codex", "copilot"]
        );
    }
}
