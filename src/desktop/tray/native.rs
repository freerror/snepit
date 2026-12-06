//! Windows delivers tray clicks and global hotkeys even when the eframe window is hidden.
use eframe::egui;
use std::{cell::Cell, rc::Rc};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                GetKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
                RegisterHotKey, UnregisterHotKey, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU,
                VK_RETURN, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB,
            },
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;

mod foreground;
mod typing_timer;
use super::{Shortcut, typing::Target};
const CALLBACK: u32 = WM_APP + 41;
const SUBCLASS: usize = 0x534E;
const HOTKEY: i32 = 0x534E;

pub(super) struct Window {
    hwnd: HWND,
    ctx: egui::Context,
    explorer_restart: u32,
    icon: Cell<bool>,
    pub search: Cell<bool>,
    pub recording: Cell<bool>,
    pub captured: Cell<Option<(u32, u32)>>,
    binding: Cell<Option<i32>>,
    foreground: Rc<foreground::Foreground>,
    typist: typing_timer::Typist,
}

impl Window {
    /// Called on the eframe UI thread, which owns `hwnd` and runs the subclass.
    pub fn install(hwnd: HWND, ctx: egui::Context) -> anyhow::Result<Rc<Self>> {
        let state = Rc::new(Self {
            hwnd,
            ctx,
            explorer_restart: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            icon: false.into(),
            search: false.into(),
            recording: false.into(),
            captured: None.into(),
            binding: None.into(),
            foreground: foreground::Foreground::install(),
            typist: Default::default(),
        });
        // The subclass owns one strong reference until WM_NCDESTROY. No Rust borrow
        // is held across calls which may synchronously reenter the window procedure.
        let data = Rc::into_raw(state.clone());
        if unsafe { SetWindowSubclass(hwnd, Some(dispatch), SUBCLASS, data as usize) } == 0 {
            unsafe {
                drop(Rc::from_raw(data));
            }
            anyhow::bail!("Could not install the Windows tray handler");
        }
        state.add_icon();
        Ok(state)
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn add_icon(&self) {
        let mut data = self.icon_data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        // Resource 1 is the blue circle embedded in the executable. Test binaries
        // need not carry it. LoadIconW returns a shared icon in either case.
        unsafe {
            data.hIcon = LoadIconW(
                GetModuleHandleW(std::ptr::null()),
                std::ptr::without_provenance(1),
            );
            if data.hIcon.is_null() {
                data.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
            }
        }
        // NOTIFYICONDATAW is packed on 32-bit Windows; avoid borrowing its fields.
        let mut tip = [0; 128];
        for (dest, ch) in tip.iter_mut().zip("Snepit — show window".encode_utf16()) {
            *dest = ch;
        }
        data.szTip = tip;
        self.icon
            .set(unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0);
    }

    pub fn typing_notice(&self) -> Option<String> {
        self.typist.notice.take()
    }

    pub fn has_icon(&self) -> bool {
        self.icon.get()
    }

    fn show(&self) {
        self.stop_typing("Typing cancelled.".into());
        self.foreground.observe(unsafe { GetForegroundWindow() });
        self.search.set(true);
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            } else if IsWindowVisible(self.hwnd) == 0 {
                ShowWindow(self.hwnd, SW_SHOW);
            }
            SetForegroundWindow(self.hwnd);
        }
        self.ctx.request_repaint();
    }

    /// Register the new binding before letting go of the old one. If either
    /// registration or persistence fails, the previous binding stays usable.
    pub fn bind(
        &self,
        shortcut: Shortcut,
        persist: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let previous = self.binding.get();
        let id = if previous == Some(HOTKEY) {
            HOTKEY + 1
        } else {
            HOTKEY
        };
        let next = shortcut
            .keys()
            .map(|(mods, key)| (mods | MOD_NOREPEAT, key));
        if let Some((mods, key)) = next
            && unsafe { RegisterHotKey(self.hwnd, id, mods, key) } == 0
        {
            anyhow::bail!(
                "Cannot register {shortcut} ({}). Choose another shortcut.",
                std::io::Error::last_os_error()
            );
        }
        if let Err(error) = persist() {
            if next.is_some() {
                unsafe {
                    UnregisterHotKey(self.hwnd, id);
                }
            }
            return Err(error);
        }
        if let Some(old) = previous {
            unsafe {
                UnregisterHotKey(self.hwnd, old);
            }
        }
        self.binding.set(next.map(|_| id));
        Ok(())
    }
}

fn modifiers() -> u32 {
    [
        (VK_CONTROL, MOD_CONTROL),
        (VK_MENU, MOD_ALT),
        (VK_SHIFT, MOD_SHIFT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ]
    .into_iter()
    .filter(|(vk, _)| unsafe { GetKeyState(i32::from(*vk)) } < 0)
    .fold(0, |mods, (_, flag)| mods | flag)
}

unsafe extern "system" fn dispatch(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // Keep the state alive even if a nested window message destroys the window.
    let ptr = data as *const Window;
    let state = unsafe {
        Rc::increment_strong_count(ptr);
        Rc::from_raw(ptr)
    };
    match msg {
        // Only observe key presses delivered to this window while its recorder is open.
        // The existing registered chord arrives as WM_HOTKEY, not ordinary key input.
        WM_HOTKEY if state.binding.get() == Some(wp as i32) => {
            if state.recording.get() && unsafe { GetForegroundWindow() } == hwnd {
                state
                    .captured
                    .set(Some((lp as u32 & 0xffff, (lp as u32 >> 16) & 0xffff)));
                state.ctx.request_repaint();
            } else {
                state.show();
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if state.recording.get() => {
            let vk = wp as u16;
            let mods = modifiers();
            if (vk == VK_SPACE && mods == 0)
                || matches!(
                    vk,
                    VK_ESCAPE
                        | VK_RETURN
                        | VK_TAB
                        | VK_SHIFT
                        | VK_CONTROL
                        | VK_MENU
                        | VK_LWIN
                        | VK_RWIN
                )
            {
                return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            }
            if lp & (1 << 30) == 0 {
                state.captured.set(Some((mods, u32::from(vk))));
                state.ctx.request_repaint();
            }
        }
        WM_ACTIVATE if wp as u16 != WA_INACTIVE as u16 => {
            // Useful when supplied, but Windows can pass NULL for an app switch.
            state.foreground.observe(lp as HWND);
            return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
        }
        WM_TIMER if wp == typing_timer::TIMER => state.tick(),
        CALLBACK if wp == 1 && lp as u32 == WM_LBUTTONUP => state.show(),
        WM_SIZE if wp == SIZE_MINIMIZED as usize && state.has_icon() => {
            let result = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            return result;
        }
        WM_NCDESTROY => unsafe {
            state.stop_typing("Typing cancelled.".into());
            Shell_NotifyIconW(NIM_DELETE, &state.icon_data());
            if let Some(id) = state.binding.take() {
                UnregisterHotKey(hwnd, id);
            }
            RemoveWindowSubclass(hwnd, Some(dispatch), SUBCLASS);
            drop(Rc::from_raw(ptr));
            return DefSubclassProc(hwnd, msg, wp, lp);
        },
        m if m != 0 && m == state.explorer_restart => {
            state.add_icon();
            if !state.has_icon() && unsafe { IsWindowVisible(hwnd) } == 0 {
                state.show();
            }
        }
        _ => return unsafe { DefSubclassProc(hwnd, msg, wp, lp) },
    }
    0
}
