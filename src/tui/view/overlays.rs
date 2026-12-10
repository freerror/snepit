use crate::tui::{
    edit::{Editor, Field},
    line,
    modal::{Confirm, Modal, Picker, PickerKind, Preview, Target},
    mouse::Pointer,
    safe,
};
use ratatui::{
    Frame,
    layout::{Constraint as C, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Clear, List, ListItem, Paragraph, Wrap},
};

pub fn draw(frame: &mut Frame<'_>, modal: &mut Modal, body: Rect, pointer: &mut Pointer) -> Rect {
    let area = body.inner(ratatui::layout::Margin {
        horizontal: 2,
        vertical: 0,
    });
    match modal {
        Modal::SyncSettings(form) => {
            form.draw(frame, centered(area, 13));
            for field in &form.fields { pointer.register(field.rect); }
        }
        Modal::Merge(merge) => merge.draw(frame, area),
        Modal::LoadingDeletedSnippets => {
            let rect = centered(area, 3);
            frame.render_widget(Clear, rect);
            frame.render_widget(
                Paragraph::new("Loading deleted snippets…  Esc cancel").block(Block::bordered()),
                rect,
            );
        }
        Modal::Fill(fill) => {
            fill.draw(frame, area);
            pointer.register(fill.field.rect);
        }
        Modal::Editor(editor) => {
            draw_editor(frame, editor, area);
            for field in &editor.fields {
                pointer.register(field.rect);
            }
        }
        Modal::Picker(picker) => {
            let area = if matches!(picker.kind, PickerKind::MoveSnippets(_)) {
                let width = area.width.min(72);
                let rect = centered(area, 16);
                Rect::new(rect.x + (rect.width - width) / 2, rect.y, width, rect.height)
            } else {
                area
            };
            let items = draw_picker(frame, picker, area);
            pointer.register(picker.query.rect);
            pointer.register(items);
        }
        Modal::Preview(preview) => return draw_preview(frame, preview, area, pointer),
        Modal::Prompt(_, field) => {
            let rect = centered(area, 4);
            let [input, hint] = Layout::vertical([C::Length(3), C::Length(1)]).areas(rect);
            frame.render_widget(Clear, rect);
            draw_field(frame, field, input, true);
            pointer.register(input);
            frame.render_widget(Line::from(" Enter apply  ·  Esc cancel"), hint);
        }
        Modal::Confirm(message, action) => draw_confirm(frame, centered(area, 7), message, action),
    }
    Rect::ZERO
}

fn draw_confirm(frame: &mut Frame<'_>, area: Rect, message: &str, action: &Confirm) {
    let border = Block::bordered().title(" Confirm ");
    let [body, keys] = Layout::vertical([C::Min(1), C::Length(1)]).areas(border.inner(area));
    frame.render_widget(Clear, area);
    frame.render_widget(border, area);
    frame.render_widget(Line::from("[y] confirm   [Esc/n] cancel"), keys);
    let question = match action {
        Confirm::Delete(Target::Project(_)) => {
            "Delete project and ALL its subprojects and snippets?"
        }
        Confirm::RecoverProject(_) => "Recover project and its contents as a new revision?",
        _ => {
            frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: true }), body);
            return;
        }
    };
    let [warning, path, hint] =
        Layout::vertical([C::Length(1), C::Length(1), C::Fill(1)]).areas(body);
    frame.render_widget(Line::from(question), warning);
    draw_path(frame, path, message);
    if matches!(action, Confirm::Delete(_)) {
        frame.render_widget(Line::from("Recover with w then R."), hint);
    }
}

// Keep the leaf visible when a long ancestor path does not fit on one row.
fn draw_path(frame: &mut Frame<'_>, area: Rect, path: &str) {
    let path = Line::from(path);
    if path.width() <= usize::from(area.width) {
        frame.render_widget(path, area);
    } else {
        let [ellipsis, suffix] = Layout::horizontal([C::Length(1), C::Fill(1)]).areas(area);
        frame.render_widget(Line::from("…"), ellipsis);
        frame.render_widget(path.right_aligned(), suffix);
    }
}

fn centered(area: Rect, height: u16) -> Rect {
    let height = height.min(area.height);
    Rect::new(
        area.x,
        area.y + (area.height - height) / 2,
        area.width,
        height,
    )
}

pub(in crate::tui) fn draw_field(frame: &mut Frame<'_>, field: &mut Field, area: Rect, selected: bool) {
    let border = if selected {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default()
    };
    let cursor = if selected {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default()
    };
    let access = if field.read_only { " (read-only)" } else { "" };
    field.rect = area;
    field.text.set_cursor_style(cursor);
    field.text.set_block(
        Block::bordered()
            .title(format!(" {}{access} ", field.label))
            .border_style(border),
    );
    frame.render_widget(&field.text, area);
}

fn draw_editor(frame: &mut Frame<'_>, editor: &mut Editor, area: Rect) {
    frame.render_widget(Clear, area);
    let [header, fields] = Layout::vertical([C::Length(1), C::Min(0)]).areas(area);
    let title = if editor.insert {
        " INSERT · Ctrl+s save · Ctrl+x discard · Tab fields · Esc normal "
    } else {
        " NORMAL · i insert · Ctrl+s save · Ctrl+x discard · Esc back "
    };
    let title = match editor.expand_on_copy {
        Some(enabled) => format!(
            " [{}] Template (Ctrl+t) ·{title}",
            if enabled { 'x' } else { ' ' }
        ),
        None => title.to_owned(),
    };
    frame.render_widget(
        Line::styled(title, Style::default().fg(Color::Cyan)),
        header,
    );
    let constraints = editor.fields.iter().map(|field| {
        if field.multiline {
            C::Fill(1)
        } else {
            C::Length(3)
        }
    });
    let rects = Layout::vertical(constraints).split(fields);
    for (i, (field, rect)) in editor.fields.iter_mut().zip(rects.iter()).enumerate() {
        draw_field(frame, field, *rect, i == editor.index);
    }
}

fn draw_picker(frame: &mut Frame<'_>, picker: &mut Picker, area: Rect) -> Rect {
    frame.render_widget(Clear, area);
    let [search, items, hint] =
        Layout::vertical([C::Length(3), C::Min(1), C::Length(1)]).areas(area);
    draw_field(frame, &mut picker.query, search, picker.searching);
    let entries: Vec<_> = picker
        .visible
        .iter()
        .map(|i| ListItem::new(line(&picker.choices[*i].0)))
        .collect();
    let border = Block::bordered().title(format!(" {} ", picker.title));
    if entries.is_empty() {
        frame.render_widget(Paragraph::new("No matches").block(border), items);
    } else {
        frame.render_stateful_widget(
            List::new(entries)
                .block(border)
                .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
            items,
            &mut picker.list,
        );
    }
    frame.render_widget(
        Line::from(if picker.searching {
            " Enter or Esc: leave filter input"
        } else {
            " / filter · j/k move · Enter select · Esc close"
        }),
        hint,
    );
    items
}

fn draw_preview(
    frame: &mut Frame<'_>,
    preview: &mut Preview,
    area: Rect,
    pointer: &mut Pointer,
) -> Rect {
    frame.render_widget(Clear, area);
    let [body, footer] = Layout::vertical([C::Min(1), C::Length(1)]).areas(area);
    pointer.register(body);
    preview.visible_rows = body.height.saturating_sub(2).max(1);
    let displayed = safe(&preview.body).replace('\t', "    ");
    let max = displayed
        .split('\n')
        .count()
        .saturating_sub(usize::from(preview.visible_rows));
    preview.row = usize::from(preview.row).min(max) as u16;
    frame.render_widget(
        Paragraph::new(displayed)
            .block(Block::bordered())
            .scroll((preview.row, preview.col)),
        body,
    );
    frame.render_widget(
        Line::from(" j/k scroll  ·  h/l pan  ·  gg/G ends  ·  y copy  ·  Esc close"),
        footer,
    );
    let button = super::draw_copy(frame, body);
    let left = body.x + 1;
    let title = Rect::new(left, body.y, button.x - left, 1);
    frame.render_widget(Line::from(format!(" {} ", preview.title)), title);
    button
}
