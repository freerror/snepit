mod context;
pub use context::ContextEditor;

use super::code;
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

    fn show(&mut self, ui: &mut egui::Ui, name: &'static str) {
        ui.label(name);
        if !self.editable {
            ui.weak("Read-only: stored line endings or control characters cannot be represented.");
            return;
        }
        let widget = if self.multiline {
            egui::TextEdit::multiline(&mut self.text).desired_rows(5)
        } else {
            egui::TextEdit::singleline(&mut self.text)
        };
        ui.add(widget.id(egui::Id::new(name)).desired_width(f32::INFINITY));
    }

    fn show_content(&mut self, ui: &mut egui::Ui, language: &str) {
        ui.label(format!("Content · {}", code::language_label(language)));
        if self.editable {
            super::code::editor(ui, &mut self.text, language);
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

pub enum Action { Save, Park, ProjectArchive(snepit::model::Id) }

enum InitialFocus { Cursor, SelectAll, Notes }

pub struct Editor {
    original: Draft,
    title: Field,
    body: Field,
    notes: Field,
    tags: Field,
    language: Option<String>,
    language_search: String,
    searching: bool,
    expand_on_copy: bool,
    focus_title: Option<InitialFocus>,
    rejected: bool,
}

impl Editor {
    pub fn new(draft: Draft) -> Self {
        let capture = matches!(draft, Draft::Snippet(None, _));
        let mut form = Self::resume(draft);
        if capture { form.focus_title = Some(InitialFocus::SelectAll); }
        form
    }

    pub fn resume(draft: Draft) -> Self {
        let (title, notes, body, tags, language) = match &draft {
            Draft::Snippet(_, s) => (&s.title, &s.notes, s.body.as_str(), s.tags.iter().cloned().collect::<Vec<_>>().join(", "), s.language.clone()),
            Draft::Project(_, p) => (&p.title, &p.notes, "", String::new(), None),
        };
        Self {
            title: Field::new(title, false), notes: Field::new(notes, true),
            body: Field::new(body, true), tags: Field::new(&tags, false),
            expand_on_copy: matches!(&draft, Draft::Snippet(_, s) if s.expand_on_copy),
            original: draft, language, language_search: String::new(), searching: false, focus_title: Some(InitialFocus::Cursor), rejected: false,
        }
    }

    fn show_title(&mut self, ui: &mut egui::Ui) {
        if matches!(self.focus_title, Some(InitialFocus::Notes)) {
            self.focus_title = None;
            ui.memory_mut(|m| m.request_focus(egui::Id::new("Notes")));
        } else if let Some(focus) = self.focus_title.take() && self.title.editable {
            use egui::text::{CCursor, CCursorRange};
            let id = egui::Id::new("Title");
            let end = CCursor::new(self.title.text.chars().count());
            let mut state = egui::text_edit::TextEditState::default();
            state.cursor.set_char_range(Some(match focus {
                InitialFocus::SelectAll => CCursorRange::two(CCursor::new(0), end),
                _ => CCursorRange::one(end),
            }));
            state.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
        }
        self.title.show(ui, "Title");
    }

    pub fn focus_notes(&mut self) { self.focus_title = Some(InitialFocus::Notes); }

    pub fn updated(&self) -> Draft {
        let mut draft = self.original.clone();
        match &mut draft {
            Draft::Snippet(_, s) => {
                self.title.apply(&mut s.title);
                self.body.apply(&mut s.body);
                s.expand_on_copy = self.expand_on_copy;
                s.language.clone_from(&self.language);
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

    fn snippet_options(&mut self, ui: &mut egui::Ui) {
        let label = ui.label("Language");
        let popup = egui::ComboBox::from_id_salt("snippet-language")
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .selected_text(self.language.as_deref().map_or("Auto", code::language_label))
            .show_ui(ui, |ui| {
                let search = ui.add(egui::TextEdit::singleline(&mut self.language_search).hint_text("Find language…").desired_width(160.0));
                if !self.searching { search.request_focus(); }
                let query = self.language_search.trim().to_lowercase();
                let mut enter = search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let mut found = false;
                for name in std::iter::once(None).chain(code::LANGUAGES.iter().copied().map(Some)) {
                    let display = name.map_or("Auto", code::language_label);
                    if !display.to_lowercase().contains(&query) { continue; }
                    found = true;
                    if ui.selectable_label(self.language.as_deref() == name, display).clicked() || std::mem::take(&mut enter) {
                        self.language = name.map(str::to_owned);
                        ui.memory_mut(|m| m.close_popup());
                        break;
                    }
                }
                if !found { ui.weak("No matching languages"); }
            });
        self.searching = popup.inner.is_some();
        if !self.searching { self.language_search.clear(); }
        popup.response.labelled_by(label.id);
        ui.add(egui::Separator::default().vertical().spacing(4.0));
        ui.checkbox(&mut self.expand_on_copy, "Template")
            .on_hover_text("Expand the snippet when copying. See Help → Snippet templates for examples.");
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        let focus = ctx.memory(|m| m.focused());
        let multiline = ["Content", "Notes"].iter().any(|id| Some(egui::Id::new(*id)) == focus);
        let popup_open = ctx.memory(|m| m.any_popup_open());
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::CTRL, Key::S) { action = Some(Action::Save); }
            if !popup_open && i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                action = Some(Action::Park);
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
                if ui.button("Save (Ctrl+S)").clicked() { action = Some(Action::Save); }
                if ui.button("Back / park changes (Esc)").clicked() { action = Some(Action::Park); }
                if let Draft::Project(Some(id), _) = &self.original && ui.button("Archive / unarchive project…").clicked() {
                    action = Some(Action::ProjectArchive(*id));
                }
            });
            if self.rejected { ui.label("Paste rejected: unsupported control character or multiline text in a single-line field."); }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.show_title(ui);
                if matches!(self.original, Draft::Snippet(..)) {
                    ui.horizontal(|ui| self.snippet_options(ui));
                    let language = code::effective_language(self.language.as_deref(), &self.title.text, self.tags.text.split(','));
                    self.body.show_content(ui, language);
                    self.tags.show(ui, "Tags (comma-separated)");
                }
                self.notes.show(ui, "Notes");
            });
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snippet_options_survive_parking_and_saving_without_overwriting_language_tags() {
        use snepit::{model::{Collection, Snippet}, template::CopyMode};
        let mut data = Collection::default();
        let id = data.add_snippet(Snippet { tags: parse_tags("work, rust"), ..Default::default() });
        let mut form = Editor::new(Draft::Snippet(Some(id), data.snippets[&id].clone()));
        assert!(!form.changed());
        form.expand_on_copy = true;
        form.language = Some(code::PLAIN.into());
        let mut resumed = Editor::new(form.updated());
        data.apply_draft(resumed.updated()).unwrap();
        let item = &data.snippets[&id];
        assert!(matches!(CopyMode::for_snippet(id, item), CopyMode::Template(_)));
        assert_eq!(code::snippet_language(item), code::PLAIN);
        assert_eq!(item.tags, parse_tags("rust, work"));
        resumed.tags.text = "rust, template, work".into();
        resumed.expand_on_copy = false;
        resumed.language = None;
        data.apply_draft(resumed.updated()).unwrap();
        let item = &data.snippets[&id];
        assert_eq!(item.tags, parse_tags("rust, template, work"));
        assert!(matches!(CopyMode::for_snippet(id, item), CopyMode::Literal));
        assert_eq!(code::snippet_language(item), "Rust");
    }

    #[test]
    fn capture_form_accepts_a_title_but_rejects_multiline_title_paste() {
        let ctx = egui::Context::default();
        let item = snepit::model::Snippet { title: snepit::capture::default_title(), ..Default::default() };
        let mut form = Editor::new(Draft::Snippet(None, item));
        for events in [vec![], vec![egui::Event::Paste("Example".into())], vec![egui::Event::Paste("a\nb".into())]] {
            let input = egui::RawInput { events, ..Default::default() };
            let _ = ctx.run(input, |ctx| { form.show(ctx); });
        }
        let Draft::Snippet(None, item) = form.updated() else { panic!("expected a capture form") };
        assert_eq!(item.title, "Example");
        assert!(form.rejected);

        // A parked, not-yet-saved capture is not a fresh capture.
        let mut resumed = Editor::resume(form.updated());
        for events in [vec![], vec![egui::Event::Text("!".into())]] {
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| { resumed.show(ctx); });
        }
        assert_eq!(resumed.title.text, "Example!");
    }

    #[test]
    fn existing_forms_accept_typing_and_keep_save_and_back_shortcuts() {
        for draft in [Draft::Snippet(Some(1), Default::default()), Draft::Project(Some(2), Default::default())] {
            let ctx = egui::Context::default();
            let mut form = Editor::new(draft);
            let mut frame = |events, modifiers| {
                let mut action = None;
                let _ = ctx.run(egui::RawInput { events, modifiers, ..Default::default() }, |ctx| { action = form.show(ctx); });
                action
            };
            let key = |key, modifiers| egui::Event::Key { key, modifiers, physical_key: None, pressed: true, repeat: false };
            let none = egui::Modifiers::NONE;
            assert!(frame(vec![], none).is_none());
            assert!(frame(vec![key(Key::I, none), egui::Event::Text("i".into())], none).is_none());
            let ctrl = egui::Modifiers::CTRL;
            assert!(matches!(frame(vec![key(Key::S, ctrl)], ctrl), Some(Action::Save)));
            assert!(matches!(frame(vec![key(Key::Escape, none)], none), Some(Action::Park)));
            match form.updated() {
                Draft::Snippet(_, s) => assert_eq!(s.title, "i"),
                Draft::Project(_, p) => assert_eq!(p.title, "i"),
            }
        }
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
