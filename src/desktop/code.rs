use eframe::egui::{self, text::LayoutJob};
use egui_extras::syntax_highlighting::{CodeTheme, highlight};

/// Use the lightweight highlighter's supported languages; don't color prose as code.
pub fn language<'a>(title: &'a str, tags: impl Iterator<Item = &'a str>) -> &'static str {
    tags.chain(title.rsplit_once('.').map(|(_, ext)| ext))
        .find_map(|hint| match hint.trim().to_ascii_lowercase().as_str() {
            "rust" | "rs" => Some("Rust"),
            "python" | "py" => Some("Python"),
            "c" | "h" | "cpp" | "hpp" | "cc" | "cxx" | "c++" => Some("C++"),
            "toml" => Some("TOML"),
            _ => None,
        })
        .unwrap_or("Plain text")
}

pub fn layout(ui: &egui::Ui, text: &str, language: &str) -> LayoutJob {
    highlight(
        ui.ctx(),
        ui.style(),
        &CodeTheme::from_style(ui.style()),
        text,
        language,
    )
}

pub fn editor(ui: &mut egui::Ui, text: &mut String, language: &str, enabled: bool) {
    let mut layouter = |ui: &egui::Ui, text: &str, width: f32| {
        let mut job = layout(ui, text, language);
        job.wrap.max_width = width;
        ui.fonts(|f| f.layout_job(job))
    };
    ui.add_enabled(
        enabled,
        egui::TextEdit::multiline(text)
            .id(egui::Id::new("Content"))
            .code_editor()
            .desired_rows(10)
            .desired_width(f32::INFINITY)
            .layouter(&mut layouter),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_override_extensions_and_prose_stays_plain() {
        assert_eq!(language("example.RS", ["work"].into_iter()), "Rust");
        assert_eq!(language("example.rs", [" PY "].into_iter()), "Python");
        assert_eq!(language("meeting notes", std::iter::empty()), "Plain text");
    }

    #[test]
    fn highlighting_colors_tokens_without_rewriting_content() {
        let ctx = egui::Context::default();
        let text = "fn main() {\n\tlet s = \"λ\"; // comment\n}\n";
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let job = layout(ui, text, "Rust");
                assert_eq!(job.text, text);
                assert!(
                    job.sections
                        .windows(2)
                        .any(|pair| pair[0].format.color != pair[1].format.color)
                );
            });
        });
    }
}
