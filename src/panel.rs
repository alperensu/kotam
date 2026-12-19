use crate::{
    model::Snapshot,
    render::{self, Fonts},
    storage::History,
};
use anyhow::{Result, anyhow};
use std::{mem::size_of, time::Instant};
use tiny_skia::Pixmap;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{
            Dwm::{
                DWMNCRP_ENABLED, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE,
                DWMWCP_ROUND, DwmSetWindowAttribute,
            },
            Gdi::*,
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};
pub const PANEL_EVENT: u32 = WM_APP + 2;
pub const CLOSE: usize = 1;
pub const REFRESH: usize = 2;
pub const SCROLL: usize = 3;
pub const HOVER: usize = 4;
pub const UNHOVER: usize = 5;
pub const FADE: usize = 6;
const FADE_TIMER: usize = 1;
const CLASS: windows::core::PCWSTR = w!("KotamPanel");
fn post(code: usize, value: isize) {
    unsafe {
        let _ = PostThreadMessageW(
            GetCurrentThreadId(),
            PANEL_EVENT,
            WPARAM(code),
            LPARAM(value),
        );
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE if wp.0 & 0xffff == 0 => {
            post(CLOSE, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_CLOSE => {
            post(CLOSE, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            post(CLOSE, hwnd.0 as isize);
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
}
impl Surface {
    pub(crate) fn new(w: u32, h: u32) -> Result<Self> {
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
            let old = SelectObject(dc, bmp.into());
            Ok(Self {
                dc,
                bmp,
                old,
                bits: bits.cast(),
                w,
                h,
            })
        }
    }
    pub(crate) fn copy(&mut self, image: &Pixmap) {
        let dst =
            unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) };
        for (d, s) in dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(image.data().as_chunks::<4>().0)
        {
            d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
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
pub struct Panel {
    pub hwnd: HWND,
    anchor: POINT,
    work: RECT,
    monitor: RECT,
    scale: f32,
    surface: Option<Surface>,
    pos: POINT,
    pub scroll: f32,
    pub max_scroll: f32,
    pub hover: bool,
    started: Instant,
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
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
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
            let corner = DWMWCP_ROUND;
            let policy = DWMNCRP_ENABLED;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as *const std::ffi::c_void,
                size_of_val(&corner) as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY,
                &policy as *const _ as *const std::ffi::c_void,
                size_of_val(&policy) as u32,
            );
            Ok(Self {
                hwnd,
                anchor,
                work: info.rcWork,
                monitor: info.rcMonitor,
                scale: dx as f32 / 96.0,
                surface: None,
                pos: POINT::default(),
                scroll: 0.0,
                max_scroll: 0.0,
                hover: false,
                started: Instant::now(),
            })
        }
    }
    pub fn button_hit(&self, lp: isize, busy: bool) -> bool {
        if busy {
            return false;
        }
        let x = (lp as i16) as f32 / self.scale;
        let y = ((lp >> 16) as i16) as f32 / self.scale;
        (310.0..=364.0).contains(&x) && (12.0..=36.0).contains(&y)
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
            x: x.clamp(r.left, (r.right - w).max(r.left)),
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
            self.hover,
        );
        self.max_scroll = frame.max_scroll;
        self.scroll = self.scroll.min(self.max_scroll);
        let (w, h) = (frame.image.width(), frame.image.height());
        self.pos = self.position(w as i32, h as i32);
        if self.surface.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            self.surface = Some(Surface::new(w, h)?);
        }
        let alpha = self.alpha();
        let surface = self.surface.as_mut().unwrap();
        surface.copy(&frame.image);
        surface.present(self.hwnd, Some(self.pos), alpha)?;
        Ok(())
    }
    pub fn show(&mut self) {
        self.started = Instant::now();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            SetTimer(Some(self.hwnd), FADE_TIMER, 16, None);
        }
    }
    fn alpha(&self) -> u8 {
        (self.started.elapsed().as_millis().min(200) * 255 / 200) as u8
    }
    pub fn fade(&self) {
        let alpha = self.alpha();
        if let Some(s) = &self.surface {
            let _ = s.present(self.hwnd, Some(self.pos), alpha);
        }
        if alpha == 255 {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), FADE_TIMER);
            }
        }
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), FADE_TIMER);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
