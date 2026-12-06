//! WM_ACTIVATE does not reliably identify the previous window across input queues.
//! Watch foreground changes on the UI thread, even while Snepit is hidden.
use super::{Cell, HWND, Rc, Target};
use std::{cell::RefCell, ptr::null_mut, rc::Weak};
use windows_sys::Win32::UI::{Accessibility::*, WindowsAndMessaging::*};

// An out-of-context WinEvent hook has no userdata. Windows delivers its callbacks
// on the installing thread, which owns the single Snepit viewport and its pump.
thread_local! { static TRACKER: RefCell<Weak<Foreground>> = const { RefCell::new(Weak::new()) }; }

#[derive(Default)]
pub(super) struct Foreground {
    hook: Cell<HWINEVENTHOOK>,
    previous: Cell<Option<Target>>,
}

impl Foreground {
    pub fn install() -> Rc<Self> {
        let tracker = Rc::new(Self::default());
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        tracker.hook.set(hook);
        TRACKER.with(|slot| slot.replace(Rc::downgrade(&tracker)));
        tracker.observe(unsafe { GetForegroundWindow() });
        tracker
    }

    pub fn previous(&self) -> Option<Target> {
        self.previous.get()
    }

    pub fn observe(&self, hwnd: HWND) {
        if let Some(target) = Target::external(hwnd)
            && !shell_surface(hwnd)
        {
            self.previous.set(Some(target));
        }
    }
}

impl Drop for Foreground {
    fn drop(&mut self) {
        if !self.hook.get().is_null() {
            unsafe {
                UnhookWinEvent(self.hook.get());
            }
        }
    }
}

unsafe extern "system" fn changed(
    hook: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let tracker = TRACKER.with(|slot| slot.borrow().upgrade());
    if let Some(tracker) = tracker
        && tracker.hook.get() == hook
    {
        // Use the event's HWND: GetForegroundWindow() may already be Snepit.
        tracker.observe(hwnd);
    }
}

fn shell_surface(hwnd: HWND) -> bool {
    // Taskbar/tray clicks and Alt+Tab can briefly activate shell UI. Do not
    // discard Explorer folder windows: those are legitimate destinations.
    if hwnd == unsafe { GetShellWindow() } || hwnd == unsafe { GetDesktopWindow() } {
        return true;
    }
    let mut buf = [0; 128];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    matches!(
        String::from_utf16_lossy(&buf[..n as usize]).as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "MultitaskingViewFrame"
            | "TaskSwitcherWnd"
    )
}
