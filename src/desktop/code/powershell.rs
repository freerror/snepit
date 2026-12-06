use super::LayoutJob;
use eframe::egui::{
    self,
    cache::{ComputerMut, FrameCache},
};
use std::sync::LazyLock;
use syntect::{
    easy::HighlightLines,
    highlighting::ThemeSet,
    parsing::{SyntaxDefinition, SyntaxSet, SyntaxSetBuilder},
    util::LinesWithEndings,
};

static GRAMMAR: LazyLock<SyntaxSet> = LazyLock::new(|| {
    let mut builder = SyntaxSetBuilder::new();
    builder.add(
        SyntaxDefinition::load_from_str(
            include_str!("../../../assets/syntax/PowerShell.sublime-syntax"),
            true,
            None,
        )
        .expect("bundled PowerShell syntax"),
    );
    builder.build()
});
static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

#[derive(Default)]
struct Highlighter;
impl ComputerMut<(&str, &egui::FontId, bool), LayoutJob> for Highlighter {
    fn compute(&mut self, (text, font, dark): (&str, &egui::FontId, bool)) -> LayoutJob {
        let theme = &THEMES.themes[if dark {
            "base16-mocha.dark"
        } else {
            "Solarized (light)"
        }];
        let mut lines = HighlightLines::new(&GRAMMAR.syntaxes()[0], theme);
        let mut job = LayoutJob::default();
        for line in LinesWithEndings::from(text) {
            match lines.highlight_line(line, &GRAMMAR) {
                Ok(tokens) => {
                    for (style, token) in tokens {
                        let c = style.foreground;
                        job.append(
                            token,
                            0.0,
                            egui::TextFormat::simple(
                                font.clone(),
                                egui::Color32::from_rgb(c.r, c.g, c.b),
                            ),
                        );
                    }
                }
                Err(_) => job.append(
                    line,
                    0.0,
                    egui::TextFormat::simple(
                        font.clone(),
                        if dark {
                            egui::Color32::LIGHT_GRAY
                        } else {
                            egui::Color32::DARK_GRAY
                        },
                    ),
                ),
            }
        }
        job
    }
}

pub fn layout(ui: &egui::Ui, text: &str) -> LayoutJob {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let dark = ui.visuals().dark_mode;
    ui.memory_mut(|m| {
        m.caches
            .cache::<FrameCache<LayoutJob, Highlighter>>()
            .get((text, &font, dark))
    })
}
