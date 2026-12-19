use std::cell::Cell;
use windows::{
    Win32::System::{LibraryLoader::*, Registry::*},
    core::{PCSTR, PCWSTR, w},
};

pub type Rgba = [u8; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub light: bool,
    pub base: Rgba,
    pub card: Rgba,
    pub stroke: Rgba,
    pub footer: Rgba,
    pub text: Rgba,
    pub secondary: Rgba,
    pub tertiary: Rgba,
    pub hover: Rgba,
    pub accent: Rgba,
    pub success: Rgba,
    pub caution: Rgba,
    pub critical: Rgba,
    pub unknown: Rgba,
}

pub fn accent_from_palette(bytes: &[u8], light: bool) -> Option<Rgba> {
    // AccentPalette stores Light3, Light2, Light1, Accent, Dark1, Dark2,
    // Dark3 as consecutive four-byte RGB entries.
    let offset = if light { 16 } else { 4 };
    let rgb = bytes.get(offset..offset + 4)?;
    Some([rgb[0], rgb[1], rgb[2], 255])
}

impl Theme {
    pub fn new(light: bool, palette: &[u8]) -> Self {
        if light {
            Self {
                light,
                base: [243, 243, 243, 255],
                card: [255, 255, 255, 179],
                stroke: [0, 0, 0, 15],
                footer: [238, 238, 238, 255],
                text: [0, 0, 0, 228],
                secondary: [0, 0, 0, 158],
                tertiary: [0, 0, 0, 114],
                hover: [0, 0, 0, 10],
                accent: accent_from_palette(palette, light).unwrap_or([0, 95, 184, 255]),
                success: [15, 123, 15, 255],
                caution: [157, 93, 0, 255],
                critical: [196, 43, 28, 255],
                unknown: [0, 0, 0, 55],
            }
        } else {
            Self {
                light,
                base: [32, 32, 32, 255],
                card: [255, 255, 255, 13],
                stroke: [0, 0, 0, 26],
                footer: [28, 28, 28, 255],
                text: [255, 255, 255, 255],
                secondary: [255, 255, 255, 200],
                tertiary: [255, 255, 255, 139],
                hover: [255, 255, 255, 15],
                accent: accent_from_palette(palette, light).unwrap_or([153, 235, 255, 255]),
                success: [108, 203, 95, 255],
                caution: [252, 225, 0, 255],
                critical: [255, 153, 164, 255],
                unknown: [255, 255, 255, 93],
            }
        }
    }

    pub fn status(self, left: Option<f64>) -> Rgba {
        match left {
            Some(v) if v >= 50.0 => self.accent,
            Some(v) if v >= 20.0 => self.caution,
            Some(_) => self.critical,
            None => self.unknown,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Appearance {
    pub apps: Theme,
    pub taskbar: Theme,
    pub transparency: bool,
}

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
fn dword(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    Some(value)
}

pub fn system_light() -> bool {
    dword(w!("SystemUsesLightTheme")).unwrap_or(0) != 0
}

fn read() -> Appearance {
    let mut bytes = [0u8; 32];
    let mut size = bytes.len() as u32;
    let palette = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .is_ok()
    };
    let palette = if palette {
        &bytes[..size as usize]
    } else {
        &[]
    };
    Appearance {
        apps: Theme::new(dword(w!("AppsUseLightTheme")).unwrap_or(0) != 0, palette),
        taskbar: Theme::new(system_light(), palette),
        transparency: dword(w!("EnableTransparency")).unwrap_or(1) != 0,
    }
}

thread_local! {
    static APPEARANCE: Cell<Appearance> = Cell::new(read());
}

pub fn current() -> Appearance {
    APPEARANCE.with(Cell::get)
}

pub fn refresh() -> Appearance {
    let appearance = read();
    APPEARANCE.with(|cached| cached.set(appearance));
    appearance
}

pub fn menu_theme() {
    // uxtheme is a system dependency of the standard tooltip control.
    // The optional ordinal APIs are available on recent Windows builds.
    unsafe {
        if let Ok(module) = GetModuleHandleW(w!("uxtheme.dll")) {
            if let Some(proc) = GetProcAddress(module, PCSTR(135usize as *const u8)) {
                let preferred: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(proc);
                preferred(1);
            }
            if let Some(proc) = GetProcAddress(module, PCSTR(136usize as *const u8)) {
                let flush: unsafe extern "system" fn() = std::mem::transmute(proc);
                flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_tokens_and_thresholds() {
        let dark = Theme::new(false, &[]);
        let light = Theme::new(true, &[]);
        assert_eq!(dark.base, [32, 32, 32, 255]);
        assert_eq!(light.base, [243, 243, 243, 255]);
        assert_eq!(dark.status(Some(50.0)), dark.accent);
        assert_eq!(light.status(Some(20.0)), light.caution);
        assert_eq!(dark.status(Some(19.9)), dark.critical);
        assert_eq!(light.status(None), light.unknown);
        assert_eq!(dark.accent, [153, 235, 255, 255]);
        assert_eq!(light.accent, [0, 95, 184, 255]);
    }

    #[test]
    fn palette_rgb_entries() {
        let bytes: Vec<u8> = (0..32).collect();
        assert_eq!(accent_from_palette(&bytes, false), Some([4, 5, 6, 255]));
        assert_eq!(accent_from_palette(&bytes, true), Some([16, 17, 18, 255]));
        assert_eq!(accent_from_palette(&bytes[..19], true), None);
    }
}
