use anyhow::{Result, anyhow};
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, POINT,
        },
        Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Registry::*,
            Threading::CreateMutexW,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI},
            Shell::ShellExecuteW,
            WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON, SW_SHOWNORMAL},
        },
    },
    core::{PCWSTR, w},
};
pub fn single_instance() -> Result<bool> {
    unsafe {
        let h = CreateMutexW(None, false, w!("Local\\Kotam-tek-ornek"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            Ok(false)
        } else {
            Ok(true)
        }
    }
}
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Kotam");
struct Key(HKEY);
impl Key {
    fn open(access: REG_SAM_FLAGS) -> Result<Self> {
        let mut key = HKEY::default();
        unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, access, &mut key).ok()?;
        }
        Ok(Self(key))
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}
pub fn autostart_enabled() -> bool {
    let Ok(key) = Key::open(KEY_READ) else {
        return false;
    };
    let mut size = 0;
    let mut kind = REG_VALUE_TYPE::default();
    unsafe {
        if RegQueryValueExW(key.0, NAME, None, Some(&mut kind), None, Some(&mut size)).is_err()
            || kind != REG_SZ
            || size > 65536
            || size % 2 != 0
        {
            return false;
        }
        let mut bytes = vec![0u8; size as usize];
        if RegQueryValueExW(
            key.0,
            NAME,
            None,
            Some(&mut kind),
            Some(bytes.as_mut_ptr()),
            Some(&mut size),
        )
        .is_err()
            || kind != REG_SZ
        {
            return false;
        }
        let stored: Vec<u16> = bytes[..size as usize]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        configure_run(true, &exe, |expected| {
            if stored == expected.unwrap_or_default() {
                Ok(())
            } else {
                Err(anyhow!("Different executable path"))
            }
        })
        .is_ok()
    }
}
fn configure_run(
    on: bool,
    exe: &Path,
    write: impl FnOnce(Option<&[u16]>) -> Result<()>,
) -> Result<()> {
    if on {
        let mut value = vec![b'"' as u16];
        value.extend(exe.as_os_str().encode_wide());
        value.extend([b'"' as u16, 0]);
        write(Some(&value))
    } else {
        write(None)
    }
}
pub fn set_autostart(on: bool) -> Result<()> {
    configure_run(on, &std::env::current_exe()?, |value| {
        let key = Key::open(KEY_SET_VALUE)?;
        unsafe {
            let status = if let Some(value) = value {
                let bytes =
                    std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), value.len() * 2);
                RegSetValueExW(key.0, NAME, None, REG_SZ, Some(bytes))
            } else {
                RegDeleteValueW(key.0, NAME)
            };
            if status.is_ok() || (value.is_none() && status == ERROR_FILE_NOT_FOUND) {
                Ok(())
            } else {
                Err(anyhow!("Windows başlangıç kaydı değiştirilemedi"))
            }
        }
    })
}
pub fn open_path(path: &Path) {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
        if initialized {
            CoUninitialize();
        }
    }
}
pub fn icon_size(point: Option<POINT>) -> u32 {
    unsafe {
        let base = GetSystemMetrics(SM_CXSMICON);
        let mut dpi = 96;
        let mut dy = 96;
        let px = if let Some(point) = point {
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy).is_ok() {
                GetSystemMetricsForDpi(SM_CXSMICON, dpi)
            } else {
                base
            }
        } else {
            base
        };
        px.clamp(16, 64) as u32
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn run_key_fake() {
        configure_run(true, Path::new(r"C:\Program Files\Kotam\kotam.exe"), |v| {
            let s = v.unwrap();
            assert_eq!(*s.last().unwrap(), 0);
            assert_eq!(
                String::from_utf16(&s[..s.len() - 1]).unwrap(),
                r#""C:\Program Files\Kotam\kotam.exe""#
            );
            Ok(())
        })
        .unwrap();
        configure_run(false, Path::new("unused"), |v| {
            assert!(v.is_none());
            Ok(())
        })
        .unwrap();
    }
}
