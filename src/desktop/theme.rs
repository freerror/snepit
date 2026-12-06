use eframe::egui::{Color32, Theme, Ui, Visuals};
use snepit::appearance::Scheme;

pub fn picker(ui: &mut Ui, current: &mut Option<Scheme>) {
    let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    for (theme, label) in [(Theme::Dark, "Dark mode"), (Theme::Light, "Light mode")] {
        if ui
            .selectable_label(current.is_none() && ui.ctx().theme() == theme, label)
            .clicked()
        {
            *current = None;
            ui.ctx().set_visuals_of(Theme::Dark, Visuals::dark());
            ui.ctx().set_theme(theme);
            ui.close_menu();
        }
    }
    ui.separator();
    for scheme in Scheme::ALL {
        if ui
            .selectable_label(*current == Some(scheme), scheme.name())
            .clicked()
        {
            let p = scheme.palette();
            let mut v = Visuals::dark();
            v.panel_fill = color(p.canvas);
            v.window_fill = color(p.panel);
            v.widgets.noninteractive.bg_fill = color(p.panel);
            v.widgets.noninteractive.fg_stroke.color = color(p.ink);
            v.widgets.inactive.weak_bg_fill = color(p.panel);
            v.widgets.hovered.weak_bg_fill = color(p.selection);
            v.widgets.active.bg_stroke.color = color(p.accent);
            v.selection.bg_fill = color(p.selection);
            v.selection.stroke.color = color(p.ink);
            v.hyperlink_color = color(p.accent);
            ui.ctx().set_visuals_of(Theme::Dark, v);
            ui.ctx().set_theme(Theme::Dark);
            *current = Some(scheme);
            ui.close_menu();
        }
    }
}
