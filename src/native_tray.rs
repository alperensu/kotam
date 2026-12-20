//! Shell registrations with the actual NIM_ADD result exposed to the caller.
use anyhow::Result;
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{GUID, PCWSTR},
};

pub const CALLBACK: u32 = WM_APP + 4;
#[derive(Debug)]
pub struct AddFailed;
impl std::fmt::Display for AddFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NIM_ADD failed")
    }
}
impl std::error::Error for AddFailed {}
pub struct Tray {
    data: NOTIFYICONDATAW,
    size: u32,
    logo: bool,
    rgba: Vec<u8>,
    /// The last icon rectangle the shell reported (`rect` refreshes it).
    last_rect: std::cell::Cell<Option<RECT>>,
}
impl Tray {
    fn image(size: u32, rgba: &[u8], logo: bool) -> Result<HICON> {
        anyhow::ensure!(
            (1..=64).contains(&size) && rgba.len() == size as usize * size as usize * 4,
            "Invalid tray image dimensions"
        );
        unsafe {
            if logo {
                let handle = LoadImageW(
                    Some(GetModuleHandleW(None)?.into()),
                    PCWSTR(std::ptr::without_provenance(1)),
                    IMAGE_ICON,
                    size as i32,
                    size as i32,
                    LR_DEFAULTCOLOR,
                )?;
                return Ok(HICON(handle.0));
            }
            let mut bgra = rgba.to_vec();
            for pixel in bgra.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            let mask = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
            Ok(CreateIcon(
                None,
                size as i32,
                size as i32,
                1,
                32,
                mask.as_ptr(),
                bgra.as_ptr(),
            )?)
        }
    }
    fn tip(data: &mut NOTIFYICONDATAW, tip: &str) {
        data.szTip = [0; 128];
        for (dst, src) in data
            .szTip
            .iter_mut()
            .zip(crate::model::truncate_utf16(tip, 127).encode_utf16())
        {
            *dst = src;
        }
    }
    pub fn new(
        hwnd: HWND,
        id: u32,
        guid: Option<u128>,
        size: u32,
        rgba: &[u8],
        logo: bool,
        tip: &str,
    ) -> Result<Self> {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: id,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: Self::image(size, rgba, logo)?,
            ..Default::default()
        };
        if let Some(guid) = guid {
            data.uFlags |= NIF_GUID;
            data.guidItem = GUID::from_u128(guid);
        }
        Self::tip(&mut data, tip);
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() } {
            unsafe {
                let _ = DestroyIcon(data.hIcon);
            }
            return Err(AddFailed.into());
        }
        Ok(Self {
            data,
            size,
            logo,
            rgba: if logo { Vec::new() } else { rgba.to_vec() },
            last_rect: std::cell::Cell::new(None),
        })
    }
    /// The rectangle from the last `rect` call, without asking the shell again.
    pub fn cached_rect(&self) -> Option<RECT> {
        self.last_rect.get()
    }
    pub fn rect(&self) -> Option<RECT> {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.data.hWnd,
            uID: self.data.uID,
            guidItem: self.data.guidItem,
        };
        let rect = unsafe { Shell_NotifyIconGetRect(&id).ok() };
        if rect.is_some() {
            self.last_rect.set(rect);
        }
        rect
    }
    pub fn update(
        &mut self,
        size: u32,
        rgba: &[u8],
        logo: bool,
        tip: &str,
        present: bool,
    ) -> Result<()> {
        let changed = self.size != size || self.logo != logo || (!logo && self.rgba != rgba);
        let mut data = self.data;
        Self::tip(&mut data, tip);
        // The rectangle query also checks whether Explorer still knows the icon.
        // If it fails, retain the recovery attempt even with unchanged content.
        if present && !changed && data.szTip == self.data.szTip {
            return Ok(());
        }
        if changed {
            data.hIcon = Self::image(size, rgba, logo)?;
        }
        unsafe {
            if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
                if changed {
                    let _ = DestroyIcon(data.hIcon);
                }
                return Err(anyhow::anyhow!("NIM_MODIFY failed"));
            }
            if changed {
                let _ = DestroyIcon(self.data.hIcon);
                self.size = size;
                self.logo = logo;
                self.rgba.clear();
                if !logo {
                    self.rgba.extend_from_slice(rgba);
                }
            }
        }
        self.data = data;
        Ok(())
    }
    pub fn balloon(&self, message: &str) -> bool {
        let mut data = self.data;
        data.uFlags = NIF_INFO | (data.uFlags & NIF_GUID);
        data.dwInfoFlags = NIIF_INFO;
        for (dst, src) in data.szInfoTitle.iter_mut().zip("Kotam".encode_utf16()) {
            *dst = src;
        }
        for (dst, src) in data
            .szInfo
            .iter_mut()
            .zip(crate::model::truncate_utf16(message, 255).encode_utf16())
        {
            *dst = src;
        }
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.data.hIcon);
        }
    }
}
