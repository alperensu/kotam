use std::cell::Cell;
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::FreeLibrary,
        System::{
            LibraryLoader::*,
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Registry::*,
            SystemInformation::OSVERSIONINFOW,
        },
    },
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

/// Shared remaining-quota thresholds: caution below 20 %, critical below 10 %.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Normal,
    Caution,
    Critical,
    Unknown,
}
impl Level {
    pub fn of(left: Option<f64>) -> Self {
        match left {
            Some(v) if !v.is_finite() => Self::Unknown,
            Some(v) if v >= 20.0 => Self::Normal,
            Some(v) if v >= 10.0 => Self::Caution,
            Some(_) => Self::Critical,
            None => Self::Unknown,
        }
    }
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

    /// Fill colour for a remaining percentage; `normal` is used while plenty is left.
    pub fn status_on(self, left: Option<f64>, normal: Rgba) -> Rgba {
        match Level::of(left) {
            Level::Normal => normal,
            Level::Caution => self.caution,
            Level::Critical => self.critical,
            Level::Unknown => self.unknown,
        }
    }

    pub fn status(self, left: Option<f64>) -> Rgba {
        self.status_on(left, self.accent)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub apps: Theme,
    pub taskbar: Theme,
    pub transparency: bool,
    pub battery_saver: bool,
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
    let mut bytes = [0u8; 64];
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
        bytes.get(..size as usize).unwrap_or(&[])
    } else {
        &[]
    };
    let mut power = SYSTEM_POWER_STATUS::default();
    let battery_saver =
        unsafe { GetSystemPowerStatus(&mut power).is_ok() } && power.SystemStatusFlag != 0;
    Appearance {
        apps: Theme::new(dword(w!("AppsUseLightTheme")).unwrap_or(0) != 0, palette),
        taskbar: Theme::new(system_light(), palette),
        transparency: dword(w!("EnableTransparency")).unwrap_or(1) != 0,
        battery_saver,
    }
}

thread_local! {
    static APPEARANCE: Cell<Appearance> = Cell::new(read());
}

pub fn current() -> Appearance {
    APPEARANCE.with(Cell::get)
}

fn update_appearance(cached: &Cell<Appearance>, appearance: Appearance) -> bool {
    cached.replace(appearance) != appearance
}

pub fn refresh() -> bool {
    let appearance = read();
    APPEARANCE.with(|cached| update_appearance(cached, appearance))
}

fn supports_menu_theme(build: u32) -> bool {
    build >= 18362
}

pub fn menu_theme() {
    // The ordinal 135 signature changed in Windows 10 version 1903.
    unsafe {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        if RtlGetVersion(&mut version).is_err() || !supports_menu_theme(version.dwBuildNumber) {
            return;
        }
        if let Ok(module) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) {
            if let Some(proc) = GetProcAddress(module, PCSTR(135usize as *const u8)) {
                let preferred: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(proc);
                preferred(1);
            }
            if let Some(proc) = GetProcAddress(module, PCSTR(136usize as *const u8)) {
                let flush: unsafe extern "system" fn() = std::mem::transmute(proc);
                flush();
            }
            let _ = FreeLibrary(module);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_values_are_unknown() {
        assert_eq!(Level::of(Some(f64::NAN)), Level::Unknown);
        assert_eq!(Level::of(Some(f64::INFINITY)), Level::Unknown);
        assert_eq!(Level::of(Some(f64::NEG_INFINITY)), Level::Unknown);
        assert_eq!(Level::of(Some(0.0)), Level::Critical);
    }
    #[test]
    fn theme_tokens_and_thresholds() {
        let dark = Theme::new(false, &[]);
        let light = Theme::new(true, &[]);
        assert_eq!(dark.base, [32, 32, 32, 255]);
        assert_eq!(light.base, [243, 243, 243, 255]);
        assert_eq!(dark.status(Some(50.0)), dark.accent);
        assert_eq!(dark.status(Some(20.0)), dark.accent);
        assert_eq!(light.status(Some(19.9)), light.caution);
        assert_eq!(light.status(Some(10.0)), light.caution);
        assert_eq!(dark.status(Some(9.9)), dark.critical);
        assert_eq!(dark.status_on(Some(80.0), dark.text), dark.text);
        assert_eq!(Level::of(Some(0.0)), Level::Critical);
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

    #[test]
    fn ordinal_menu_theme_requires_1903_or_newer() {
        assert!(!supports_menu_theme(17763));
        assert!(!supports_menu_theme(18361));
        assert!(supports_menu_theme(18362));
        assert!(supports_menu_theme(26100));
    }

    #[test]
    fn appearance_updates_only_when_visual_settings_change() {
        let original = Appearance {
            apps: Theme::new(false, &[]),
            taskbar: Theme::new(false, &[]),
            transparency: true,
            battery_saver: false,
        };
        let cached = Cell::new(original);
        assert!(!update_appearance(&cached, original));
        for changed in [
            Appearance {
                apps: Theme::new(true, &[]),
                ..original
            },
            Appearance {
                taskbar: Theme::new(true, &[]),
                ..original
            },
            Appearance {
                transparency: false,
                ..original
            },
            Appearance {
                battery_saver: true,
                ..original
            },
            Appearance {
                apps: Theme::new(false, &[123; 32]),
                ..original
            },
        ] {
            assert!(update_appearance(&cached, changed));
            assert!(!update_appearance(&cached, changed));
            assert!(update_appearance(&cached, original));
        }
    }
}
