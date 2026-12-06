use eframe::egui::{Color32, Context, Theme, Ui, Visuals};
use snepit::appearance::{Mode, Scheme, THEMES};

pub fn apply(ctx: &Context, scheme: Option<Scheme>) {
    for (theme, mode, mut v) in [
        (Theme::Dark, Mode::Dark, Visuals::dark()),
        (Theme::Light, Mode::Light, Visuals::light()),
    ] {
        if let Some(scheme) = scheme {
            let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
            let accent = color(THEMES.accent(scheme, mode));
            v.hyperlink_color = accent;
            v.widgets.hovered.fg_stroke.color = accent;
            v.widgets.active.bg_stroke.color = accent;
            v.text_cursor.stroke.color = accent;
            v.selection.stroke.color = accent;
            v.selection.bg_fill = color(mode.selection());
        }
        ctx.set_visuals_of(theme, v);
    }
}

pub fn picker(ui: &mut Ui, current: &mut Option<Scheme>) {
    for (theme, label) in [(Theme::Dark, "Dark mode"), (Theme::Light, "Light mode")] {
        if ui
            .selectable_label(ui.ctx().theme() == theme, label)
            .clicked()
        {
            ui.ctx().set_theme(theme);
            ui.close_menu();
        }
    }
    ui.separator();
    for scheme in std::iter::once(None).chain(Scheme::ALL.map(Some)) {
        if ui
            .selectable_value(current, scheme, scheme.map_or("Default", Scheme::name))
            .clicked()
        {
            apply(ui.ctx(), scheme);
            ui.close_menu();
        }
    }
}
