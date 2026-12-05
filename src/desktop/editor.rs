use eframe::egui::{self, Key};
use snepit::model::{Draft, parse_tags};

struct Field {
    text: String,
    ending: &'static str,
    editable: bool,
    multiline: bool,
}

impl Field {
    fn new(raw: &str, multiline: bool) -> Self {
        let ending = if raw.contains("\r\n") { "\r\n" } else if raw.contains('\r') { "\r" } else { "\n" };
        let text = raw.replace("\r\n", "\n").replace('\r', "\n");
        let editable = text.replace('\n', ending) == raw && valid(&text, multiline);
        Self { text, ending, editable, multiline }
    }

    fn show(&mut self, ui: &mut egui::Ui, name: &'static str, insert: bool, focus: bool) {
        ui.label(name);
        if !self.editable {
            ui.weak("Read-only: stored line endings or control characters cannot be represented.");
            return;
        }
        let widget = if self.multiline {
            egui::TextEdit::multiline(&mut self.text).code_editor().desired_rows(5)
        } else {
            egui::TextEdit::singleline(&mut self.text)
        };
        let response = ui.add_enabled(insert, widget.id(egui::Id::new(name)).desired_width(f32::INFINITY));
        if focus && insert { response.request_focus(); }
    }

    fn show_content(&mut self, ui: &mut egui::Ui, language: &str, insert: bool) {
        ui.label(format!("Content · {language}"))
            .on_hover_text("Highlighting uses a Rust, Python, C/C++, or TOML tag, or the title’s file extension.");
        if self.editable {
            super::code::editor(ui, &mut self.text, language, insert);
        } else {
            ui.weak("Read-only: stored line endings or control characters cannot be represented.");
        }
    }

    fn apply(&self, target: &mut String) {
        if self.editable { *target = self.text.replace('\n', self.ending); }
    }
}

fn valid(s: &str, multiline: bool) -> bool {
    !s.chars().any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\t')))
}

pub enum Action { Save, Park }

pub struct Editor {
    original: Draft,
    title: Field,
    body: Field,
    notes: Field,
    tags: Field,
    insert: bool,
    focus_title: bool,
    rejected: bool,
}

impl Editor {
    pub fn new(draft: Draft, insert: bool) -> Self {
        let (title, notes, body, tags) = match &draft {
            Draft::Snippet(_, s) => (&s.title, &s.notes, s.body.as_str(), s.tags.iter().cloned().collect::<Vec<_>>().join(", ")),
            Draft::Project(_, p) => (&p.title, &p.notes, "", String::new()),
        };
        Self {
            title: Field::new(title, false), notes: Field::new(notes, true),
            body: Field::new(body, true), tags: Field::new(&tags, false),
            original: draft, insert, focus_title: insert, rejected: false,
        }
    }

    pub fn updated(&self) -> Draft {
        let mut draft = self.original.clone();
        match &mut draft {
            Draft::Snippet(_, s) => {
                self.title.apply(&mut s.title);
                self.body.apply(&mut s.body);
                self.notes.apply(&mut s.notes);
                if self.tags.editable && self.tags.text != s.tags.iter().cloned().collect::<Vec<_>>().join(", ") {
                    s.tags = parse_tags(&self.tags.text);
                }
            }
            Draft::Project(_, p) => { self.title.apply(&mut p.title); self.notes.apply(&mut p.notes); }
        }
        draft
    }

    pub fn changed(&self) -> bool { self.updated() != self.original }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        let focus = ctx.memory(|m| m.focused());
        let multiline = ["Content", "Notes"].iter().any(|id| Some(egui::Id::new(*id)) == focus);
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::CTRL, Key::S) { action = Some(Action::Save); }
            if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                if self.insert { self.insert = false; } else { action = Some(Action::Park); }
            } else if !self.insert && i.consume_key(egui::Modifiers::NONE, Key::I) {
                self.insert = true;
                self.focus_title = true;
                // The same keypress must not also insert a literal i.
                i.events.retain(|e| !matches!(e, egui::Event::Text(s) if s == "i"));
            }
            i.events.retain_mut(|e| {
                if let egui::Event::Paste(s) = e {
                    let normalized = s.replace("\r\n", "\n").replace('\r', "\n");
                    if !valid(&normalized, multiline) { self.rejected = true; return false; }
                    *s = normalized;
                }
                true
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(if matches!(self.original, Draft::Snippet(..)) { "Snippet editor" } else { "Project editor" });
            ui.horizontal(|ui| {
                if ui.selectable_label(self.insert, "Insert (i)").clicked() { self.insert = true; self.focus_title = true; }
                if ui.button("Save (Ctrl+S)").clicked() { action = Some(Action::Save); }
                if ui.button("Back / park changes").clicked() { action = Some(Action::Park); }
            });
            ui.weak(if self.insert { "Insert mode · Esc leaves insert" } else { "Normal mode · i to edit · Esc to return" });
            if self.rejected { ui.label("Paste rejected: unsupported control character or multiline text in a single-line field."); }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.title.show(ui, "Title", self.insert, self.focus_title);
                self.focus_title = false;
                if matches!(self.original, Draft::Snippet(..)) {
                    let language = super::code::language(&self.title.text, self.tags.text.split(','));
                    self.body.show_content(ui, language, self.insert);
                    self.tags.show(ui, "Tags (comma-separated)", self.insert, false);
                }
                self.notes.show(ui, "Notes", self.insert, false);
            });
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_form_accepts_a_title_but_rejects_multiline_title_paste() {
        let ctx = egui::Context::default();
        let mut form = Editor::new(Draft::Snippet(None, Default::default()), true);
        for events in [vec![], vec![egui::Event::Paste("Example".into())], vec![egui::Event::Paste("a\nb".into())]] {
            let input = egui::RawInput { events, ..Default::default() };
            let _ = ctx.run(input, |ctx| { form.show(ctx); });
        }
        let Draft::Snippet(None, item) = form.updated() else { panic!("expected a capture form") };
        assert_eq!(item.title, "Example");
        assert!(form.rejected);
    }

    #[test]
    fn editable_fields_keep_their_delimiter_and_opaque_fields_are_untouched() {
        for ending in ["\r\n", "\r", "\n"] {
            let mut field = Field::new(&format!("x{ending}"), true);
            assert!(field.editable);
            field.text.push_str("\ty\n");
            let mut result = String::new();
            field.apply(&mut result);
            assert_eq!(result, format!("x{ending}\ty{ending}"));
        }
        for raw in ["a\r\nb\n", "x\0y"] {
            let field = Field::new(raw, true);
            assert!(!field.editable);
            let mut result = raw.to_owned();
            field.apply(&mut result);
            assert_eq!(result, raw);
        }
    }
}
