#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod code;
mod editor;
mod export;
mod feedback;
mod fill;
mod confirm;
mod history;
mod menu;
mod rows;
mod theme;
mod vault_location;
mod navigation;
mod workspace;
#[cfg(windows)]
mod tray;

use anyhow::{Context, Result, ensure};
use eframe::egui;
use snepit::Vault;
use std::{fs, path::{Path, PathBuf}};
use workspace::Workspace;
use zeroize::Zeroizing;

struct Gate {
    setting: Option<PathBuf>,
    path: String,
    secret: Zeroizing<String>,
    confirmation: Zeroizing<String>,
    create: bool,
    error: String,
}

#[cfg(all(test, windows))]
#[test]
fn missing_localappdata_still_prefills_the_vault_path() {
    use snepit::local_vault_path as default_vault_path;
    let path = default_vault_path(None).expect("Windows local application data folder");
    assert!(path.is_absolute());
    assert!(path.ends_with("Snepit/vault.git"));
    assert_eq!(default_vault_path(Some("relative".into())), Some(path));
}

impl Default for Gate {
    fn default() -> Self {
        Self::with_default(vault_location::default_path())
    }
}

impl Gate {
    fn with_default(default: Option<PathBuf>) -> Self {
        let setting = default.as_ref().map(|p| p.with_file_name("desktop-last-vault.txt"));
        let path = setting.as_deref().and_then(vault_location::remembered).or(default)
            .and_then(|p| p.into_os_string().into_string().ok()).unwrap_or_default();
        let error = if path.is_empty() { "Could not determine the default vault directory. Enter its absolute path." } else { "" };
        Self { path, setting, secret: Zeroizing::new(String::new()), confirmation: Zeroizing::new(String::new()),
            create: false, error: error.into() }
    }
}

impl Gate {
    fn unlock(&mut self) -> Result<Vault> {
        let key = std::mem::replace(&mut self.secret, Zeroizing::new(String::new()));
        let again = std::mem::replace(&mut self.confirmation, Zeroizing::new(String::new()));
        let path = PathBuf::from(&self.path);
        ensure!(path.is_absolute(), "Enter an absolute path to the vault folder.");
        let vault = if self.create {
            ensure!(*key == *again, "Passphrases did not match");
            ensure!(!path.try_exists()?, "Destination already exists; choose Unlock instead");
            fs::create_dir_all(path.parent().context("Choose a vault folder, not a drive root")?)?;
            Vault::init(&path, key)
        } else { Vault::open(&path, key) }?;
        if let Some(setting) = &self.setting {
            // A settings write failure must not prevent access to an unlocked vault.
            let _ = vault_location::remember(setting, &self.path);
        }
        Ok(vault)
    }

    fn fields(&mut self, ui: &mut egui::Ui, owner: Option<&eframe::Frame>) -> bool {
        ui.colored_label(ui.visuals().hyperlink_color, "SNEPIT   /   LOCAL VAULT");
        ui.heading(if self.create { "Create your snippet vault" } else { "Welcome to Snepit" });
        ui.label("Keep your snippets in a passphrase-encrypted vault.");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.create, false, "Unlock existing");
            ui.selectable_value(&mut self.create, true, "Create new vault");
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Vault directory");
            if ui.button(if self.create { "Choose parent folder…" } else { "Browse…" }).clicked()
                && let Some(path) = vault_location::pick(Path::new(&self.path), self.create, owner) {
                match path.into_os_string().into_string() {
                    Ok(path) => { self.path = path; self.error.clear(); }
                    Err(_) => self.error = "Choose a folder with a Unicode path.".into(),
                }
            }
        });
        ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(f32::INFINITY));
        ui.label("Passphrase");
        let password = |ui: &mut egui::Ui, value: &mut String| {
            ui.add(egui::TextEdit::singleline(value).password(true).desired_width(f32::INFINITY))
        };
        let mut last = password(ui, &mut self.secret);
        if self.create {
            ui.label("Confirm passphrase");
            last = password(ui, &mut self.confirmation);
            ui.weak("Use at least 12 characters. Lost passphrases cannot be recovered.");
        }
        if !self.error.is_empty() { ui.colored_label(ui.visuals().error_fg_color, &self.error); }
        ui.add_space(8.0);
        let label = if self.create { "Create and open" } else { "Unlock vault" };
        ui.add_sized([ui.available_width(), 32.0], egui::Button::new(label)).clicked()
            || (last.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
    }

    fn show(&mut self, ctx: &egui::Context, owner: Option<&eframe::Frame>) -> Option<Vault> {
        let bounds = egui::CentralPanel::default().show(ctx, |ui| ui.max_rect()).inner;
        let submit = egui::Area::new("welcome card".into())
            .pivot(egui::Align2::CENTER_CENTER).fixed_pos(bounds.center()).constrain_to(bounds)
            .movable(false).show(ctx, |ui| {
                egui::Frame::group(ui.style()).inner_margin(20).corner_radius(10)
                    .fill(ui.visuals().faint_bg_color).show(ui, |ui| {
                        ui.set_width((bounds.width() - 48.0).clamp(1.0, 420.0));
                        egui::ScrollArea::vertical().max_height((bounds.height() - 48.0).max(1.0))
                            .show(ui, |ui| self.fields(ui, owner)).inner
                    }).inner
            }).inner;
        if submit {
            match self.unlock() { Ok(v) => return Some(v), Err(e) => self.error = format!("{e:#}") }
        }
        None
    }
}

#[cfg(test)]
#[test]
fn welcome_card_centers_both_modes_and_keeps_passwords_masked() {
    let ctx = egui::Context::default();
    let mut gate = Gate::default();
    gate.secret.push_str("private fixture");
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850.0, 500.0));
    for create in [false, true] {
        gate.create = create;
        let mut frame = || ctx.run(egui::RawInput { screen_rect: Some(bounds), ..Default::default() }, |ctx| { gate.show(ctx, None); });
        frame();
        let out = frame();
        let card = egui::AreaState::load(&ctx, "welcome card".into()).unwrap().rect();
        assert!(bounds.contains_rect(card));
        assert!(card.center().distance(bounds.center()) <= 1.0);
        let texts: Vec<_> = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.as_str()), _ => None,
        }).collect();
        assert_eq!(texts.contains(&"Confirm passphrase"), create);
        assert!(texts.contains(&if create { "Choose parent folder…" } else { "Browse…" }));
        assert!(!texts.contains(&"private fixture"));
    }
}

enum Screen { Locked(Gate), Open(Box<Workspace>) }

struct Desktop { screen: Screen, menu: menu::Menu }

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        if let Screen::Open(app) = &mut self.screen && self.menu.tray.typing_dialog(ctx, app) { return; }
        let workspace = match &mut self.screen { Screen::Open(app) => Some(app.as_mut()), Screen::Locked(_) => None };
        self.menu.show(ctx, workspace);
        if let Some(action) = self.menu.file_action.take() && let Screen::Open(app) = &mut self.screen {
            match action {
                menu::FileAction::Merge => app.start_merge(frame),
                menu::FileAction::SyncSettings => app.open_sync_settings(),
                menu::FileAction::ReviewMirror => app.review_mirror(),
                menu::FileAction::RecoverSnippet => app.open_recovery(),
            }
        }
        #[cfg(windows)]
        if let Screen::Open(app) = &mut self.screen && self.menu.take_search_request() {
            app.request_title_search();
        }
        match &mut self.screen {
            Screen::Locked(gate) => if let Some(vault) = gate.show(ctx, Some(frame)) {
                self.screen = Screen::Open(Box::new(Workspace::new(vault)));
            },
            Screen::Open(app) => app.show(ctx),
        }
        feedback::paint(ctx);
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
        viewport: egui::ViewportBuilder::default()
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icons/snepit.png")).expect("valid bundled window icon"))
            .with_inner_size([1110.0, 710.0]).with_min_inner_size([850.0, 500.0]),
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
        let menu = menu::Menu::configured(&cc.egui_ctx);
        #[cfg(windows)]
        let menu = { let mut menu = menu; menu.tray = tray::Tray::new(cc); menu };
        Ok(Box::new(Desktop { screen: Screen::Locked(Gate::default()), menu }))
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
