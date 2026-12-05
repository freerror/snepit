#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod code;
mod editor;
mod export;
mod history;
mod menu;
mod rows;
mod workspace;

#[cfg(all(test, windows))]
#[path = "../../tests/support/windows_acl.rs"]
mod windows_acl;

use anyhow::{Context, Result, ensure};
use eframe::egui;
use snepit::Vault;
use std::{env, fs, path::PathBuf};
use workspace::Workspace;
use zeroize::Zeroizing;

struct Gate {
    path: String,
    secret: Zeroizing<String>,
    confirmation: Zeroizing<String>,
    create: bool,
    error: String,
}

fn default_vault_path(local_app_data: Option<PathBuf>) -> Option<PathBuf> {
    let base = local_app_data.filter(|p| p.is_absolute());
    #[cfg(windows)]
    let base = base.or_else(|| known_folders::get_known_folder_path(known_folders::KnownFolder::LocalAppData));
    Some(base?.join("Snepit").join("vault.git"))
}

#[cfg(all(test, windows))]
#[test]
fn missing_localappdata_still_prefills_the_vault_path() {
    let path = default_vault_path(None).expect("Windows local application data folder");
    assert!(path.is_absolute());
    assert!(path.ends_with("Snepit/vault.git"));
    assert_eq!(default_vault_path(Some("relative".into())), Some(path));
}

impl Default for Gate {
    fn default() -> Self {
        let path = default_vault_path(env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .and_then(|p| p.into_os_string().into_string().ok()).unwrap_or_default();
        let error = if path.is_empty() { "Could not determine the default vault directory. Enter its absolute path." } else { "" };
        Self { path, secret: Zeroizing::new(String::new()), confirmation: Zeroizing::new(String::new()),
            create: false, error: error.into() }
    }
}

impl Gate {
    fn unlock(&mut self) -> Result<Vault> {
        let key = std::mem::replace(&mut self.secret, Zeroizing::new(String::new()));
        let again = std::mem::replace(&mut self.confirmation, Zeroizing::new(String::new()));
        let path = PathBuf::from(&self.path);
        ensure!(path.is_absolute(), "Enter an absolute path to a private local vault folder.");
        if self.create {
            ensure!(*key == *again, "Passphrases did not match");
            ensure!(!path.try_exists()?, "Destination already exists; choose Unlock instead");
            fs::create_dir_all(path.parent().context("Choose a directory below your profile")?)?;
            Vault::init(&path, key)
        } else { Vault::open(&path, key) }
    }

    fn show(&mut self, ctx: &egui::Context) -> Option<Vault> {
        let mut submit = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Snepit");
            ui.label("Offline snippet vault");
            ui.separator();
            ui.set_max_width(620.0);
            rows::value(ui, &mut self.create, false, "Unlock existing");
            rows::value(ui, &mut self.create, true, "Create new vault");
            ui.label("Vault directory");
            ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(f32::INFINITY));
            ui.label("Passphrase");
            let pass = ui.add(egui::TextEdit::singleline(&mut *self.secret).password(true));
            if self.create {
                ui.label("Confirm passphrase");
                let confirm = ui.add(egui::TextEdit::singleline(&mut *self.confirmation).password(true));
                submit |= confirm.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.weak("Use at least 12 characters. Lost passphrases cannot be recovered.");
            } else { submit |= pass.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)); }
            submit |= ui.button(if self.create { "Create and open" } else { "Unlock" }).clicked();
            if !self.error.is_empty() { ui.label(&self.error); }
        });
        if submit {
            match self.unlock() { Ok(v) => return Some(v), Err(e) => self.error = format!("{e:#}") }
        }
        None
    }
}

enum Screen { Locked(Gate), Open(Box<Workspace>) }

struct Desktop { screen: Screen, menu: menu::Menu }

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let vault = match &self.screen { Screen::Open(app) => Some(app.vault()), Screen::Locked(_) => None };
        self.menu.show(ctx, vault);
        match &mut self.screen {
            Screen::Locked(gate) => if let Some(vault) = gate.show(ctx) {
                self.screen = Screen::Open(Box::new(Workspace::new(vault)));
            },
            Screen::Open(app) => app.show(ctx),
        }
    }
}

fn install_fonts(ctx: &egui::Context) {
    use egui::FontFamily::{Monospace, Proportional};

    let mut fonts = egui::FontDefinitions::default();
    let mono = include_bytes!("../../assets/fonts/IosevkaTermSlab/IosevkaTermSlabNerdFontMono-Medium.ttf");
    let propo = include_bytes!("../../assets/fonts/IosevkaTermSlab/IosevkaTermSlabNerdFontPropo-Medium.ttf");
    for (family, name, bytes) in [
        (Monospace, "Iosevka Term Slab Mono Medium", mono.as_slice()),
        (Proportional, "Iosevka Term Slab Propo Medium", propo.as_slice()),
    ] {
        fonts.font_data.insert(name.into(), egui::FontData::from_static(bytes).into());
        fonts.families.entry(family).or_default().insert(0, name.into());
    }
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1110.0, 710.0]).with_min_inner_size([850.0, 500.0]),
        ..Default::default()
    };
    #[cfg(windows)]
    let options = {
        let mut options = options;
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
            setup.instance_descriptor.backends = wgpu::Backends::DX12;
        }
        options
    };
    let result = eframe::run_native("Snepit", options, Box::new(|cc| {
        install_fonts(&cc.egui_ctx);
        Ok(Box::new(Desktop { screen: Screen::Locked(Gate::default()), menu: menu::Menu::default() }))
    }));
    #[cfg(windows)]
    if let Err(error) = &result {
        use windows_sys::{core::w, Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK}};
        let message: Vec<u16> = format!("Could not run Snepit:\n\n{error}\0").encode_utf16().collect();
        // Explorer provides no console for a GUI executable. Show the actual
        // initialization error even when no application window was created.
        unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), w!("Snepit"), MB_ICONERROR | MB_OK); }
    }
    result
}
