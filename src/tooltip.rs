use anyhow::{Result, anyhow};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::{PWSTR, w},
};

pub fn init() {
    unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_WIN95_CLASSES,
        });
    }
}

pub struct Tooltip {
    hwnd: HWND,
    // Keep the UTF-16 buffer alive while the control references it.
    _text: Vec<u16>,
}

impl Tooltip {
    pub fn show(owner: HWND, text: &str, point: POINT, light: bool, scale: f32) -> Result<Self> {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                TOOLTIPS_CLASS,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            let mut tip = Self {
                hwnd,
                _text: text.encode_utf16().chain(Some(0)).collect(),
            };
            let _ = SetWindowTheme(
                hwnd,
                if light {
                    w!("Explorer")
                } else {
                    w!("DarkMode_Explorer")
                },
                None,
            );
            let tool = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_TRACK | TTF_ABSOLUTE | TTF_TRANSPARENT,
                hwnd: owner,
                uId: 1,
                lpszText: PWSTR(tip._text.as_mut_ptr()),
                ..Default::default()
            };
            let info = LPARAM(&tool as *const _ as isize);
            if SendMessageW(hwnd, TTM_ADDTOOLW, None, Some(info)).0 == 0 {
                return Err(anyhow!("Tooltip registration failed"));
            }
            SendMessageW(
                hwnd,
                TTM_SETMAXTIPWIDTH,
                None,
                Some(LPARAM((320.0 * scale) as isize)),
            );
            // Ask the system for the tooltip dimensions so it sits above the source.
            let size = SendMessageW(hwnd, TTM_GETBUBBLESIZE, None, Some(info)).0;
            let mut p = POINT {
                x: point.x - (size as u16 as i32) / 2,
                y: point.y - ((size >> 16) as u16 as i32) - (4.0 * scale) as i32,
            };
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut monitor_info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
                let work = monitor_info.rcWork;
                let width = size as u16 as i32;
                let height = (size >> 16) as u16 as i32;
                p.x = p.x.clamp(work.left, (work.right - width).max(work.left));
                p.y = p.y.clamp(work.top, (work.bottom - height).max(work.top));
            }
            let coords = LPARAM((p.x as u16 as u32 | ((p.y as u16 as u32) << 16)) as isize);
            SendMessageW(hwnd, TTM_TRACKPOSITION, None, Some(coords));
            SendMessageW(hwnd, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(info));
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            Ok(tip)
        }
    }
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
