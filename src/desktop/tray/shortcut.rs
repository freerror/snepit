use anyhow::{Result, bail, ensure};
use std::fmt;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, MapVirtualKeyW,
    VK_DIVIDE, VK_F1, VK_F24, VK_NUMPAD0, VK_OEM_1, VK_OEM_3, VK_OEM_4, VK_OEM_8, VK_OEM_102,
    VK_OEM_NEC_EQUAL, VK_SPACE,
};

const MODIFIERS: [(u32, &str); 4] = [
    (MOD_WIN, "Win"),
    (MOD_CONTROL, "Ctrl"),
    (MOD_ALT, "Alt"),
    (MOD_SHIFT, "Shift"),
];

fn layout_key(vk: u32) -> bool {
    matches!(
        u16::try_from(vk),
        Ok(
            VK_NUMPAD0..=VK_DIVIDE
            | VK_OEM_NEC_EQUAL
            | VK_OEM_1..=VK_OEM_3
            | VK_OEM_4..=VK_OEM_8
            | VK_OEM_102,
        )
    )
}

// Ask the active Windows keyboard layout for the label. Never parse it back:
// '+' is also our separator, and the same VK can have different legends by layout.
fn layout_label(vk: u32) -> Option<String> {
    let scan = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
    if scan == 0 {
        return None;
    }
    let extended = u32::from(scan & 0xff00 == 0xe000);
    let param = (((scan & 0xff) << 16) | (extended << 24)) as i32;
    let mut text = [0u16; 64];
    let len = unsafe { GetKeyNameTextW(param, text.as_mut_ptr(), text.len() as i32) };
    (len > 0).then(|| String::from_utf16_lossy(&text[..len as usize]))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shortcut {
    Off,
    Chord { mods: u32, vk: u32 },
}

impl Shortcut {
    pub const DEFAULT: Self = Self::Chord {
        mods: MOD_CONTROL | MOD_ALT,
        vk: b'S' as u32,
    };

    pub fn keys(self) -> Option<(u32, u32)> {
        match self {
            Self::Off => None,
            Self::Chord { mods, vk } => Some((mods, vk)),
        }
    }

    pub fn chord(mods: u32, vk: u32) -> Result<Self> {
        ensure!(
            mods & !(MOD_WIN | MOD_CONTROL | MOD_ALT | MOD_SHIFT) == 0,
            "Unknown shortcut modifiers."
        );
        if !(u32::from(VK_F1)..=u32::from(VK_F24)).contains(&vk) {
            ensure!(
                matches!(vk, 0x30..=0x39 | 0x41..=0x5a)
                    || vk == u32::from(VK_SPACE)
                    || layout_key(vk),
                "Choose a letter, number, symbol, Space or F1–F24."
            );
            ensure!(
                mods & (MOD_WIN | MOD_CONTROL | MOD_ALT) != 0,
                "Hold Win, Ctrl or Alt with a typing key."
            );
        }
        Ok(Self::Chord { mods, vk })
    }

    pub fn parse(value: &str) -> Result<Self> {
        if value == "Disabled" {
            return Ok(Self::Off);
        }
        let mut parts = value.split('+');
        let key = parts.next_back().unwrap_or_default();
        let mut mods = 0;
        for part in parts {
            let Some(&(flag, _)) = MODIFIERS.iter().find(|(_, name)| *name == part) else {
                bail!("Unknown modifier: {part}");
            };
            ensure!(mods & flag == 0, "Repeated modifier: {part}");
            mods |= flag;
        }
        let vk = match key.as_bytes() {
            b"Space" => u32::from(VK_SPACE),
            [b'V', b'K', b'-', _, _] => u32::from_str_radix(&key[3..], 16)?,
            [c @ (b'A'..=b'Z' | b'0'..=b'9')] => u32::from(*c),
            _ => {
                let n = key
                    .strip_prefix('F')
                    .and_then(|s| s.parse::<u32>().ok())
                    .filter(|n| (1..=24).contains(n))
                    .ok_or_else(|| anyhow::anyhow!("Invalid shortcut key: {key}"))?;
                u32::from(VK_F1) + n - 1
            }
        };
        Self::chord(mods, vk)
    }
}

impl Shortcut {
    fn format(self, display: bool) -> String {
        let Some((mods, vk)) = self.keys() else {
            return "Disabled".into();
        };
        let key = if layout_key(vk) {
            display
                .then(|| layout_label(vk))
                .flatten()
                .unwrap_or_else(|| format!("VK-{vk:02X}"))
        } else if vk == u32::from(VK_SPACE) {
            "Space".into()
        } else if (u32::from(VK_F1)..=u32::from(VK_F24)).contains(&vk) {
            format!("F{}", vk - u32::from(VK_F1) + 1)
        } else {
            char::from(vk as u8).to_string()
        };
        MODIFIERS
            .iter()
            .filter_map(|(flag, name)| (mods & flag != 0).then_some(*name))
            .chain(std::iter::once(key.as_str()))
            .collect::<Vec<_>>()
            .join("+")
    }

    pub fn setting(self) -> String {
        self.format(false)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format(true))
    }
}
