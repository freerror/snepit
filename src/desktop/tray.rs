mod native;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use eframe::{CreationContext, egui};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    fmt, fs,
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shortcut {
    Off,
    CtrlAlt(char),
    CtrlShift(char),
}

impl Shortcut {
    fn keys(self) -> Option<(u32, u32)> {
        match self {
            Self::Off => None,
            Self::CtrlAlt(c) => Some((MOD_CONTROL | MOD_ALT, c as u32)),
            Self::CtrlShift(c) => Some((MOD_CONTROL | MOD_SHIFT, c as u32)),
        }
    }

    fn parse(value: &str) -> Result<Self> {
        if value == "Disabled" {
            return Ok(Self::Off);
        }
        let (mods, key) = value.rsplit_once('+').context("Invalid shortcut")?;
        ensure!(
            key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase(),
            "Expected A–Z"
        );
        let c = key.as_bytes()[0] as char;
        match mods {
            "Ctrl+Alt" => Ok(Self::CtrlAlt(c)),
            "Ctrl+Shift" => Ok(Self::CtrlShift(c)),
            _ => anyhow::bail!("Unknown shortcut modifiers"),
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Off => write!(f, "Disabled"),
            Self::CtrlAlt(c) => write!(f, "Ctrl+Alt+{c}"),
            Self::CtrlShift(c) => write!(f, "Ctrl+Shift+{c}"),
        }
    }
}

fn load(path: &Path) -> Result<Shortcut> {
    match fs::read_to_string(path) {
        Ok(value) => Shortcut::parse(value.trim()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Shortcut::CtrlAlt('S')),
        Err(e) => Err(e.into()),
    }
}

fn save(path: &Path, shortcut: Shortcut) -> Result<()> {
    let parent = path.parent().context("Missing settings directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(tmp, "{shortcut}")?;
    tmp.persist(path)?;
    Ok(())
}

#[derive(Default)]
pub struct Tray {
    window: Option<Rc<native::Window>>,
    path: Option<PathBuf>,
    active: Option<Shortcut>,
    error: String,
}

impl Tray {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        let mut tray = Self::default();
        if let Err(e) = tray.install(cc) {
            tray.error = format!("{e:#}");
        }
        tray
    }

    fn install(&mut self, cc: &CreationContext<'_>) -> Result<()> {
        let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
            anyhow::bail!("No Windows desktop window");
        };
        self.window = Some(native::Window::install(
            handle.hwnd.get() as _,
            cc.egui_ctx.clone(),
        )?);
        let path = snepit::local_vault_path(std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .context("Cannot locate shortcut settings")?
            .with_file_name("desktop-shortcut.txt");
        self.path = Some(path.clone());
        let shortcut = load(&path)?;
        self.window.as_ref().unwrap().bind(shortcut, || Ok(()))?;
        self.active = Some(shortcut);
        Ok(())
    }

    pub fn take_search_request(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.search.take())
    }

    pub fn menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Global shortcut", |ui| {
            ui.label(format!(
                "Show and search: {}",
                self.active.unwrap_or(Shortcut::Off)
            ));
            if !self.window.as_ref().is_some_and(|w| w.has_icon()) {
                ui.label("Tray unavailable; minimizing keeps the taskbar button.");
            }
            if !self.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &self.error);
            }
            for (label, make) in [
                ("Ctrl+Alt", Shortcut::CtrlAlt as fn(char) -> Shortcut),
                ("Ctrl+Shift", Shortcut::CtrlShift),
            ] {
                ui.menu_button(label, |ui| {
                    egui::Grid::new(label).num_columns(6).show(ui, |ui| {
                        for (i, key) in ('A'..='Z').enumerate() {
                            let value = make(key);
                            if ui
                                .selectable_label(self.active == Some(value), key.to_string())
                                .clicked()
                            {
                                self.apply(ui, value);
                            }
                            if i % 6 == 5 {
                                ui.end_row();
                            }
                        }
                    });
                });
            }
            if ui
                .selectable_label(self.active == Some(Shortcut::Off), "Disabled")
                .clicked()
            {
                self.apply(ui, Shortcut::Off);
            }
        });
    }

    fn apply(&mut self, ui: &mut egui::Ui, value: Shortcut) {
        let (Some(window), Some(path)) = (&self.window, &self.path) else {
            return;
        };
        if self.active != Some(value)
            && let Err(e) = window.bind(value, || save(path, value))
        {
            self.error = format!("{e:#}");
            return;
        }
        self.active = Some(value);
        self.error.clear();
        ui.close_menu();
    }
}
