mod context;
mod find;
pub use context::ContextEditor;
use find::Find;

use super::code;
use eframe::egui::{self, Key};
use snepit::model::{Collection, Draft, parse_tags};

struct Field {
    text: String,
    ending: &'static str,
    editable: bool,
    multiline: bool,
    initial_state: Option<egui::text_edit::TextEditState>,
}

impl Field {
    fn new(raw: &str, multiline: bool) -> Self {
        let ending = if raw.contains("\r\n") { "\r\n" } else if raw.contains('\r') { "\r" } else { "\n" };
        let text = raw.replace("\r\n", "\n").replace('\r', "\n");
        let editable = text.replace('\n', ending) == raw && valid(&text, multiline);
        Self { text, ending, editable, multiline, initial_state: Some(Default::default()) }
    }

    fn widget_id(&mut self, ctx: &egui::Context, name: &'static str) -> egui::Id {
        let id = egui::Id::new(name);
        // egui keys undo history by widget ID. Reuse the ID for focus, not the previous form's text.
        if let Some(state) = self.initial_state.take() { state.store(ctx, id); }
        id
    }

    fn show(&mut self, ui: &mut egui::Ui, name: &'static str) {
        ui.label(name);
        self.input(ui, name);
    }

    fn input(&mut self, ui: &mut egui::Ui, name: &'static str) {
        if !self.editable {
            ui.weak("Read-only: stored line endings or control characters cannot be represented.");
            return;
        }
        let id = self.widget_id(ui.ctx(), name);
        let widget = if self.multiline {
            egui::TextEdit::multiline(&mut self.text).desired_rows(5)
        } else {
            egui::TextEdit::singleline(&mut self.text)
        };
        ui.add(widget.id(id).desired_width(f32::INFINITY));
    }

    fn show_content(&mut self, ui: &mut egui::Ui, language: &str, find: Option<&mut Find>) {
        if self.editable {
            let id = self.widget_id(ui.ctx(), "Content");
            let out = code::editor(ui, id, &mut self.text, language);
            if let Some(find) = find { find.mark(ui, out, &self.text); }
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
    parent_path: Option<(String, Field)>,
    title: Field,
    body: Field,
    notes: Field,
    tags: Field,
    language: Option<String>,
    find: Option<Find>,
    language_search: String,
    searching: bool,
    expand_on_copy: bool,
    focus_title: Option<InitialFocus>,
    rejected: bool,
}

impl Editor {
    pub fn new(draft: Draft, data: &Collection) -> Self {
        let capture = matches!(draft, Draft::Snippet(None, _));
        let mut form = Self::resume(draft, data);
        if capture { form.focus_title = Some(InitialFocus::SelectAll); }
        form
    }

    pub fn resume(draft: Draft, data: &Collection) -> Self {
        let (title, notes, body, tags, language) = match &draft {
            Draft::Snippet(_, s) => (&s.title, &s.notes, s.body.as_str(), s.tags.iter().cloned().collect::<Vec<_>>().join(", "), s.language.clone()),
            Draft::Project(_, p, _) => (&p.title, &p.notes, "", String::new(), None),
        };
        Self {
            title: Field::new(title, false), notes: Field::new(notes, true),
            body: Field::new(body, true), tags: Field::new(&tags, false),
            expand_on_copy: matches!(&draft, Draft::Snippet(_, s) if s.expand_on_copy),
            parent_path: draft.parent_path(data).map(|path| { let field = Field::new(&path, false); (path, field) }),
            original: draft, language, find: None, language_search: String::new(), searching: false, focus_title: Some(InitialFocus::Cursor), rejected: false,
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
            let state = self.title.initial_state.get_or_insert_default();
            state.cursor.set_char_range(Some(match focus {
                InitialFocus::SelectAll => CCursorRange::two(CCursor::new(0), end),
                _ => CCursorRange::one(end),
            }));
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
            Draft::Project(_, p, path) => {
                self.title.apply(&mut p.title);
                self.notes.apply(&mut p.notes);
                if let Some((initial, field)) = &self.parent_path && field.editable && field.text != *initial {
                    *path = Some(field.text.clone());
                }
            }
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

    fn snippet_fields(&mut self, ui: &mut egui::Ui, id: Option<snepit::model::Id>) {
        self.show_title(ui);
        self.tags.show(ui, "Tags (comma-separated)");
        ui.horizontal(|ui| self.snippet_options(ui));
        let language = code::effective_language(self.language.as_deref(), &self.title.text, self.tags.text.split(','));
        ui.label(format!("Content · {}", code::language_label(language))).on_hover_text("Find in content: Ctrl+F");
        if let Some(find) = &mut self.find && find.bar(ui, &self.body.text) {
            Find::close(&mut self.find, ui.ctx());
        }

        // Reserve the Notes label and up to five rows before sizing Content.
        let row = ui.text_style_height(&egui::TextStyle::Body);
        let gap = ui.spacing().item_spacing.y;
        let fields = (ui.available_height() - row - 2.0 * gap).max(0.0);
        let notes_height = (fields / 3.0).min(5.0 * row + gap * 2.0);
        let area = |field| egui::ScrollArea::vertical().id_salt((field, id))
            .min_scrolled_height(0.0).auto_shrink([false, false]);
        area("snippet content").max_height(fields - notes_height)
            .show(ui, |ui| self.body.show_content(ui, language, self.find.as_mut()));
        ui.label("Notes");
        area("snippet notes").show(ui, |ui| self.notes.input(ui, "Notes"));
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        if matches!(self.original, Draft::Snippet(..)) && self.body.editable && !ctx.memory(|m| m.any_popup_open()) {
            Find::shortcuts(&mut self.find, ctx);
        }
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
        self.panel(ctx, true).or(action)
    }

    pub fn show_inactive(&mut self, ctx: &egui::Context) { self.panel(ctx, false); }

    fn panel(&mut self, ctx: &egui::Context, enabled: bool) -> Option<Action> {
        let mut action = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            if !enabled { ui.disable(); }
            ui.heading(if matches!(self.original, Draft::Snippet(..)) { "Snippet editor" } else { "Project editor" });
            ui.horizontal(|ui| {
                if ui.button("Save (Ctrl+S)").clicked() { action = Some(Action::Save); }
                if ui.button("Back / park changes (Esc)").clicked() { action = Some(Action::Park); }
                if let Draft::Project(Some(id), _, _) = &self.original && ui.button("Archive / unarchive project…").clicked() {
                    action = Some(Action::ProjectArchive(*id));
                }
            });
            if self.rejected { ui.label("Paste rejected: unsupported control character or multiline text in a single-line field."); }
            ui.separator();
            if let Draft::Snippet(id, _) = self.original {
                self.snippet_fields(ui, id);
            } else {
                egui::ScrollArea::vertical().id_salt("project editor").show(ui, |ui| {
                    self.show_title(ui);
                    if let Some((_, field)) = &mut self.parent_path {
                        field.show(ui, "Parent path (existing project; blank for root)");
                    }
                    self.notes.show(ui, "Notes");
                });
            }
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snippet_tags_appear_between_title_and_content() {
        let ctx = egui::Context::default();
        let mut form = Editor::new(Draft::Snippet(None, Default::default()), &Collection::default());
        let _ = ctx.run(Default::default(), |ctx| { form.show(ctx); });
        let rect = |name: &str| ctx.read_response(egui::Id::new(name)).unwrap().rect;
        let tags = rect("Tags (comma-separated)");
        assert!(rect("Title").bottom() <= tags.top());
        assert!(tags.bottom() <= rect("Content").top());
    }

    #[test]
    fn resizing_an_empty_snippet_gives_extra_height_to_content() {
        let ctx = egui::Context::default();
        let mut form = Editor::new(Draft::Snippet(None, Default::default()), &Collection::default());
        let mut layout = |height| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850.0, height))),
                ..Default::default()
            };
            for _ in 0..2 { let _ = ctx.run(input.clone(), |ctx| { form.show(ctx); }); }
            let rect = |name| ctx.read_response(egui::Id::new(name)).unwrap().interact_rect;
            let notes = rect("Notes");
            assert!(notes.height() > 20.0 && notes.bottom() <= height);
            assert!(rect("Content").bottom() < notes.top());
            rect("Content").height()
        };
        let small = layout(500.0);
        let large = layout(800.0);
        assert!(large > small + 250.0, "content height: {small} -> {large}");
    }

    #[test]
    fn snippet_options_survive_parking_and_saving_without_overwriting_language_tags() {
        use snepit::{model::{Collection, Snippet}, template::CopyMode};
        let mut data = Collection::default();
        let id = data.add_snippet(Snippet { tags: parse_tags("work, rust"), ..Default::default() });
        let mut form = Editor::new(Draft::Snippet(Some(id), data.snippets[&id].clone()), &data);
        assert!(!form.changed());
        form.expand_on_copy = true;
        form.language = Some(code::PLAIN.into());
        let mut resumed = Editor::new(form.updated(), &data);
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
    fn project_parent_path_validates_edits_and_preserves_untouched_live_parent() {
        use snepit::model::Project;
        let mut data = Collection::default();
        let mut project = |name: &str| data.add_project(Project { title: name.into(), ..Default::default() });
        let item = project("Move me");
        let dest = project("Work");
        let archived = project("Old");
        project("Duplicate");
        project("Duplicate");
        data.projects.get_mut(&archived).unwrap().archived = true;
        let mut form = Editor::new(Draft::Project(Some(item), data.projects[&item].clone(), None), &data);
        for (path, error) in [("Missing", "not found"), ("Old", "archived"), ("Duplicate", "Ambiguous")] {
            form.parent_path.as_mut().unwrap().1.text = path.into();
            assert!(data.apply_draft(form.updated()).unwrap_err().to_string().contains(error));
            assert_eq!(data.projects[&item].parent, None);
        }
        form.parent_path.as_mut().unwrap().1.text = "Work".into();
        data.apply_draft(form.updated()).unwrap();
        let old_json = serde_json::json!({"Project": [item, data.projects[&item]]});
        let legacy: Draft = serde_json::from_value(old_json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&legacy).unwrap(), old_json);
        let mut resumed = Editor::resume(legacy, &data);
        assert_eq!(resumed.parent_path.as_ref().unwrap().1.text, "Work");
        assert_eq!(data.projects[&item].parent, Some(dest));
        data.projects.get_mut(&item).unwrap().parent = None;
        resumed.notes.text = "Only notes changed".into();
        data.apply_draft(resumed.updated()).unwrap();
        assert_eq!(data.projects[&item].parent, None);
    }

    #[test]
    fn capture_form_accepts_a_title_but_rejects_multiline_title_paste() {
        let ctx = egui::Context::default();
        let item = snepit::model::Snippet { title: snepit::capture::default_title(), ..Default::default() };
        let mut form = Editor::new(Draft::Snippet(None, item), &Collection::default());
        for events in [vec![], vec![egui::Event::Paste("Example".into())], vec![egui::Event::Paste("a\nb".into())]] {
            let input = egui::RawInput { events, ..Default::default() };
            let _ = ctx.run(input, |ctx| { form.show(ctx); });
        }
        let Draft::Snippet(None, item) = form.updated() else { panic!("expected a capture form") };
        assert_eq!(item.title, "Example");
        assert!(form.rejected);

        // A parked, not-yet-saved capture is not a fresh capture.
        let mut resumed = Editor::resume(form.updated(), &Collection::default());
        for events in [vec![], vec![egui::Event::Text("!".into())]] {
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| { resumed.show(ctx); });
        }
        assert_eq!(resumed.title.text, "Example!");
    }

    #[test]
    fn content_undo_and_redo_stop_at_the_current_form() {
        let ctx = egui::Context::default();
        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let frame = |form: &mut Editor, events: Vec<egui::Event>| {
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| { form.show(ctx); });
        };
        let key = |key| egui::Event::Key { key, modifiers: ctrl, physical_key: None, pressed: true, repeat: false };
        for body in ["first", "second"] {
            let id = snepit::model::Id::new_v4();
            let draft = Draft::Snippet(Some(id), snepit::model::Snippet { body: body.into(), ..Default::default() });
            let mut form = Editor::new(draft, &Collection::default());
            frame(&mut form, vec![]);
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("Content")));
            frame(&mut form, vec![key(Key::Z)]);
            assert_eq!(form.body.text, body, "opening a snippet must start a fresh undo stack");
            frame(&mut form, vec![egui::Event::Text("!".into())]);
            let edited = form.body.text.clone();
            assert_ne!(edited, body);
            frame(&mut form, vec![key(Key::Z)]);
            assert_eq!(form.body.text, body);
            frame(&mut form, vec![key(Key::Y)]);
            assert_eq!(form.body.text, edited);
        }
    }

    #[test]
    fn existing_forms_accept_typing_and_keep_save_and_back_shortcuts() {
        let id = snepit::model::Id::new_v4();
        for draft in [Draft::Snippet(Some(id), Default::default()), Draft::Project(Some(id), Default::default(), None)] {
            let ctx = egui::Context::default();
            let mut form = Editor::new(draft, &Collection::default());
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
                Draft::Project(_, p, _) => assert_eq!(p.title, "i"),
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
