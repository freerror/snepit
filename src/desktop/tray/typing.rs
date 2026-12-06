//! Preflight the entire snippet against the destination's layout. Never fall back to
//! clipboard paste, Unicode packets, Alt codes, or a different foreground window.
use super::Shortcut;
use anyhow::{Context, Result, ensure};
use eframe::egui;
use std::collections::HashMap;
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub(super) fn confirm(
    ctx: &egui::Context,
    title: &str,
    shortcut: Option<Shortcut>,
    opening: bool,
) -> Option<bool> {
    let dialog = egui::Modal::new("confirm keyboard typing".into()).show(ctx, |ui| {
        ui.heading("Type snippet in the previous window?");
        ui.label(format!("Destination: {title}"));
        ui.label("Snepit will hide and send keystrokes. Tabs can move focus and newlines can submit forms or commands.");
        if let Some(shortcut) = shortcut.filter(|s| *s != Shortcut::Off) {
            ui.label(format!("Press {shortcut} to stop typing."));
        } else { ui.label("Click the Snepit tray icon to stop typing."); }
        ui.strong("Press Enter to confirm.");
        ui.button("Cancel [Esc]").clicked()
    });
    if dialog.inner || dialog.should_close() || !ctx.input(|i| i.focused) {
        return Some(false);
    }
    (!opening && crate::fill::fresh_enter(ctx)).then_some(true)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Target {
    hwnd: HWND,
    thread: u32,
    process: u32,
}

impl Target {
    #[cfg(test)]
    pub fn process_id(self) -> u32 {
        self.process
    }

    pub fn external(hwnd: HWND) -> Option<Self> {
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
        (thread != 0 && process != std::process::id() && unsafe { IsWindowVisible(hwnd) } != 0)
            .then_some(Self {
                hwnd,
                thread,
                process,
            })
    }

    fn title(self) -> String {
        let mut buf = [0; 256];
        let n = unsafe { GetWindowTextW(self.hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            format!("Untitled window (PID {})", self.process)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stroke {
    vk: u16,
    mods: u8,
}

fn map_char(c: char, layout: HKL, caps: bool) -> Option<Stroke> {
    let unit = u16::try_from(u32::from(c)).ok()?;
    if c.is_control() {
        return None;
    }
    let key = unsafe { VkKeyScanExW(unit, layout) };
    let [vk, mods] = key.to_le_bytes();
    // Allow Shift and AltGr (Ctrl+Alt), never control/command chords.
    if !matches!(mods, 0 | 1 | 6 | 7) {
        return None;
    }
    for mods in [mods, mods ^ 1] {
        let mut state = [0; 256];
        state[VK_CAPITAL as usize] = u8::from(caps);
        for (bit, key) in [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)] {
            if mods & bit != 0 {
                state[key as usize] = 0x80;
            }
        }
        let mut out = [0; 8];
        // Flag 4 leaves dead-key state untouched when probing the mapping.
        let n =
            unsafe { ToUnicodeEx(vk.into(), 0, state.as_ptr(), out.as_mut_ptr(), 8, 4, layout) };
        if n == 1 && out[0] == unit {
            return Some(Stroke {
                vk: vk.into(),
                mods,
            });
        }
    }
    None
}

fn plan(text: &str, mut map: impl FnMut(char) -> Option<Stroke>) -> Result<Vec<Stroke>> {
    let mut chars = text.chars().peekable();
    let mut cache = HashMap::new();
    let mut strokes = Vec::new();
    while let Some(c) = chars.next() {
        let stroke = match c {
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                Stroke {
                    vk: VK_RETURN,
                    mods: 0,
                }
            }
            '\t' => Stroke {
                vk: VK_TAB,
                mods: 0,
            },
            _ => cache.entry(c).or_insert_with(|| map(c)).with_context(|| {
                format!(
                    "U+{:04X} cannot be typed with the destination keyboard layout.",
                    c as u32
                )
            })?,
        };
        strokes.push(stroke);
    }
    ensure!(!strokes.is_empty(), "The snippet is empty.");
    Ok(strokes)
}

fn caps_lock() -> bool {
    unsafe { GetKeyState(VK_CAPITAL.into()) & 1 != 0 }
}

pub(super) fn keys_down() -> bool {
    [VK_RETURN, VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(|vk| unsafe { GetAsyncKeyState(vk.into()) } < 0)
}

pub(super) struct Job {
    target: Target,
    layout: HKL,
    caps: bool,
    pub title: String,
    strokes: std::vec::IntoIter<Stroke>,
}

impl Job {
    pub fn prepare(target: Target, text: &str) -> Result<Self> {
        let layout = unsafe { GetKeyboardLayout(target.thread) };
        ensure!(!layout.is_null(), "No keyboard layout for the destination.");
        ensure!(
            Target::external(target.hwnd) == Some(target),
            "Destination window is no longer available."
        );
        let caps = caps_lock();
        let strokes = plan(text, |c| map_char(c, layout, caps))?.into_iter();
        Ok(Self {
            target,
            layout,
            caps,
            title: target.title(),
            strokes,
        })
    }

    pub fn is_for(&self, target: Option<Target>) -> bool {
        Some(self.target) == target
    }

    fn check(&self) -> Result<()> {
        ensure!(
            Target::external(self.target.hwnd) == Some(self.target),
            "Destination window is no longer available."
        );
        ensure!(
            unsafe { GetKeyboardLayout(self.target.thread) } == self.layout
                && caps_lock() == self.caps,
            "Keyboard layout or Caps Lock changed."
        );
        Ok(())
    }

    pub fn activate(&self, owner: HWND) -> Result<()> {
        self.check()?;
        ensure!(
            unsafe { GetForegroundWindow() } == owner,
            "Snepit lost focus before typing."
        );
        ensure!(
            unsafe { SetForegroundWindow(self.target.hwnd) } != 0,
            "Windows would not activate the destination."
        );
        unsafe {
            ShowWindow(owner, SW_HIDE);
        }
        Ok(())
    }

    /// One character per UI timer tick lets WM_HOTKEY interrupt long snippets.
    pub fn step(&mut self) -> Result<bool> {
        self.check()?;
        ensure!(
            unsafe { GetForegroundWindow() } == self.target.hwnd,
            "Destination lost focus; typing stopped."
        );
        ensure!(!keys_down(), "Keyboard input interrupted typing.");
        if let Some(stroke) = self.strokes.next() {
            send(stroke)?;
        }
        Ok(self.strokes.len() == 0)
    }
}

fn input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                ..Default::default()
            },
        },
    }
}

fn send(stroke: Stroke) -> Result<()> {
    let mut keys = Vec::with_capacity(4);
    for (bit, key) in [(2, VK_CONTROL), (4, VK_MENU), (1, VK_SHIFT)] {
        if stroke.mods & bit != 0 {
            keys.push(key);
        }
    }
    keys.push(stroke.vk);
    let events: Vec<_> = keys
        .iter()
        .map(|&k| input(k, false))
        .chain(keys.iter().rev().map(|&k| input(k, true)))
        .collect();
    let submit = |events: &[INPUT]| unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<INPUT>() as i32,
        ) as usize
    };
    let sent = submit(&events);
    if sent != events.len() {
        let held = sent.min(events.len() - sent);
        if held != 0 {
            submit(&events[events.len() - held..]);
        }
        anyhow::bail!("Windows blocked keyboard input. Typing stopped.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_layout_maps_letters_and_rejects_non_keyboard_input() {
        let layout = unsafe { GetKeyboardLayout(0) };
        assert!(!layout.is_null());
        for caps in [true, false] {
            assert!(map_char(' ', layout, caps).is_some());
            if layout as usize & 0xffff == 0x0409 {
                for c in ['a', 'A', '!', '1'] {
                    assert!(map_char(c, layout, caps).is_some(), "{c}");
                }
            }
            for c in ['😀', '\u{1b}', '\0'] {
                assert!(map_char(c, layout, caps).is_none());
            }
        }
    }

    #[test]
    fn confirmation_needs_a_new_enter_after_the_dialog_opens() {
        let ctx = egui::Context::default();
        let press = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |event, opening| {
            let mut action = None;
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |ctx| action = confirm(ctx, "Test", None, opening),
            );
            action
        };
        use egui::Key::{Enter, Escape};
        assert_eq!(frame(press(Enter, true), true), None);
        assert_eq!(frame(press(Enter, true), false), None);
        assert_eq!(frame(press(Enter, false), false), None);
        assert_eq!(frame(press(Enter, true), false), Some(true));
        assert_eq!(frame(press(Escape, true), false), Some(false));
    }

    #[test]
    fn plans_whole_text_and_handles_line_endings() {
        let a = Stroke { vk: 65, mods: 1 };
        let map = |c| (c == 'A').then_some(a);
        let strokes = plan("A\r\n\t\n\r", map).unwrap();
        assert_eq!(
            strokes.iter().map(|s| s.vk).collect::<Vec<_>>(),
            [65, VK_RETURN, VK_TAB, VK_RETURN, VK_RETURN]
        );
        assert_eq!(strokes[0], a);
        for bad in ["A—", "A😀", "A\0", ""] {
            assert!(plan(bad, map).is_err());
        }
    }
}
