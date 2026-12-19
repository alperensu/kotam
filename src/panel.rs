use crate::{
    model::Snapshot,
    render::{self, Fonts},
    storage::History,
    theme,
    tooltip::Tooltip,
};
use anyhow::{Result, anyhow};
use std::{
    cell::Cell,
    mem::size_of,
    time::{Duration, Instant},
};
use tiny_skia::Pixmap;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            Controls::MARGINS,
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
                VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};
pub const CLOSE: usize = 1;
pub const REFRESH: usize = 2;
pub const SCROLL: usize = 3;
pub const HOVER: usize = 4;
pub const UNHOVER: usize = 5;
pub const FADE: usize = 6;
pub const FOCUS_LOST: usize = 7;
pub const ESCAPE: usize = 8;
pub const POLL: usize = 9;
const FADE_TIMER: usize = 1;
const POLL_TIMER: usize = 2;
const OPEN_GRACE: Duration = Duration::from_millis(300);
const CLASS: windows::core::PCWSTR = w!("KotamPanel");
#[derive(Clone, Copy)]
struct WindowState {
    hwnd: HWND,
    paint: Option<PaintTarget>,
    opened_at: Option<Instant>,
    menu_open: bool,
    retry_foreground: bool,
    foreground_obtained: bool,
    closing: bool,
}
thread_local! {
    static WINDOW_STATE: Cell<Option<WindowState>> = const { Cell::new(None) };
}
fn window_state(hwnd: HWND) -> Option<WindowState> {
    WINDOW_STATE.get().filter(|state| state.hwnd == hwnd)
}
fn change_window_state(hwnd: HWND, change: impl FnOnce(&mut WindowState)) {
    if let Some(mut state) = window_state(hwnd) {
        change(&mut state);
        WINDOW_STATE.set(Some(state));
    }
}

/// The opening grace period only covers the case where the panel has not
/// received the foreground yet; once it had it, a real focus loss closes at once.
fn close_on_deactivate(
    elapsed: Duration,
    own_window: bool,
    menu_open: bool,
    had_foreground: bool,
) -> bool {
    !own_window && !menu_open && (had_foreground || elapsed >= OPEN_GRACE)
}

/// The outside-click poll only runs while the panel is not the foreground window.
fn should_poll(panel_foreground: bool, closing: bool) -> bool {
    !panel_foreground && !closing
}

/// Re-trying to take the foreground is limited to the "not obtained yet" case.
fn should_retry_foreground(had_foreground: bool, elapsed: Duration, flagged: bool) -> bool {
    !had_foreground && (flagged || elapsed < OPEN_GRACE)
}

/// Poll verdict: a foreground switch to a foreign window after the opening grace
/// period, or a fresh mouse press outside the panel.
fn poll_closes(past_grace: bool, foreground_switched: bool, pressed: bool, outside: bool) -> bool {
    (past_grace && foreground_switched) || (pressed && outside)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Foreground {
    Panel,
    Nobody,
    OwnThread,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuEnd {
    /// The panel is active again.
    Active,
    /// Nothing took the focus but the panel could not get it either; polling continues.
    Unfocused,
    /// The user moved on (another window or a click outside); close the panel.
    Lost,
}

fn menu_end_lost(selected: bool, foreground: Foreground, cursor_in_panel: bool) -> bool {
    foreground == Foreground::Other || (!selected && !cursor_in_panel)
}

fn foreground_of(panel: HWND) -> Foreground {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            Foreground::Nobody
        } else if fg == panel {
            Foreground::Panel
        } else if GetWindowThreadProcessId(fg, None) == GetCurrentThreadId() {
            Foreground::OwnThread
        } else {
            Foreground::Other
        }
    }
}

fn set_poll_timer(hwnd: HWND, run: bool) -> bool {
    unsafe {
        if run {
            SetTimer(Some(hwnd), POLL_TIMER, 100, None) != 0
        } else {
            let _ = KillTimer(Some(hwnd), POLL_TIMER);
            true
        }
    }
}

fn post(code: usize, value: isize) {
    crate::window_event(crate::Event::Panel(code, value));
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(target) = window_state(hwnd).and_then(|state| state.paint) {
                    let _ = BitBlt(
                        dc,
                        0,
                        0,
                        target.width as i32,
                        target.height as i32,
                        Some(target.dc),
                        0,
                        0,
                        SRCCOPY,
                    );
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_ACTIVATE if wp.0 & 0xffff != WA_INACTIVE as usize => {
            change_window_state(hwnd, |state| {
                state.foreground_obtained = true;
                state.retry_foreground = false;
            });
            let _ = set_poll_timer(hwnd, false);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let next = HWND(lp.0 as *mut _);
            let own_window = !next.is_invalid()
                && unsafe { GetWindowThreadProcessId(next, None) == GetCurrentThreadId() };
            if let Some(state) = window_state(hwnd)
                && let Some(opened_at) = state.opened_at
            {
                let elapsed = opened_at.elapsed();
                if close_on_deactivate(
                    elapsed,
                    own_window,
                    state.menu_open,
                    state.foreground_obtained,
                ) {
                    post(FOCUS_LOST, hwnd.0 as isize);
                } else if should_retry_foreground(state.foreground_obtained, elapsed, false)
                    && !state.menu_open
                {
                    change_window_state(hwnd, |state| state.retry_foreground = true);
                }
                change_window_state(hwnd, |state| state.foreground_obtained = false);
                if should_poll(false, state.closing) {
                    let _ = set_poll_timer(hwnd, true);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            post(CLOSE, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            post(ESCAPE, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            post(REFRESH, lp.0);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            post(SCROLL, ((wp.0 >> 16) as i16) as isize);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
            post(HOVER, lp.0);
            LRESULT(0)
        }
        0x02A3 => {
            post(UNHOVER, 0);
            LRESULT(0)
        } // WM_MOUSELEAVE
        WM_TIMER if wp.0 == FADE_TIMER => {
            post(FADE, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == POLL_TIMER => {
            if window_state(hwnd).is_some_and(|state| !state.menu_open) {
                post(POLL, hwnd.0 as isize);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
pub fn register() -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let cls = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&cls) == 0 {
            return Err(anyhow!("Panel sınıfı oluşturulamadı"));
        }
        Ok(())
    }
}
pub(crate) struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: u32,
    h: u32,
    len: usize,
}
#[derive(Clone, Copy)]
struct PaintTarget {
    dc: HDC,
    width: u32,
    height: u32,
}
impl Surface {
    pub(crate) fn new(w: u32, h: u32) -> Result<Self> {
        anyhow::ensure!(
            w > 0 && h > 0 && w <= i32::MAX as u32 && h <= i32::MAX as u32,
            "Geçersiz yüzey boyutu"
        );
        let len = (w as usize)
            .checked_mul(h as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|&len| len <= isize::MAX as usize && len <= u32::MAX as usize)
            .ok_or_else(|| anyhow!("Yüzey boyutu taştı"))?;
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(anyhow!("Panel yüzeyi oluşturulamadı"));
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e.into());
                }
            };
            if bits.is_null() || bmp.is_invalid() {
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(dc);
                return Err(anyhow!("Panel bitmap oluşturulamadı"));
            }
            let old = SelectObject(dc, bmp.into());
            if old.is_invalid() {
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(dc);
                return Err(anyhow!("Panel bitmap seçilemedi"));
            }
            Ok(Self {
                dc,
                bmp,
                old,
                bits: bits.cast(),
                w,
                h,
                len,
            })
        }
    }
    pub(crate) fn copy(&mut self, image: &Pixmap) {
        self.copy_faded(image, 255, None);
    }
    fn copy_faded(&mut self, image: &Pixmap, alpha: u8, base: Option<theme::Rgba>) {
        // GDI can read the selected DIB asynchronously; flush before changing its bits.
        unsafe {
            let _ = GdiFlush();
        }

        let dst = unsafe { std::slice::from_raw_parts_mut(self.bits, self.len) };
        for (d, s) in dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(image.data().as_chunks::<4>().0)
        {
            let src = [s[2], s[1], s[0], s[3]];
            if alpha == 255 {
                d.copy_from_slice(&src);
            } else {
                let background = base.map_or([0; 4], |c| [c[2], c[1], c[0], c[3]]);
                for k in 0..4 {
                    d[k] = ((u16::from(src[k]) * u16::from(alpha)
                        + u16::from(background[k]) * u16::from(255 - alpha))
                        / 255) as u8;
                }
            }
        }
    }
    pub(crate) fn present(&self, hwnd: HWND, pos: Option<POINT>, alpha: u8) -> Result<()> {
        let size = SIZE {
            cx: self.w as i32,
            cy: self.h as i32,
        };
        let src = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                pos.as_ref().map(std::ptr::from_ref),
                Some(&size),
                Some(self.dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
        }
        Ok(())
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
#[derive(Clone, Copy)]
enum Motion {
    Hidden,
    Opening(Instant),
    Open,
    Closing(Instant, f32),
}

fn easing(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let bezier = |u: f32, a: f32, b: f32| {
        3.0 * (1.0 - u).powi(2) * u * a + 3.0 * (1.0 - u) * u * u * b + u * u * u
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..16 {
        let mid = (lo + hi) / 2.0;
        if bezier(mid, 0.1, 0.2) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier((lo + hi) / 2.0, 0.9, 1.0)
}

fn configure_backdrop(hwnd: HWND) -> bool {
    let appearance = theme::current();
    let dark = i32::from(!appearance.apps.light);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark).cast(),
            size_of_val(&dark) as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            size_of_val(&corner) as u32,
        );
        let policy = DWMNCRP_ENABLED;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            std::ptr::from_ref(&policy).cast(),
            size_of_val(&policy) as u32,
        );
        let enabled = appearance.transparency
            && !appearance.battery_saver
            && DwmIsCompositionEnabled().is_ok_and(|value| value.as_bool());
        if enabled {
            let backdrop = DWMSBT_TRANSIENTWINDOW;
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            if DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                std::ptr::from_ref(&backdrop).cast(),
                size_of_val(&backdrop) as u32,
            )
            .is_ok()
                && DwmExtendFrameIntoClientArea(hwnd, &margins).is_ok()
            {
                return true;
            }
        }
        let none = DWMSBT_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            std::ptr::from_ref(&none).cast(),
            size_of_val(&none) as u32,
        );
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
        false
    }
}

pub struct Panel {
    pub hwnd: HWND,
    anchor: POINT,
    work: RECT,
    monitor: RECT,
    scale: f32,
    surface: Option<Surface>,
    image: Option<Pixmap>,
    pos: POINT,
    pub scroll: f32,
    pub max_scroll: f32,
    footer: render::Footer,
    hover: Option<render::Button>,
    scroll_hover: bool,
    tip: Option<Tooltip>,
    acrylic: bool,
    motion: Motion,
    buttons: u8,
    baseline_foreground: isize,
}
impl Panel {
    pub fn open(anchor: POINT) -> Result<Self> {
        unsafe {
            let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return Err(anyhow!("Ekran çalışma alanı okunamadı"));
            }
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let instance = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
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
            WINDOW_STATE.set(Some(WindowState {
                hwnd,
                paint: None,
                opened_at: None,
                menu_open: false,
                retry_foreground: false,
                foreground_obtained: false,
                closing: false,
            }));
            let acrylic = configure_backdrop(hwnd);
            Ok(Self {
                hwnd,
                anchor,
                work: info.rcWork,
                monitor: info.rcMonitor,
                scale: dx.max(96) as f32 / 96.0,
                surface: None,
                image: None,
                pos: POINT::default(),
                scroll: 0.0,
                max_scroll: 0.0,
                footer: render::Footer::default(),
                hover: None,
                scroll_hover: false,
                tip: None,
                acrylic,
                motion: Motion::Hidden,
                buttons: 0,
                baseline_foreground: 0,
            })
        }
    }
    pub fn update_theme(&mut self) {
        self.tip = None;
        self.hover = None;
        self.acrylic = configure_backdrop(self.hwnd);
    }
    pub fn button_hit(&self, lp: isize, busy: bool) -> Option<render::Button> {
        let x = (lp as i16) as f32 / self.scale;
        let y = ((lp >> 16) as i16) as f32 / self.scale;
        self.footer.hit(x, y, busy)
    }
    pub fn menu_anchor(&self) -> POINT {
        POINT {
            x: self.pos.x
                + ((self.footer.settings_x + self.footer.settings_width) * self.scale) as i32,
            y: self.pos.y + ((self.footer.top + 8.0) * self.scale) as i32,
        }
    }
    pub fn set_hover(&mut self, lp: Option<isize>, busy: bool) -> bool {
        let hover = lp.and_then(|lp| self.button_hit(lp, busy));
        let scroll = lp.is_some_and(|lp| {
            let x = (lp as i16) as f32 / self.scale;
            let y = ((lp >> 16) as i16) as f32 / self.scale;
            self.max_scroll > 0.0 && x >= 348.0 && y < self.footer.top
        });
        if hover == self.hover && scroll == self.scroll_hover {
            return false;
        }
        self.tip = None;
        self.hover = hover;
        self.scroll_hover = scroll;
        if let Some(button) = hover {
            let (x, width, label) = match button {
                render::Button::Refresh => (
                    self.footer.refresh_x,
                    self.footer.refresh_width,
                    crate::i18n::t("refresh"),
                ),
                render::Button::Settings => (
                    self.footer.settings_x,
                    self.footer.settings_width,
                    crate::i18n::t("settings_short"),
                ),
            };
            let point = POINT {
                x: self.pos.x + ((x + width / 2.0) * self.scale) as i32,
                y: self.pos.y + ((self.footer.top + 8.0) * self.scale) as i32,
            };
            self.tip = Tooltip::show(
                self.hwnd,
                label,
                point,
                theme::current().apps.light,
                self.scale,
            )
            .ok();
        }
        true
    }
    fn position(&self, w: i32, h: i32) -> POINT {
        let r = self.work;
        let m = self.monitor;
        let gap = (12.0 * self.scale).round() as i32;
        let (x, y) = if r.left > m.left {
            (r.left + gap, self.anchor.y - h / 2)
        } else if r.right < m.right {
            (r.right - w - gap, self.anchor.y - h / 2)
        } else if r.top > m.top {
            (self.anchor.x - w / 2, r.top + gap)
        } else {
            (self.anchor.x - w / 2, r.bottom - h - gap)
        };
        POINT {
            x: x.clamp(r.left, (r.right - w - gap).max(r.left)),
            y: y.clamp(r.top, (r.bottom - h).max(r.top)),
        }
    }
    pub fn redraw(
        &mut self,
        fonts: &mut Fonts,
        s: &Snapshot,
        history: &[History],
        busy: bool,
    ) -> Result<()> {
        let height = (self.work.bottom - self.work.top) as f32 * 0.85 / self.scale;
        let frame = render::panel(
            fonts,
            s,
            history,
            chrono::Utc::now(),
            self.scale,
            height,
            self.scroll,
            busy,
            render::PanelStyle {
                theme: theme::current().apps,
                acrylic: self.acrylic,
                hover: self.hover,
                scroll_hover: self.scroll_hover,
            },
        )?;
        self.max_scroll = frame.max_scroll;
        self.scroll = self.scroll.min(self.max_scroll);
        self.footer = frame.footer;
        let (w, h) = (frame.image.width(), frame.image.height());
        self.pos = self.position(w as i32, h as i32);
        if self.surface.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            let surface = Surface::new(w, h)?;
            let target = PaintTarget {
                dc: surface.dc,
                width: w,
                height: h,
            };
            change_window_state(self.hwnd, |state| state.paint = Some(target));
            self.surface = Some(surface);
        }
        self.image = Some(frame.image);
        self.present()?;
        Ok(())
    }
    pub fn show(&mut self) -> Result<bool> {
        let now = Instant::now();
        self.motion = Motion::Opening(now);
        change_window_state(self.hwnd, |state| state.opened_at = Some(now));
        self.buttons = mouse_buttons();
        let _ = self.present();
        unsafe {
            self.baseline_foreground = GetForegroundWindow().0 as isize;
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let foreground = self.activate();
            anyhow::ensure!(
                set_poll_timer(self.hwnd, should_poll(foreground, false)),
                "Panel odak zamanlayıcısı oluşturulamadı"
            );
            if SetTimer(Some(self.hwnd), FADE_TIMER, 16, None) == 0 {
                self.motion = Motion::Open;
                let _ = self.present();
            }
            Ok(foreground)
        }
    }
    fn activate(&self) -> bool {
        unsafe {
            if GetForegroundWindow() == self.hwnd {
                return true;
            }
            let requested = SetForegroundWindow(self.hwnd).as_bool();
            let foreground = GetForegroundWindow() == self.hwnd;
            requested && foreground
        }
    }
    pub fn poll_outside_click(&mut self) -> bool {
        let buttons = mouse_buttons();
        let pressed = buttons & !self.buttons != 0;
        self.buttons = buttons;
        if self.closing() {
            return false;
        }
        unsafe {
            if GetForegroundWindow() == self.hwnd {
                let _ = set_poll_timer(self.hwnd, false);
                return false;
            }
            let state = window_state(self.hwnd);
            let elapsed = state
                .and_then(|state| state.opened_at)
                .map_or(Duration::MAX, |opened_at| opened_at.elapsed());
            let retry = state.is_some_and(|state| {
                should_retry_foreground(state.foreground_obtained, elapsed, state.retry_foreground)
            });
            change_window_state(self.hwnd, |state| state.retry_foreground = false);
            if retry {
                self.activate();
            }
            let fg = GetForegroundWindow();
            if fg == self.hwnd {
                return false;
            }
            let switched = !fg.is_invalid()
                && fg.0 as isize != self.baseline_foreground
                && GetWindowThreadProcessId(fg, None) != GetCurrentThreadId();
            let mut point = POINT::default();
            let mut bounds = RECT::default();
            let outside = GetCursorPos(&mut point).is_ok()
                && GetWindowRect(self.hwnd, &mut bounds).is_ok()
                && !PtInRect(&bounds, point).as_bool();
            poll_closes(elapsed >= OPEN_GRACE, switched, pressed, outside)
        }
    }
    pub fn begin_menu(&self) {
        change_window_state(self.hwnd, |state| state.menu_open = true);
        self.activate();
    }
    pub fn end_menu(&mut self, selected: bool) -> MenuEnd {
        self.buttons = mouse_buttons();
        change_window_state(self.hwnd, |state| {
            state.menu_open = false;
            state.retry_foreground = false;
        });
        let cursor_in_panel = unsafe {
            let mut point = POINT::default();
            let mut bounds = RECT::default();
            GetCursorPos(&mut point).is_ok()
                && GetWindowRect(self.hwnd, &mut bounds).is_ok()
                && PtInRect(&bounds, point).as_bool()
        };
        if menu_end_lost(selected, foreground_of(self.hwnd), cursor_in_panel) {
            return MenuEnd::Lost;
        }
        let foreground = self.activate();
        let _ = set_poll_timer(self.hwnd, should_poll(foreground, self.closing()));
        if foreground {
            MenuEnd::Active
        } else {
            MenuEnd::Unfocused
        }
    }
    pub fn closing(&self) -> bool {
        matches!(self.motion, Motion::Closing(..))
    }
    pub fn finish_open(&mut self) {
        if matches!(self.motion, Motion::Opening(_)) {
            self.motion = Motion::Open;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), FADE_TIMER);
            }
            let _ = self.present();
        }
    }
    pub fn close(&mut self) -> bool {
        if self.closing() {
            return false;
        }
        self.tip = None;
        change_window_state(self.hwnd, |state| state.closing = true);
        self.motion = Motion::Closing(Instant::now(), self.progress());
        unsafe {
            let _ = KillTimer(Some(self.hwnd), POLL_TIMER);
            SetTimer(Some(self.hwnd), FADE_TIMER, 16, None) == 0
        }
    }
    fn progress(&self) -> f32 {
        match self.motion {
            Motion::Hidden => 0.0,
            Motion::Opening(start) => easing(start.elapsed().as_secs_f32() / 0.25),
            Motion::Open => 1.0,
            Motion::Closing(start, from) => {
                from * (1.0 - (start.elapsed().as_secs_f32() / 0.12).clamp(0.0, 1.0))
            }
        }
    }
    fn present(&mut self) -> Result<()> {
        let progress = self.progress();
        let shift = if matches!(self.motion, Motion::Opening(_) | Motion::Hidden) {
            (16.0 * self.scale * (1.0 - progress)).round() as i32
        } else {
            0
        };
        let (Some(image), Some(surface)) = (&self.image, &mut self.surface) else {
            return Ok(());
        };
        let base = (!self.acrylic).then_some(theme::current().apps.base);
        surface.copy_faded(image, (progress * 255.0).round() as u8, base);
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                self.pos.x,
                self.pos.y + shift,
                surface.w as i32,
                surface.h as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            let _ = UpdateWindow(self.hwnd);
        }
        Ok(())
    }
    /// Returns true when the close transition has finished.
    pub fn fade(&mut self) -> bool {
        let done = match self.motion {
            Motion::Opening(start) if start.elapsed().as_millis() >= 250 => {
                self.motion = Motion::Open;
                true
            }
            Motion::Closing(start, _) if start.elapsed().as_millis() >= 120 => return true,
            _ => false,
        };
        let _ = self.present();
        if done {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), FADE_TIMER);
            }
        }
        false
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.tip = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), FADE_TIMER);
            let _ = KillTimer(Some(self.hwnd), POLL_TIMER);
            if window_state(self.hwnd).is_some() {
                WINDOW_STATE.set(None);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn mouse_buttons() -> u8 {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
        .into_iter()
        .enumerate()
        .fold(0, |buttons, (index, key)| {
            if unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0 {
                buttons | (1 << index)
            } else {
                buttons
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_grace_and_internal_activation_do_not_close_panel() {
        let ms = Duration::from_millis;
        // Foreground not obtained yet: the grace period applies.
        assert!(!close_on_deactivate(ms(299), false, false, false));
        assert!(close_on_deactivate(ms(300), false, false, false));
        // Foreground obtained: a real focus loss closes immediately.
        assert!(close_on_deactivate(ms(10), false, false, true));
        assert!(!close_on_deactivate(
            Duration::from_secs(1),
            true,
            false,
            true
        ));
        assert!(!close_on_deactivate(
            Duration::from_secs(1),
            false,
            true,
            true
        ));
    }

    #[test]
    fn foreground_retry_only_when_not_obtained() {
        let ms = Duration::from_millis;
        assert!(should_retry_foreground(false, ms(10), false));
        assert!(should_retry_foreground(false, ms(900), true));
        assert!(!should_retry_foreground(false, ms(900), false));
        assert!(!should_retry_foreground(true, ms(10), true));
    }

    #[test]
    fn poll_runs_only_while_panel_is_not_foreground() {
        assert!(!should_poll(true, false));
        assert!(should_poll(false, false));
        assert!(!should_poll(false, true));
    }

    #[test]
    fn poll_closes_on_foreign_foreground_or_outside_press() {
        assert!(poll_closes(true, true, false, false));
        assert!(!poll_closes(false, true, false, false));
        assert!(poll_closes(false, false, true, true));
        assert!(!poll_closes(true, false, true, false));
        assert!(!poll_closes(true, false, false, true));
    }

    #[test]
    fn menu_end_decision() {
        use Foreground::*;
        // Esc with the cursor still on the panel keeps it open.
        assert!(!menu_end_lost(false, Panel, true));
        assert!(!menu_end_lost(false, Nobody, true));
        assert!(!menu_end_lost(false, OwnThread, true));
        // A selected command keeps it open.
        assert!(!menu_end_lost(true, Panel, false));
        // Click outside without a selection closes it.
        assert!(menu_end_lost(false, Panel, false));
        assert!(menu_end_lost(false, Nobody, false));
        // Foreground moved to another thread or process.
        assert!(menu_end_lost(false, Other, true));
        assert!(menu_end_lost(true, Other, true));
    }

    #[test]
    fn invalid_surface_dimensions_fail_before_gdi_allocation() {
        assert!(Surface::new(0, 10).is_err());
        assert!(Surface::new(10, 0).is_err());
        assert!(Surface::new(u32::MAX, 10).is_err());
        assert!(Surface::new(i32::MAX as u32, i32::MAX as u32).is_err());
    }
}
