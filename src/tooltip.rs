//! Windows 11 style tooltip: a small rounded popup with a system shadow, drawn
//! with the same fonts as the panel. It appears after a short delay, never takes
//! activation or mouse input, and disappears the moment it is dropped.
use crate::{
    panel::Surface,
    render::{self, Fonts},
    theme::{Rgba, Theme},
};
use anyhow::{Result, anyhow};
use std::cell::RefCell;
use tiny_skia::{Pixmap, Stroke, Transform};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL,
                DwmSetWindowAttribute,
            },
            Gdi::{
                BeginPaint, BitBlt, EndPaint, GetMonitorInfoW, HDC, MONITOR_DEFAULTTONEAREST,
                MONITORINFO, MonitorFromRect, PAINTSTRUCT, SRCCOPY,
            },
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

/// Delay before the tooltip becomes visible.
pub const DELAY_MS: u32 = 400;
/// DESIGN `dark-tooltip` / `light-tooltip`.
const DARK: Rgba = [44, 44, 44, 255];
const LIGHT: Rgba = [249, 249, 249, 255];
pub const MAX_LINES: usize = 3;
/// Widest text line, logical pixels (Windows tooltips wrap at about this width).
const MAX_TEXT_WIDTH: f32 = 280.0;
const CLASS: PCWSTR = w!("KotamTooltip");
const SHOW_TIMER: usize = 1;

#[derive(Clone, Copy)]
struct Paint {
    hwnd: HWND,
    /// Creation counter: a recycled window handle never matches an older tooltip.
    serial: u64,
    dc: HDC,
    width: i32,
    height: i32,
}

thread_local! {
    // Window state lives on the UI thread, keyed by window handle; nothing is
    // stored in the window itself, so no other process can point it elsewhere.
    static PAINTS: RefCell<Vec<Paint>> = const { RefCell::new(Vec::new()) };
    static SERIAL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn next_serial() -> u64 {
    SERIAL.with(|s| {
        s.set(s.get() + 1);
        s.get()
    })
}

fn paint_of(hwnd: HWND) -> Option<Paint> {
    PAINTS.with(|p| p.borrow().iter().find(|p| p.hwnd == hwnd).copied())
}

fn forget(hwnd: HWND) {
    PAINTS.with(|p| p.borrow_mut().retain(|p| p.hwnd != hwnd));
}

/// Removes only the record this tooltip created.
fn forget_own(hwnd: HWND, serial: u64) {
    PAINTS.with(|p| {
        p.borrow_mut()
            .retain(|p| !(p.hwnd == hwnd && p.serial == serial))
    });
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if let Some(paint) = paint_of(hwnd) {
                let _ = BitBlt(
                    dc,
                    0,
                    0,
                    paint.width,
                    paint.height,
                    Some(paint.dc),
                    0,
                    0,
                    SRCCOPY,
                );
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        },
        WM_ERASEBKGND => LRESULT(1),
        // Only `Tooltip::drop` closes the window.
        WM_CLOSE => LRESULT(0),
        WM_NCDESTROY => {
            forget(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // HTTRANSPARENT is -1: the mouse passes through to the window below.
        WM_NCHITTEST => LRESULT(-1),
        WM_TIMER if wp.0 == SHOW_TIMER => unsafe {
            let _ = KillTimer(Some(hwnd), SHOW_TIMER);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Registers the tooltip window class; a failure only means no tooltips.
pub fn init() {
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        let class = WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
    }
}

/// Word-wraps `text` to at most [`MAX_LINES`] lines no wider than `max` logical
/// pixels at `caption` size; the last line ends in an ellipsis when text is cut.
pub fn lines(fonts: &mut Fonts, text: &str, max: f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let next = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && fonts.width(&next, 12.0, 400.0) > max {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for c in word.chars() {
                line.push(c);
                if fonts.width(&line, 12.0, 400.0) > max && line.chars().count() > 1 {
                    line.pop();
                    out.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    if out.len() > MAX_LINES {
        out.truncate(MAX_LINES);
        let last = out.pop().unwrap_or_default();
        out.push(fonts.fit(&format!("{last}…"), 12.0, 400.0, max));
    }
    out
}

/// The tooltip bitmap in physical pixels. `rounded` paints the 4 px corners and the
/// 1 px `card-stroke` border (previews); the live window is a plain rectangle that
/// DWM rounds and outlines itself.
pub fn image(
    fonts: &mut Fonts,
    text: &str,
    scale: f32,
    light: bool,
    rounded: bool,
) -> Option<Pixmap> {
    let lines = lines(fonts, text, MAX_TEXT_WIDTH);
    if lines.is_empty() {
        return None;
    }
    let widest = lines
        .iter()
        .map(|l| fonts.width(l, 12.0, 400.0))
        .fold(0.0_f32, f32::max);
    let (w, h) = (widest.ceil() + 16.0, lines.len() as f32 * 16.0 + 12.0);
    let mut pm = Pixmap::new((w * scale).ceil() as u32, (h * scale).ceil() as u32)?;
    let theme = Theme::new(light, &[]);
    let base = if light { LIGHT } else { DARK };
    let (pw, ph) = (pm.width() as f32, pm.height() as f32);
    let radius = if rounded { 4.0 * scale } else { 0.0 };
    if let Some(path) = render::rounded_path(0.0, 0.0, pw, ph, radius) {
        pm.fill_path(
            &path,
            &render::paint(base, 255),
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    // The live window leaves its border to DWM (see `border_color`); previews have none.
    if rounded
        && let Some(path) =
            render::rounded_path(0.5, 0.5, pw - 1.0, ph - 1.0, (radius - 0.5).max(0.0))
    {
        pm.stroke_path(
            &path,
            &render::paint(theme.stroke, 255),
            &Stroke {
                width: 1.0,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
    for (i, line) in lines.iter().enumerate() {
        fonts.draw(
            &mut pm,
            line,
            (8.0 * scale, (6.0 + 16.0 * i as f32 + 2.0) * scale),
            12.0 * scale,
            400.0,
            theme.text,
        );
    }
    Some(pm)
}

/// DWM border colour (`0x00BBGGRR`): the `card-stroke` token composited over the tooltip fill.
pub fn border_color(light: bool) -> u32 {
    let stroke = Theme::new(light, &[]).stroke;
    let base = if light { LIGHT } else { DARK };
    let a = u32::from(stroke[3]);
    let mix = |i: usize| (u32::from(stroke[i]) * a + u32::from(base[i]) * (255 - a) + 127) / 255;
    mix(0) | (mix(1) << 8) | (mix(2) << 16)
}

/// Top-left of a tooltip of `size` centered above `target` (`gap` pixels between
/// them), below it when there is no room above, kept inside `work`.
pub fn place(target: RECT, size: (i32, i32), gap: i32, work: RECT) -> POINT {
    let x = (target.left + target.right) / 2 - size.0 / 2;
    let above = target.top - gap - size.1;
    let y = if above >= work.top {
        above
    } else {
        target.bottom + gap
    };
    POINT {
        x: x.clamp(work.left, (work.right - size.0).max(work.left)),
        y: y.clamp(work.top, (work.bottom - size.1).max(work.top)),
    }
}

/// A live window of the tooltip class created by this thread.
fn is_own_class_on_this_thread(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        let mut name = [0u16; 16];
        let len = GetClassNameW(hwnd, &mut name);
        let expected: Vec<u16> = "KotamTooltip".encode_utf16().collect();
        len > 0
            && name[..len as usize] == expected[..]
            && GetWindowThreadProcessId(hwnd, None) == GetCurrentThreadId()
    }
}

pub struct Tooltip {
    hwnd: HWND,
    serial: u64,
    _surface: Surface,
}

impl Tooltip {
    /// Creates the tooltip hidden; it becomes visible after [`DELAY_MS`] unless dropped first.
    pub fn show(
        fonts: &mut Fonts,
        text: &str,
        target: RECT,
        gap: i32,
        light: bool,
        scale: f32,
    ) -> Result<Self> {
        let pm = image(fonts, text, scale, light, false).ok_or_else(|| anyhow!("Empty tooltip"))?;
        let (w, h) = (pm.width(), pm.height());
        let mut surface = Surface::new(w, h)?;
        surface.copy(&pm);
        let work = unsafe {
            let monitor = MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                info.rcWork
            } else {
                target
            }
        };
        let at = place(target, (w as i32, h as i32), gap, work);
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TRANSPARENT,
                CLASS,
                None,
                WS_POPUP,
                at.x,
                at.y,
                w as i32,
                h as i32,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            let serial = next_serial();
            let paint = Paint {
                hwnd,
                serial,
                dc: surface.dc(),
                width: w as i32,
                height: h as i32,
            };
            PAINTS.with(|p| {
                let mut paints = p.borrow_mut();
                paints.retain(|old| old.hwnd != hwnd);
                paints.push(paint);
            });
            let corner = DWMWCP_ROUNDSMALL;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corner).cast(),
                size_of_val(&corner) as u32,
            );
            // Unsupported on older Windows 11 builds: the default border stays.
            let border = COLORREF(border_color(light));
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                std::ptr::from_ref(&border).cast(),
                size_of_val(&border) as u32,
            );
            let tip = Self {
                hwnd,
                serial,
                _surface: surface,
            };
            if SetTimer(Some(hwnd), SHOW_TIMER, DELAY_MS, None) == 0 {
                return Err(anyhow!("Tooltip timer failed"));
            }
            Ok(tip)
        }
    }
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        unsafe {
            // Another process may have destroyed the window already, and the
            // handle may belong to a newer window now: act only on our own record.
            // A forged WM_NCDESTROY can erase the record while the window lives:
            // with no record at all, a live window of our class on this thread
            // is still ours. A record with another serial is a newer tooltip.
            let own = match paint_of(self.hwnd) {
                Some(p) => p.serial == self.serial,
                None => is_own_class_on_this_thread(self.hwnd),
            };
            if own && IsWindow(Some(self.hwnd)).as_bool() {
                let _ = KillTimer(Some(self.hwnd), SHOW_TIMER);
                let _ = DestroyWindow(self.hwnd);
            }
            forget_own(self.hwnd, self.serial);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn long_text_is_limited_to_three_lines_with_ellipsis() {
        let mut fonts = Fonts::load().unwrap();
        let long = "Claude · 5 saatlik %82 (3 sa 6 dk) · Haftalık %52 (4 gün) · Ek kullanım bilinmiyor · \
                    Aylık premium %70 (24 gün) · Yeni ölçüm bekleniyor · Sınırsız kredi · \
                    Antigravity Gemini 7 günlük %12 (5 gün 2 sa) · Sıfırlanma 25 Ara 10:00";
        let out = lines(&mut fonts, long, MAX_TEXT_WIDTH);
        assert_eq!(out.len(), MAX_LINES);
        assert!(out.last().unwrap().ends_with('…'));
        for line in &out {
            assert!(
                fonts.width(line, 12.0, 400.0) <= MAX_TEXT_WIDTH + 0.5,
                "{line}"
            );
        }
        // Short text stays on one untouched line; explicit newlines are kept.
        assert_eq!(
            lines(&mut fonts, "Claude · %82", MAX_TEXT_WIDTH),
            ["Claude · %82"]
        );
        assert_eq!(
            lines(&mut fonts, "a\nb\nc\nd\ne", MAX_TEXT_WIDTH).len(),
            MAX_LINES
        );
        // One enormous word is broken, never overflows.
        let word = "x".repeat(400);
        assert!(lines(&mut fonts, &word, MAX_TEXT_WIDTH).len() <= MAX_LINES);
        assert!(lines(&mut fonts, "", MAX_TEXT_WIDTH).is_empty());
    }

    #[test]
    fn tooltip_image_is_opaque_and_uses_tooltip_colors() {
        let mut fonts = Fonts::load().unwrap();
        for (light, base) in [(false, DARK), (true, LIGHT)] {
            let pm = image(&mut fonts, "Claude · %82", 1.0, light, false).unwrap();
            assert!(pm.data().chunks(4).all(|p| p[3] == 255));
            // Inside the 1 px stroke, away from the text.
            let i = ((2 * pm.width() + 2) * 4) as usize;
            assert_eq!(&pm.data()[i..i + 3], &base[..3]);
            assert_eq!(pm.height(), 28);
            let two = image(&mut fonts, "a\nb", 1.0, light, false).unwrap();
            assert_eq!(two.height(), 44);
            let big = image(&mut fonts, "Claude · %82", 1.5, light, false).unwrap();
            assert_eq!(big.height(), 42);
        }
        assert!(image(&mut fonts, "", 1.0, false, false).is_none());
    }

    #[test]
    fn border_color_is_the_stroke_token_over_the_fill() {
        // Dark: black at 26/255 over #2C2C2C; light: black at 15/255 over #F9F9F9.
        let channel = |c: u32, shift: u32| (c >> shift) & 0xff;
        for (light, expected) in [(false, 40), (true, 234)] {
            let c = border_color(light);
            assert_eq!(c >> 24, 0);
            for shift in [0, 8, 16] {
                assert_eq!(channel(c, shift), expected);
            }
        }
    }

    #[test]
    fn live_tooltip_has_no_own_border_but_previews_do() {
        let mut fonts = Fonts::load().unwrap();
        let px = |pm: &Pixmap, x: u32, y: u32| {
            let i = ((y * pm.width() + x) * 4) as usize;
            pm.data()[i..i + 3].to_vec()
        };
        let live = image(&mut fonts, "Claude · %82", 1.0, false, false).unwrap();
        let preview = image(&mut fonts, "Claude · %82", 1.0, false, true).unwrap();
        assert_eq!(px(&live, 20, 0), DARK[..3]);
        assert_ne!(px(&preview, 20, 0), DARK[..3]);
    }

    #[test]
    fn tooltip_sits_above_target_or_flips_below() {
        let work = rect(0, 0, 1920, 1040);
        let widget = rect(1500, 1040, 1700, 1080);
        // Centered above, 8 px from the taskbar edge.
        let p = place(widget, (100, 28), 8, work);
        assert_eq!((p.x, p.y), (1550, 1040 - 8 - 28));
        // Taskbar at the top: no room above, so below the bar.
        let top = rect(1500, 0, 1700, 40);
        let p = place(top, (100, 28), 8, rect(0, 40, 1920, 1080));
        assert_eq!(p.y, 48);
        // Clamped to the work area.
        let edge = rect(1880, 1040, 1920, 1080);
        assert_eq!(place(edge, (100, 28), 8, work).x, 1820);
    }
}
