use crate::{Event, Events};
use std::{thread, time::Duration};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{Interface, w},
};

#[derive(Default)]
pub struct State {
    pub light: bool,
    edge: Option<(isize, RECT, i32)>,
}

pub struct Update {
    parent: isize,
    bar: RECT,
    right: Option<i32>,
    light: bool,
}

impl State {
    pub fn clear_edge(&mut self) {
        self.edge = None;
    }
    pub fn update(&mut self, u: Update) -> bool {
        let previous = (self.light, self.edge);
        self.light = u.light;
        if let Some(right) = u.right {
            self.edge = Some((u.parent, u.bar, right));
        } else if self
            .edge
            .is_some_and(|(parent, bar, _)| parent != u.parent || bar != u.bar)
        {
            self.edge = None;
        }
        previous != (self.light, self.edge)
    }
    pub fn limit(&self, parent: HWND, bar: RECT, scale: f32) -> i32 {
        let right = self
            .edge
            .filter(|(h, r, _)| *h == parent.0 as isize && *r == bar)
            .map(|(_, _, right)| right);
        left_limit(right, unsafe { GetSystemMetrics(SM_CXSCREEN) } / 2, scale)
    }
}

fn left_limit(right: Option<i32>, screen_middle: i32, scale: f32) -> i32 {
    right.map_or(screen_middle + (160.0 * scale).round() as i32, |right| {
        right + (12.0 * scale).round() as i32
    })
}

// UI Automation performs cross-process COM calls. Run it in its own MTA,
// isolated even from the storage worker. A stalled call never queues more probes.
unsafe fn automation() -> windows::core::Result<IUIAutomation> {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        let timeouts: IUIAutomation2 = automation.cast()?;
        timeouts.SetConnectionTimeout(1000)?;
        timeouts.SetTransactionTimeout(1000)?;
        Ok(automation)
    }
}

fn button_right(
    automation: &IUIAutomation,
    hwnd: HWND,
    bar: RECT,
) -> windows::core::Result<Option<i32>> {
    unsafe {
        let root = automation.ElementFromHandle(hwnd)?;
        let class =
            |name: &str| automation.CreatePropertyCondition(UIA_ClassNamePropertyId, &name.into());
        let id = |name: &str| {
            automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &name.into())
        };
        let mut condition = class("Taskbar.TaskListButtonAutomationPeer")?;
        for name in [
            "Taskbar.StartButtonAutomationPeer",
            "Taskbar.SearchButtonAutomationPeer",
            "Taskbar.SearchBoxAutomationPeer",
            "Taskbar.TaskViewButtonAutomationPeer",
            "StartButton",
            "SearchButton",
            "Start",
            "Search",
            "Taskbar.SearchBoxButtonAutomationPeer",
        ] {
            condition = automation.CreateOrCondition(&condition, &class(name)?)?;
        }
        for name in ["StartButton", "SearchButton", "SearchBox", "TaskViewButton"] {
            condition = automation.CreateOrCondition(&condition, &id(name)?)?;
        }
        let cache = automation.CreateCacheRequest()?;
        cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
        cache.AddProperty(UIA_IsOffscreenPropertyId)?;
        let matches = root.FindAllBuildCache(TreeScope_Descendants, &condition, &cache)?;
        let count = matches.Length()?;
        if count > 1024 {
            return Ok(None);
        }
        let mut right = None;
        for index in 0..count {
            let element = matches.GetElement(index)?;
            if element.CachedIsOffscreen()?.as_bool() {
                continue;
            }
            let rect = element.CachedBoundingRectangle()?;
            if rect.right > rect.left
                && rect.bottom > rect.top
                && rect.top < bar.bottom
                && rect.bottom > bar.top
                && rect.left >= bar.left
                && rect.right <= bar.right
            {
                right = Some(right.map_or(rect.right, |old: i32| old.max(rect.right)));
            }
        }
        Ok(right)
    }
}

pub fn start(events: Events) {
    let mut previous = crate::theme::current();
    thread::spawn(move || unsafe {
        let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let automation = initialized.then(|| automation().ok()).flatten();
        loop {
            crate::theme::refresh();
            let appearance = crate::theme::current();
            if appearance != previous {
                previous = appearance;
                if !events.send(Event::Shell(crate::widget::THEME, 0)) {
                    break;
                }
            }
            let light = appearance.taskbar.light;
            let parent = FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or_default();
            let mut bar = RECT::default();
            let right = if !parent.is_invalid()
                && GetWindowRect(parent, &mut bar).is_ok()
                && bar.bottom > bar.top
            {
                automation
                    .as_ref()
                    .and_then(|a| button_right(a, parent, bar).ok().flatten())
            } else {
                None
            };
            if !events.send(Event::Taskbar(Update {
                parent: parent.0 as isize,
                bar,
                right,
                light,
            })) {
                break;
            }
            thread::sleep(Duration::from_secs(3));
        }
        drop(automation);
        if initialized {
            CoUninitialize();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_edge_replaces_center_fallback() {
        assert_eq!(left_limit(None, 960, 1.5), 1200);
        assert_eq!(left_limit(Some(420), 960, 1.5), 438);
        assert_eq!(left_limit(Some(1510), 960, 1.0), 1522);
    }

    #[test]
    fn failed_measurement_retains_only_matching_taskbar_edge() {
        let mut state = State::default();
        let bar = RECT {
            left: 0,
            top: 1032,
            right: 1920,
            bottom: 1080,
        };
        assert!(state.update(Update {
            parent: 1,
            bar,
            right: Some(420),
            light: false
        }));
        assert!(!state.update(Update {
            parent: 1,
            bar,
            right: None,
            light: false
        }));
        assert_eq!(state.edge, Some((1, bar, 420)));
        assert!(state.update(Update {
            parent: 2,
            bar,
            right: None,
            light: false
        }));
        assert!(state.edge.is_none());
    }
}
