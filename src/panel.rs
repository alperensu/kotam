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
                GetAsyncKeyState, GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
                VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_RETURN,
                VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, VK_XBUTTON1, VK_XBUTTON2,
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
pub const KEY: usize = 10;
pub const EXPAND: usize = 11;
pub const ACTIVATION: usize = 12;
const FADE_TIMER: usize = 1;
const POLL_TIMER: usize = 2;
const EXPAND_TIMER: usize = 3;
const OPEN_GRACE: Duration = Duration::from_millis(300);
const CLASS: windows::core::PCWSTR = w!("KotamPanel");
#[derive(Clone, Copy)]
struct WindowState {
    hwnd: HWND,
    paint: Option<PaintTarget>,
    opened_at: Option<Instant>,
    menu_open: bool,
    closing: bool,
    /// One-way: set once `GetForegroundWindow()` was really the panel.
    seen_foreground: bool,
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

/// How a window relates to the panel; the single input of every focus decision.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Relation {
    Panel,
    Nobody,
    /// Another window of Kotam's own UI thread (menu, tooltip, widget).
    OwnThread,
    /// A window of the Explorer process that owns `Shell_TrayWnd` (any thread).
    Explorer,
    /// A window of any other thread or process: the user switched away.
    Foreign,
}

fn relation_from(
    is_null: bool,
    is_panel: bool,
    thread: u32,
    own_thread: u32,
    pid: u32,
    tray_pid: u32,
) -> Relation {
    if is_null {
        Relation::Nobody
    } else if is_panel {
        Relation::Panel
    } else if thread == own_thread {
        Relation::OwnThread
    } else if tray_pid != 0 && pid == tray_pid {
        Relation::Explorer
    } else {
        Relation::Foreign
    }
}

fn relation_of(window: HWND, panel: HWND) -> Relation {
    unsafe {
        let mut tray_pid = 0u32;
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            GetWindowThreadProcessId(tray, Some(&mut tray_pid));
        }
        let mut pid = 0u32;
        let thread = if window.is_invalid() {
            0
        } else {
            GetWindowThreadProcessId(window, Some(&mut pid))
        };
        relation_from(
            window.is_invalid(),
            window == panel,
            thread,
            GetCurrentThreadId(),
            pid,
            tray_pid,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Deactivation {
    /// Our own UI or an open menu took the activation.
    Keep,
    /// Explorer's taskbar thread grabbed it during the opening grace period.
    Retry,
    /// Nobody to judge by (NULL activated window and NULL foreground): the poll decides.
    Wait,
    Close,
}

/// `WA_INACTIVE` decision. `next` is the window being activated; `foreground` is
/// the current `GetForegroundWindow()` relation, used only when `next` is NULL
/// (cross-process switches report no activated window).
fn deactivation(
    elapsed: Duration,
    next: Relation,
    foreground: Relation,
    menu_open: bool,
) -> Deactivation {
    let judged = if next == Relation::Nobody {
        foreground
    } else {
        next
    };
    if menu_open || matches!(judged, Relation::Panel | Relation::OwnThread) {
        Deactivation::Keep
    } else if judged == Relation::Nobody {
        Deactivation::Wait
    } else if elapsed < OPEN_GRACE && judged == Relation::Explorer {
        Deactivation::Retry
    } else {
        Deactivation::Close
    }
}

/// The opening foreground window is exempt only until the panel was really foreground once.
fn baseline_exempt(at_baseline: bool, seen_foreground: bool) -> bool {
    at_baseline && !seen_foreground
}

fn mark_seen_foreground(hwnd: HWND) {
    change_window_state(hwnd, |state| state.seen_foreground = true);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PollStep {
    /// The panel is the foreground window: stop polling, never read the mouse.
    Stop,
    /// A foreign window took over: close, never read the mouse.
    Close,
    /// Opening grace period and nothing foreign: try the foreground again.
    Retry,
    /// Nothing decided yet; the outside-click check may follow.
    Wait,
}

/// Foreground/close decisions come first; `GetAsyncKeyState` is only read for
/// `Retry`/`Wait`. `at_baseline` is true while the foreground window is still the
/// one that was in front when the panel opened.
fn poll_step(
    elapsed: Duration,
    foreground: Relation,
    at_baseline: bool,
    seen_foreground: bool,
) -> PollStep {
    match foreground {
        Relation::Panel => PollStep::Stop,
        Relation::Foreign if !at_baseline => PollStep::Close,
        // NULL foreground after the panel was foreground once: a transition, wait.
        Relation::Nobody if seen_foreground => PollStep::Wait,
        _ if elapsed < OPEN_GRACE => PollStep::Retry,
        _ => PollStep::Wait,
    }
}

fn poll_reads_mouse(step: PollStep) -> bool {
    matches!(step, PollStep::Retry | PollStep::Wait)
}

/// The outside-click poll only runs while the panel is open and not the foreground.
fn should_poll(panel_foreground: bool, closing: bool) -> bool {
    !panel_foreground && !closing
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuEnd {
    /// The panel is active again.
    Active,
    /// Nothing took the focus but the panel could not get it either; polling continues.
    Unfocused,
    /// The user moved on to another process or thread; close the panel.
    Lost,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuEndStep {
    Lost,
    Activate,
    /// NULL foreground: stay open, keep polling, do not activate.
    Hold,
}

/// Esc or a command keeps the panel open as long as the foreground is still ours;
/// the cursor position plays no role.
fn menu_end_step(foreground: Relation) -> MenuEndStep {
    match foreground {
        Relation::Foreign | Relation::Explorer => MenuEndStep::Lost,
        Relation::Nobody => MenuEndStep::Hold,
        Relation::Panel | Relation::OwnThread => MenuEndStep::Activate,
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
            // A local activation alone is not the foreground: keep polling until
            // GetForegroundWindow() really is the panel.
            if unsafe { GetForegroundWindow() } == hwnd {
                mark_seen_foreground(hwnd);
                let _ = set_poll_timer(hwnd, false);
            }
            // The background (acrylic vs. solid) follows the real foreground state.
            post(ACTIVATION, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            post(ACTIVATION, hwnd.0 as isize);
            let next = relation_of(HWND(lp.0 as *mut _), hwnd);
            let foreground = if next == Relation::Nobody {
                relation_of(unsafe { GetForegroundWindow() }, hwnd)
            } else {
                next
            };
            if let Some(state) = window_state(hwnd)
                && let Some(opened_at) = state.opened_at
            {
                match deactivation(opened_at.elapsed(), next, foreground, state.menu_open) {
                    Deactivation::Close => post(FOCUS_LOST, hwnd.0 as isize),
                    Deactivation::Retry | Deactivation::Wait | Deactivation::Keep => {}
                }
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
        WM_KEYDOWN if is_card_key(wp.0 as u16) => {
            let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
            post(KEY, (wp.0 & 0xffff) as isize | (isize::from(shift) << 16));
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
        WM_TIMER if wp.0 == EXPAND_TIMER => {
            post(EXPAND, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == POLL_TIMER => {
            if window_state(hwnd).is_some_and(|state| !state.menu_open && !state.closing) {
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
    pub(crate) fn dc(&self) -> HDC {
        self.dc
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

/// Keys that move the card focus or toggle a card.
fn is_card_key(vk: u16) -> bool {
    [VK_TAB, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_RETURN, VK_SPACE]
        .iter()
        .any(|key| key.0 == vk)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CardKey {
    Focus(usize),
    Toggle(usize),
    Ignore,
}

/// Keyboard navigation over `count` cards: Tab/Shift+Tab and the arrow keys wrap
/// around, Home/End jump, Enter/Space toggle the focused card.
fn card_key(vk: u16, shift: bool, current: Option<usize>, count: usize) -> CardKey {
    if count == 0 {
        return CardKey::Ignore;
    }
    let forward = |current: Option<usize>| current.map_or(0, |i| (i + 1) % count);
    let backward = |current: Option<usize>| current.map_or(count - 1, |i| (i + count - 1) % count);
    let key = |k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| k.0 == vk;
    if key(VK_TAB) {
        CardKey::Focus(if shift {
            backward(current)
        } else {
            forward(current)
        })
    } else if key(VK_DOWN) {
        CardKey::Focus(forward(current))
    } else if key(VK_UP) {
        CardKey::Focus(backward(current))
    } else if key(VK_HOME) {
        CardKey::Focus(0)
    } else if key(VK_END) {
        CardKey::Focus(count - 1)
    } else if key(VK_RETURN) || key(VK_SPACE) {
        current
            .filter(|&i| i < count)
            .map_or(CardKey::Ignore, CardKey::Toggle)
    } else {
        CardKey::Ignore
    }
}

/// Top-left of the panel: against the right edge of the work area, 12 px above
/// the taskbar (or below a top taskbar, beside a left one).
fn place(work: RECT, monitor: RECT, w: i32, h: i32, gap: i32) -> POINT {
    let right = work.right - w - gap;
    let bottom = work.bottom - h - gap;
    let (x, y) = if work.left > monitor.left {
        (work.left + gap, bottom)
    } else if work.right < monitor.right {
        (right, bottom)
    } else if work.top > monitor.top {
        (right, work.top + gap)
    } else {
        (right, bottom)
    };
    POINT {
        x: x.clamp(work.left, (work.right - w).max(work.left)),
        y: y.clamp(work.top, (work.bottom - h).max(work.top)),
    }
}

pub struct Panel {
    pub hwnd: HWND,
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
    /// The system acrylic backdrop is available.
    acrylic: bool,
    /// The panel is the foreground window; DWM paints an inactive window's backdrop flat gray.
    foreground: bool,
    motion: Motion,
    buttons: u8,
    baseline_foreground: isize,
    /// Card extents (top, bottom) of the last frame, unscrolled logical pixels.
    cards: Vec<(f32, f32)>,
    expanded: Option<String>,
    collapsing: Option<String>,
    reveal_start: Option<Instant>,
    hover_card: Option<usize>,
    focus: Option<usize>,
}
impl Panel {
    pub fn open() -> Result<Self> {
        unsafe {
            // The panel lives on the primary monitor, like the taskbar widget.
            let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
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
                closing: false,
                seen_foreground: false,
            }));
            let acrylic = configure_backdrop(hwnd);
            Ok(Self {
                hwnd,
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
                // Optimistic: the panel is about to be activated; events correct it.
                foreground: true,
                motion: Motion::Hidden,
                buttons: 0,
                baseline_foreground: 0,
                cards: Vec::new(),
                expanded: None,
                collapsing: None,
                reveal_start: None,
                hover_card: None,
                focus: None,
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
    /// Pointer position (client pixels in `lp`) in logical pixels.
    fn logical(&self, lp: isize) -> (f32, f32) {
        (
            (lp as i16) as f32 / self.scale,
            ((lp >> 16) as i16) as f32 / self.scale,
        )
    }
    fn card_at(&self, lp: isize) -> Option<usize> {
        let (x, y) = self.logical(lp);
        if !(12.0..348.0).contains(&x) || y >= self.footer.top {
            return None;
        }
        let y = y + self.scroll;
        self.cards
            .iter()
            .position(|&(top, bottom)| y >= top && y < bottom)
    }
    pub fn set_hover(&mut self, fonts: &mut Fonts, lp: Option<isize>, busy: bool) -> bool {
        let hover = lp.and_then(|lp| self.button_hit(lp, busy));
        let scroll = lp.is_some_and(|lp| {
            let (x, y) = self.logical(lp);
            self.max_scroll > 0.0 && x >= 348.0 && y < self.footer.top
        });
        let card = lp.and_then(|lp| self.card_at(lp));
        if hover == self.hover && scroll == self.scroll_hover && card == self.hover_card {
            return false;
        }
        self.scroll_hover = scroll;
        self.hover_card = card;
        if hover != self.hover {
            self.tip = None;
            self.hover = hover;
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
                let px = |v: f32| (v * self.scale) as i32;
                let target = RECT {
                    left: self.pos.x + px(x),
                    top: self.pos.y + px(self.footer.top + 8.0),
                    right: self.pos.x + px(x + width),
                    bottom: self.pos.y + px(self.footer.top + 40.0),
                };
                self.tip = Tooltip::show(
                    fonts,
                    label,
                    target,
                    px(4.0),
                    theme::current().apps.light,
                    self.scale,
                )
                .ok();
            }
        }
        true
    }
    /// Mouse click on a card: expands it (collapsing the open one) or collapses it.
    pub fn click_card(&mut self, lp: isize, s: &Snapshot) -> bool {
        let Some(key) = self
            .card_at(lp)
            .and_then(|i| s.pools.get(i))
            .map(|p| p.key.clone())
        else {
            return false;
        };
        self.focus = None;
        self.toggle_card(key);
        true
    }
    /// Keyboard: Tab/arrows move the focus ring, Enter/Space toggle the focused card.
    pub fn key(&mut self, value: isize, s: &Snapshot) -> bool {
        let (vk, shift) = ((value & 0xffff) as u16, value >> 16 != 0);
        self.tip = None;
        match card_key(vk, shift, self.focus, s.pools.len()) {
            CardKey::Focus(i) => {
                self.focus = Some(i);
                self.scroll_focus_into_view();
                true
            }
            CardKey::Toggle(i) => {
                if let Some(pool) = s.pools.get(i) {
                    self.toggle_card(pool.key.clone());
                }
                true
            }
            CardKey::Ignore => false,
        }
    }
    fn scroll_focus_into_view(&mut self) {
        let Some((top, bottom)) = self.focus.and_then(|i| self.cards.get(i).copied()) else {
            return;
        };
        let view = self.footer.top;
        if top - 12.0 < self.scroll {
            self.scroll = top - 12.0;
        } else if bottom + 12.0 > self.scroll + view {
            self.scroll = bottom + 12.0 - view;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
    }
    fn toggle_card(&mut self, key: String) {
        let open = self.expanded.take();
        if open.as_deref() != Some(key.as_str()) {
            self.expanded = Some(key);
        }
        self.collapsing = open;
        self.reveal_start = Some(Instant::now());
        unsafe {
            let _ = SetTimer(Some(self.hwnd), EXPAND_TIMER, 16, None);
        }
    }
    /// Advances the expand/collapse transition; true while it is still running.
    pub fn animation_step(&mut self) -> bool {
        if self
            .reveal_start
            .is_some_and(|t| t.elapsed().as_secs_f32() * 1000.0 >= render::REVEAL_MS)
        {
            self.reveal_start = None;
            self.collapsing = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), EXPAND_TIMER);
            }
        }
        self.reveal_start.is_some()
    }
    /// Re-reads whether the panel is the foreground window; true when that changed
    /// (the background switches between acrylic and opaque).
    pub fn sync_foreground(&mut self) -> bool {
        let foreground = unsafe { GetForegroundWindow() } == self.hwnd;
        let changed = foreground != self.foreground;
        self.foreground = foreground;
        changed
    }
    /// Acrylic only while foreground: DWM draws an inactive window's backdrop flat gray.
    fn blur(&self) -> bool {
        self.acrylic && self.foreground
    }
    fn position(&self, w: i32, h: i32) -> POINT {
        place(
            self.work,
            self.monitor,
            w,
            h,
            (12.0 * self.scale).round() as i32,
        )
    }
    pub fn redraw(
        &mut self,
        fonts: &mut Fonts,
        s: &Snapshot,
        history: &[History],
        busy: bool,
    ) -> Result<()> {
        let height = (self.work.bottom - self.work.top) as f32 * 0.70 / self.scale;
        let progress = self.reveal_start.map_or(1.0, |t| {
            easing(t.elapsed().as_secs_f32() * 1000.0 / render::REVEAL_MS)
        });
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
                acrylic: self.blur(),
                hover: self.hover,
                scroll_hover: self.scroll_hover,
                hover_card: self.hover_card,
                focus: self.focus.filter(|&i| i < s.pools.len()),
                expanded: self.expanded.as_deref(),
                closing: self.collapsing.as_deref(),
                progress,
            },
        )?;
        self.max_scroll = frame.max_scroll;
        self.scroll = self.scroll.min(self.max_scroll);
        self.footer = frame.footer;
        self.cards = frame.cards;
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
            // True only when GetForegroundWindow() really is the panel.
            let foreground = self.activate();
            if foreground {
                mark_seen_foreground(self.hwnd);
            }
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
        if self.closing() {
            return false;
        }
        let elapsed = window_state(self.hwnd)
            .and_then(|state| state.opened_at)
            .map_or(Duration::MAX, |opened_at| opened_at.elapsed());
        let step = |panel: &Self| {
            let fg = unsafe { GetForegroundWindow() };
            let seen = window_state(panel.hwnd).is_some_and(|state| state.seen_foreground);
            poll_step(
                elapsed,
                relation_of(fg, panel.hwnd),
                baseline_exempt(fg.0 as isize == panel.baseline_foreground, seen),
                seen,
            )
        };
        let mut verdict = step(self);
        if verdict == PollStep::Retry {
            self.activate();
            verdict = step(self);
            if verdict == PollStep::Retry {
                verdict = PollStep::Wait;
            }
        }
        match verdict {
            PollStep::Stop => {
                mark_seen_foreground(self.hwnd);
                let _ = set_poll_timer(self.hwnd, false);
                return false;
            }
            PollStep::Close => return true,
            PollStep::Retry | PollStep::Wait => {}
        }
        debug_assert!(poll_reads_mouse(verdict));
        let buttons = mouse_buttons();
        let pressed = buttons & !self.buttons != 0;
        self.buttons = buttons;
        pressed && self.cursor_outside()
    }
    fn cursor_outside(&self) -> bool {
        unsafe {
            let mut point = POINT::default();
            let mut bounds = RECT::default();
            GetCursorPos(&mut point).is_ok()
                && GetWindowRect(self.hwnd, &mut bounds).is_ok()
                && !PtInRect(&bounds, point).as_bool()
        }
    }
    pub fn begin_menu(&self) {
        change_window_state(self.hwnd, |state| state.menu_open = true);
        self.activate();
    }
    pub fn end_menu(&mut self) -> MenuEnd {
        change_window_state(self.hwnd, |state| state.menu_open = false);
        let fg = unsafe { GetForegroundWindow() };
        let step = menu_end_step(relation_of(fg, self.hwnd));
        if step == MenuEndStep::Lost {
            return MenuEnd::Lost;
        }
        let foreground = step == MenuEndStep::Activate && self.activate();
        if foreground {
            mark_seen_foreground(self.hwnd);
        }
        let _ = set_poll_timer(self.hwnd, should_poll(foreground, self.closing()));
        if foreground {
            MenuEnd::Active
        } else {
            self.buttons = mouse_buttons();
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
        let base = (!self.blur()).then_some(theme::current().apps.base);
        let (Some(image), Some(surface)) = (&self.image, &mut self.surface) else {
            return Ok(());
        };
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
            let _ = KillTimer(Some(self.hwnd), EXPAND_TIMER);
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

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn relations() {
        use Relation::*;
        // args: is_null, is_panel, thread, own_thread, pid, tray_pid
        assert_eq!(relation_from(true, false, 0, 1, 0, 20), Nobody);
        assert_eq!(relation_from(false, true, 1, 1, 10, 20), Panel);
        assert_eq!(relation_from(false, false, 1, 1, 10, 20), OwnThread);
        // Different thread, same process as Shell_TrayWnd: Explorer.
        assert_eq!(relation_from(false, false, 5, 1, 20, 20), Explorer);
        // Foreign process.
        assert_eq!(relation_from(false, false, 3, 1, 30, 20), Foreign);
        // Unknown tray process never makes a window Explorer's.
        assert_eq!(relation_from(false, false, 3, 1, 0, 0), Foreign);
    }

    #[test]
    fn deactivation_grace_boundary() {
        use Relation::*;
        let d = |ms, next, fg, menu| deactivation(MS(ms), next, fg, menu);
        assert_eq!(d(299, Explorer, Explorer, false), Deactivation::Retry);
        assert_eq!(d(300, Explorer, Explorer, false), Deactivation::Close);
        assert_eq!(d(10, Foreign, Foreign, false), Deactivation::Close);
        assert_eq!(d(900, Foreign, Foreign, false), Deactivation::Close);
        assert_eq!(d(10, OwnThread, OwnThread, false), Deactivation::Keep);
        assert_eq!(d(900, OwnThread, OwnThread, false), Deactivation::Keep);
        assert_eq!(d(900, Foreign, Foreign, true), Deactivation::Keep);
    }

    #[test]
    fn deactivation_with_null_next_uses_foreground() {
        use Relation::*;
        let d = |ms, fg| deactivation(MS(ms), Nobody, fg, false);
        // Foreign foreground (also the opening window) closes even inside the grace.
        assert_eq!(d(10, Foreign), Deactivation::Close);
        assert_eq!(d(900, Foreign), Deactivation::Close);
        // Explorer: retry in grace, then close.
        assert_eq!(d(299, Explorer), Deactivation::Retry);
        assert_eq!(d(300, Explorer), Deactivation::Close);
        // NULL foreground: leave it to the poll.
        assert_eq!(d(10, Nobody), Deactivation::Wait);
        assert_eq!(d(900, Nobody), Deactivation::Wait);
        assert_eq!(d(10, Panel), Deactivation::Keep);
        assert_eq!(d(10, OwnThread), Deactivation::Keep);
    }

    #[test]
    fn baseline_exemption_ends_once_panel_was_foreground() {
        use Relation::*;
        assert!(baseline_exempt(true, false));
        assert!(!baseline_exempt(true, true));
        assert!(!baseline_exempt(false, false));
        // Back on the opening window after the panel was foreground: close.
        let exempt = baseline_exempt(true, true);
        assert_eq!(poll_step(MS(900), Foreign, exempt, false), PollStep::Close);
        // Before it ever was foreground the exemption holds.
        let exempt = baseline_exempt(true, false);
        assert_eq!(poll_step(MS(900), Foreign, exempt, false), PollStep::Wait);
    }

    #[test]
    fn poll_decides_foreground_before_reading_mouse() {
        use Relation::*;
        assert_eq!(poll_step(MS(10), Panel, false, false), PollStep::Stop);
        assert_eq!(poll_step(MS(900), Panel, true, false), PollStep::Stop);
        // A foreign window that is not the opening baseline closes at any time.
        assert_eq!(poll_step(MS(10), Foreign, false, false), PollStep::Close);
        assert_eq!(poll_step(MS(900), Foreign, false, false), PollStep::Close);
        // Explorer / baseline / own windows: retry in grace, then wait.
        assert_eq!(poll_step(MS(299), Explorer, false, false), PollStep::Retry);
        assert_eq!(poll_step(MS(300), Explorer, false, false), PollStep::Wait);
        assert_eq!(poll_step(MS(299), Foreign, true, false), PollStep::Retry);
        assert_eq!(poll_step(MS(300), Foreign, true, false), PollStep::Wait);
        assert_eq!(poll_step(MS(10), OwnThread, false, false), PollStep::Retry);
        // NULL foreground: retry activate only if the panel never was foreground.
        assert_eq!(poll_step(MS(10), Nobody, false, false), PollStep::Retry);
        assert_eq!(poll_step(MS(10), Nobody, false, true), PollStep::Wait);
        assert_eq!(poll_step(MS(900), Nobody, false, false), PollStep::Wait);
        for step in [PollStep::Stop, PollStep::Close] {
            assert!(!poll_reads_mouse(step));
        }
        for step in [PollStep::Retry, PollStep::Wait] {
            assert!(poll_reads_mouse(step));
        }
    }

    #[test]
    fn poll_runs_only_while_panel_is_not_foreground() {
        assert!(!should_poll(true, false));
        assert!(should_poll(false, false));
        assert!(!should_poll(false, true));
    }

    #[test]
    fn menu_end_decision() {
        use Relation::*;
        // Esc or a command with our own process in front keeps the panel open.
        assert_eq!(menu_end_step(Panel), MenuEndStep::Activate);
        assert_eq!(menu_end_step(OwnThread), MenuEndStep::Activate);
        // NULL foreground: stay open, no activate, polling continues.
        assert_eq!(menu_end_step(Nobody), MenuEndStep::Hold);
        // Another process or thread in front closes it.
        assert_eq!(menu_end_step(Foreign), MenuEndStep::Lost);
        assert_eq!(menu_end_step(Explorer), MenuEndStep::Lost);
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn panel_hugs_the_right_edge_above_a_bottom_taskbar() {
        let monitor = rect(0, 0, 1920, 1080);
        let work = rect(0, 0, 1920, 1032);
        let p = place(work, monitor, 360, 500, 12);
        assert_eq!((p.x, p.y), (1920 - 360 - 12, 1032 - 500 - 12));
        // No taskbar edge (auto-hide): still bottom right of the work area.
        let p = place(monitor, monitor, 360, 500, 12);
        assert_eq!((p.x, p.y), (1548, 1080 - 500 - 12));
    }

    #[test]
    fn panel_follows_the_taskbar_edge() {
        let monitor = rect(0, 0, 1920, 1080);
        // Top taskbar: below it, still right aligned.
        let top = place(rect(0, 48, 1920, 1080), monitor, 360, 400, 12);
        assert_eq!((top.x, top.y), (1548, 60));
        // Left taskbar: next to it at the bottom.
        let left = place(rect(64, 0, 1920, 1080), monitor, 360, 400, 12);
        assert_eq!((left.x, left.y), (76, 1080 - 400 - 12));
        // Right taskbar: against it, bottom aligned.
        let right = place(rect(0, 0, 1856, 1080), monitor, 360, 400, 12);
        assert_eq!((right.x, right.y), (1856 - 360 - 12, 1080 - 400 - 12));
    }

    #[test]
    fn panel_position_at_150_percent_dpi() {
        // 2560x1440 at 150%: 3840x2160 physical, 96 px taskbar, 18 px gap, 540 px wide.
        let monitor = rect(0, 0, 3840, 2160);
        let work = rect(0, 0, 3840, 2064);
        let p = place(work, monitor, 540, 760, 18);
        assert_eq!((p.x, p.y), (3840 - 540 - 18, 2064 - 760 - 18));
        // Taller than the work area: pinned to its top edge, never off screen.
        let tall = place(work, monitor, 540, 5000, 18);
        assert_eq!(tall.y, 0);
        // A second monitor to the left keeps its own coordinates.
        let monitor = rect(-1920, 0, 0, 1080);
        let p = place(rect(-1920, 0, 0, 1032), monitor, 360, 400, 12);
        assert_eq!((p.x, p.y), (-360 - 12, 1032 - 400 - 12));
    }

    #[test]
    fn keyboard_moves_focus_between_cards_and_toggles() {
        let key = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, shift, cur| {
            card_key(vk.0, shift, cur, 3)
        };
        assert_eq!(key(VK_TAB, false, None), CardKey::Focus(0));
        assert_eq!(key(VK_TAB, false, Some(0)), CardKey::Focus(1));
        assert_eq!(key(VK_TAB, false, Some(2)), CardKey::Focus(0));
        assert_eq!(key(VK_TAB, true, None), CardKey::Focus(2));
        assert_eq!(key(VK_TAB, true, Some(0)), CardKey::Focus(2));
        assert_eq!(key(VK_DOWN, false, Some(1)), CardKey::Focus(2));
        assert_eq!(key(VK_UP, false, Some(1)), CardKey::Focus(0));
        assert_eq!(key(VK_HOME, false, Some(2)), CardKey::Focus(0));
        assert_eq!(key(VK_END, false, Some(0)), CardKey::Focus(2));
        assert_eq!(key(VK_RETURN, false, Some(1)), CardKey::Toggle(1));
        assert_eq!(key(VK_SPACE, false, Some(2)), CardKey::Toggle(2));
        // Nothing focused or out of range: Enter/Space do nothing.
        assert_eq!(key(VK_RETURN, false, None), CardKey::Ignore);
        assert_eq!(key(VK_SPACE, false, Some(7)), CardKey::Ignore);
        assert_eq!(card_key(VK_TAB.0, false, None, 0), CardKey::Ignore);
        assert!(is_card_key(VK_TAB.0) && !is_card_key(0x41));
    }

    #[test]
    fn invalid_surface_dimensions_fail_before_gdi_allocation() {
        assert!(Surface::new(0, 10).is_err());
        assert!(Surface::new(10, 0).is_err());
        assert!(Surface::new(u32::MAX, 10).is_err());
        assert!(Surface::new(i32::MAX as u32, i32::MAX as u32).is_err());
    }
}
