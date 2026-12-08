use super::*;
use crate::editor::{Action, Editor};
use snepit::model::{Collection, Draft, Snippet};

#[test]
fn literal_unicode_matches_have_original_character_offsets() {
    let mut find = Find {
        query: "k.+".into(),
        ..Default::default()
    };
    let body = "🦊K.+ kX K.+";
    find.refresh(body);
    assert_eq!(find.hits, [1..4, 8..11]);
    for query in ["missing", ""] {
        find.query = query.into();
        find.refresh(body);
        assert!(find.hits.is_empty());
    }
}

#[test]
fn content_find_wraps_reveals_matches_and_closes_without_parking() {
    let draft = Draft::Snippet(
        None,
        Snippet {
            body: format!("éAB\n{}ab", "line\n".repeat(100)),
            ..Default::default()
        },
    );
    let mut form = Editor::new(draft.clone(), &Collection::default());
    let ctx = egui::Context::default();
    ctx.style_mut(|s| s.scroll_animation = egui::style::ScrollAnimation::none());
    let frame = |form: &mut Editor, events| {
        let mut action = None;
        let out = ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(850., 500.),
                )),
                ..Default::default()
            },
            |ctx| {
                action = form.show(ctx);
            },
        );
        (action, out)
    };
    let key = |key, modifiers| {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]
    };
    let none = Modifiers::NONE;
    frame(&mut form, vec![]);
    frame(&mut form, key(Key::F, Modifiers::CTRL));
    assert!(
        form.find.is_none(),
        "Ctrl+F in Title is not a content search"
    );
    let content = egui::Id::new("Content");
    ctx.memory_mut(|m| m.request_focus(content));
    frame(&mut form, key(Key::F, Modifiers::CTRL));
    frame(&mut form, vec![egui::Event::Text("Ab".into())]);
    assert_eq!(form.find.as_ref().unwrap().hits.len(), 2);
    for (mods, index) in [(Modifiers::SHIFT, 1), (none, 0), (none, 1)] {
        frame(&mut form, key(Key::Enter, mods));
        assert_eq!(form.find.as_ref().unwrap().current, index);
        frame(&mut form, vec![]); // Apply the scroll target before checking its painted position.
        let (_, out) = frame(&mut form, vec![]);
        let fill = ctx.style().visuals.selection.bg_fill.gamma_multiply(0.55);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == fill && s.clip_rect.contains(r.rect.center()))), "active hit must be visible");
    }
    assert!(frame(&mut form, key(Key::Escape, none)).0.is_none());
    assert!(form.find.is_none() && ctx.memory(|m| m.has_focus(content)));
    let selection = egui::TextEdit::load_state(&ctx, content)
        .unwrap()
        .cursor
        .char_range()
        .unwrap();
    assert_eq!(selection.sorted().map(|c| c.index), [504, 506]);
    assert_eq!(form.updated(), draft);
    assert!(matches!(
        frame(&mut form, key(Key::Escape, none)).0,
        Some(Action::Park)
    ));
}
