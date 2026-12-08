use eframe::egui::{self, text::LayoutJob};
use egui_extras::syntax_highlighting::{CodeTheme, highlight};

use std::sync::LazyLock;
use syntect::parsing::SyntaxSet;

mod powershell;

pub const PLAIN: &str = "Plain Text";
static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

pub static LANGUAGES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut names: Vec<_> = SYNTAXES
        .syntaxes()
        .iter()
        .filter(|s| !s.hidden)
        .map(|s| s.name.as_str())
        .chain([PLAIN, "TOML", "PowerShell"])
        .collect();
    names.sort_unstable();
    names.dedup();
    names
});

pub fn language_label(name: &str) -> &str {
    if name == "Bourne Again Shell (bash)" {
        "Bash"
    } else {
        name
    }
}

pub fn effective_language<'a>(
    choice: Option<&str>,
    title: &'a str,
    tags: impl Iterator<Item = &'a str>,
) -> &'static str {
    match choice {
        None => language(title, tags),
        Some("TOML") => "TOML",
        Some("PowerShell") => "PowerShell",
        Some(name) => SYNTAXES
            .find_syntax_by_name(name)
            .map_or(PLAIN, |s| s.name.as_str()),
    }
}

pub fn snippet_language(item: &snepit::model::Snippet) -> &'static str {
    effective_language(
        item.language.as_deref(),
        &item.title,
        item.tags.iter().map(String::as_str),
    )
}

/// Prefer the first recognized tag to the title extension. Don't guess from the body.
pub fn language<'a>(title: &'a str, tags: impl Iterator<Item = &'a str>) -> &'static str {
    tags.chain(title.rsplit_once('.').map(|(_, ext)| ext))
        .find_map(|hint| {
            let hint = hint.trim();
            if ["powershell", "pwsh", "ps1", "psm1", "psd1"]
                .iter()
                .any(|s| hint.eq_ignore_ascii_case(s))
            {
                return Some("PowerShell");
            }
            if hint.eq_ignore_ascii_case("toml") {
                return Some("TOML");
            }
            let token = if ["bash", "shell", "sh"]
                .iter()
                .any(|s| hint.eq_ignore_ascii_case(s))
            {
                "Bourne Again Shell (bash)"
            } else {
                hint
            };
            SYNTAXES
                .find_syntax_by_token(token)
                .map(|s| s.name.as_str())
        })
        .unwrap_or(PLAIN)
}

pub fn layout(ui: &egui::Ui, text: &str, language: &str) -> LayoutJob {
    if language == "PowerShell" {
        return powershell::layout(ui, text);
    }
    if language == "TOML" {
        return toml_layout(ui, text);
    }
    highlight(
        ui.ctx(),
        ui.style(),
        &CodeTheme::from_style(ui.style()),
        text,
        language,
    )
}

/// Keep list previews small without changing the source used by edit or copy.
pub fn preview(ui: &egui::Ui, item: &snepit::model::Snippet) -> LayoutJob {
    let text = item
        .body
        .lines()
        .take(5)
        .map(|line| line.chars().take(180).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    let mut job = layout(ui, &text, snippet_language(item));
    let mut font = egui::TextStyle::Monospace.resolve(ui.style());
    font.size *= 0.75;
    let (ink, amount) = if ui.visuals().dark_mode {
        (egui::Color32::WHITE, 0.25)
    } else {
        (egui::Color32::BLACK, 0.40)
    };
    for section in &mut job.sections {
        section.format.font_id = font.clone();
        section.format.color = section.format.color.lerp_to_gamma(ink, amount);
    }
    job.break_on_newline = true;
    job.wrap = Default::default(); // Keep each source line on one row; the painter clips at the frame.
    job
}

// Keep TOML highlighting even though it isn't in Syntect's default syntax set.
fn toml_layout(ui: &egui::Ui, text: &str) -> LayoutJob {
    use toml_parser::{Source, lexer::TokenKind};
    let mut job = LayoutJob::default();
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    for token in Source::new(text).lex() {
        let color = match token.kind() {
            TokenKind::Comment => ui.visuals().weak_text_color(),
            kind if kind.encoding().is_some() => ui.visuals().hyperlink_color,
            _ => ui.visuals().text_color(),
        };
        // Use contiguous slices, including a leading BOM if the lexer skipped it.
        let raw = &text[job.text.len()..token.span().end()];
        if !raw.is_empty() {
            job.append(raw, 0.0, egui::TextFormat::simple(font_id.clone(), color));
        }
    }
    job
}

pub fn editor(
    ui: &mut egui::Ui,
    id: egui::Id,
    text: &mut String,
    language: &str,
) -> egui::text_edit::TextEditOutput {
    let mut layouter = |ui: &egui::Ui, text: &str, width: f32| {
        let mut job = layout(ui, text, language);
        job.wrap.max_width = width;
        ui.fonts(|f| f.layout_job(job))
    };
    egui::TextEdit::multiline(text)
        .id(id)
        .code_editor()
        .lock_focus(false)
        .desired_rows(1)
        .min_size(egui::vec2(0.0, ui.available_height()))
        .desired_width(f32::INFINITY)
        .layouter(&mut layouter)
        .show(ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_override_extensions_and_prose_stays_plain() {
        assert_eq!(language("example.RS", ["work"].into_iter()), "Rust");
        assert_eq!(language("example.rs", [" PY "].into_iter()), "Python");
        assert_eq!(
            language("meeting notes.unknown", ["work"].into_iter()),
            PLAIN
        );
        assert_eq!(language("index.js", std::iter::empty()), "JavaScript");
        for tag in ["bash", "SH", " shell "] {
            assert_eq!(
                language("main.rs", [tag].into_iter()),
                "Bourne Again Shell (bash)"
            );
        }
        assert_eq!(
            language("deploy.SH", std::iter::empty()),
            "Bourne Again Shell (bash)"
        );
    }

    #[test]
    fn highlighting_colors_tokens_without_rewriting_content() {
        let ctx = egui::Context::default();
        let examples = [
            ("main.rs", "fn main() {\n\tlet s = \"λ\"; // comment\n}\n"),
            ("deploy.sh", "if true; then\n  echo \"$HOME\" # λ\nfi\n"),
            ("Cargo.toml", "\u{feff}name = \"λ\" # comment\r\n"),
            ("example.PS1", "$name = 'λ'\r\nGet-Item $name # comment\n"),
        ];
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for (title, text) in examples {
                    let job = layout(ui, text, language(title, std::iter::empty()));
                    assert_eq!(job.text, text);
                    assert!(
                        job.sections
                            .windows(2)
                            .any(|pair| pair[0].format.color != pair[1].format.color),
                        "{title}"
                    );
                }
                let plain = layout(ui, examples[1].1, PLAIN);
                assert!(
                    plain
                        .sections
                        .windows(2)
                        .all(|pair| pair[0].format.color == pair[1].format.color)
                );
            });
        });
    }
}
