mod native;
mod shortcut;
mod typing;
use shortcut::Shortcut;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use eframe::{CreationContext, egui};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
};

fn load(path: &Path) -> Result<Shortcut> {
    match fs::read_to_string(path) {
        Ok(value) => Shortcut::parse(value.trim()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Shortcut::DEFAULT),
        Err(e) => Err(e.into()),
    }
}

fn save(path: &Path, shortcut: Shortcut) -> Result<()> {
    let parent = path.parent().context("Missing settings directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(tmp, "{}", shortcut.setting())?;
    tmp.persist(path)?;
    Ok(())
}

#[derive(Default)]
pub struct Tray {
    window: Option<Rc<native::Window>>,
    path: Option<PathBuf>,
    active: Option<Shortcut>,
    candidate: Option<Shortcut>,
    confirmation: Option<typing::Job>,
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

    /// Own the frame while confirming: Enter must not also edit a row or activate a menu.
    pub fn typing_dialog(&mut self, ctx: &egui::Context, app: &mut super::Workspace) -> bool {
        if let Some(message) = self.window.as_ref().and_then(|w| w.typing_notice()) {
            app.message = message;
        }
        if self.window.as_ref().is_some_and(|w| w.is_typing()) {
            egui::CentralPanel::default()
                .show(ctx, |ui| ui.label("Release Enter to begin typing."));
            return true;
        }
        let request = app.type_request.take();
        let opening = request.is_some();
        if let Some(text) = request {
            match self
                .window
                .as_ref()
                .context("Native typing unavailable")
                .and_then(|w| w.prepare(&text))
            {
                Ok(job) => self.confirmation = Some(job),
                Err(e) => {
                    app.message = format!("Not typed: {e}");
                    return false;
                }
            }
        }
        let Some(job) = &self.confirmation else {
            return false;
        };
        match typing::confirm(ctx, &job.title, self.active, opening) {
            Some(false) => {
                self.confirmation = None;
                app.message = "Typing cancelled.".into();
            }
            Some(true) => {
                let job = self.confirmation.take().unwrap();
                if let Err(e) = self.window.as_ref().unwrap().start(job) {
                    app.message = e.to_string();
                }
            }
            None => (),
        }
        true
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
            if ui
                .add_enabled(
                    self.window.is_some() && self.path.is_some(),
                    egui::Button::new("Record shortcut…"),
                )
                .clicked()
            {
                self.window.as_ref().unwrap().recording.set(true);
                self.candidate = None;
                self.error.clear();
                ui.close_menu();
            }
            if ui
                .selectable_label(self.active == Some(Shortcut::Off), "Disabled")
                .clicked()
                && self.apply(Shortcut::Off)
            {
                ui.close_menu();
            }
        });
    }

    /// Returns true even on the closing frame so captured keys never reach the workspace.
    pub fn recorder(&mut self, ctx: &egui::Context) -> bool {
        let Some(window) = self.window.clone().filter(|w| w.recording.get()) else {
            return false;
        };
        if let Some((mods, vk)) = window.captured.take() {
            match Shortcut::chord(mods, vk) {
                Ok(value) => {
                    self.candidate = Some(value);
                    self.error.clear();
                }
                Err(e) => {
                    self.candidate = None;
                    self.error = e.to_string();
                }
            }
        }
        let dialog = egui::Modal::new("record global shortcut".into()).show(ctx, |ui| {
            ui.heading("Record global shortcut");
            ui.label("Hold Win, Ctrl or Alt and press a letter, number, symbol or Space. F1–F24 also work without modifiers. You can add Shift.");
            ui.weak("If nothing appears, Windows or another app may already use that shortcut.");
            ui.strong(self.candidate.map_or_else(|| "Waiting for keys…".into(), |v| v.to_string()));
            if !self.error.is_empty() { ui.colored_label(ui.visuals().error_fg_color, &self.error); }
            ui.horizontal(|ui| {
                let save = ui.add_enabled(self.candidate.is_some(), egui::Button::new("Save")).clicked();
                (save, ui.button("Cancel (Esc)").clicked())
            }).inner
        });
        let (save, cancel) = dialog.inner;
        if cancel
            || dialog.should_close()
            || (save && self.candidate.is_some_and(|v| self.apply(v)))
        {
            window.recording.set(false);
            self.candidate = None;
            self.error.clear();
        }
        true
    }

    fn apply(&mut self, value: Shortcut) -> bool {
        let (Some(window), Some(path)) = (&self.window, &self.path) else {
            return false;
        };
        if self.active != Some(value)
            && let Err(e) = window.bind(value, || save(path, value))
        {
            self.error = format!("{e:#}");
            return false;
        }
        self.active = Some(value);
        self.error.clear();
        true
    }
}
