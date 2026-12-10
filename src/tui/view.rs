pub(super) mod overlays;

use super::{
    App,
    app::{Nav, Pane},
    labels::{date, tags, version_label},
    line,
};
use ratatui::{
    Frame,
    layout::{Constraint as C, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, List, ListItem, Paragraph, Wrap},
};
use snepit::query::{Sort, fuzzy};

pub fn usable(area: Rect) -> bool {
    area.width >= 60 && area.height >= 20
}

pub fn draw(frame: &mut Frame<'_>, app: &mut App) {
    app.copy_button = Rect::ZERO;
    app.pointer.regions.clear();
    let area = frame.area();
    if !usable(area) {
        app.lists = [Rect::ZERO; 3];
        frame.render_widget(
            Paragraph::new("Resize to at least 60×20 to continue.\nq quits from normal mode.")
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }
    let [header, body, footer] =
        Layout::vertical([C::Length(2), C::Min(1), C::Length(2)]).areas(area);
    draw_header(frame, app, header);
    draw_body(frame, app, body);
    let footer_text = format!(
        "{}\n? help  •  , sync settings  •  a {}  •  w projects  •  / search  •  q quit",
        line(&app.notice),
        if app.focused_project().is_some() {
            "add subproject"
        } else {
            "capture"
        }
    );
    frame.render_widget(
        Paragraph::new(footer_text).style(Style::default().fg(Color::Cyan)),
        footer,
    );
    if let Some(modal) = &mut app.modal {
        app.pointer.regions.clear();
        app.copy_button = overlays::draw(frame, modal, body, &mut app.pointer);
    } else if app.snippet_id().is_some() {
        app.copy_button = draw_copy(frame, app.lists[1]);
    }
    app.pointer.highlight(frame.buffer_mut());
    super::appearance::tint(frame.buffer_mut(), app.scheme, app.theme_mode);
}

/// Draw on the top border, leaving its right corner intact. Only the label is clickable.
fn draw_copy(frame: &mut Frame<'_>, panel: Rect) -> Rect {
    const LABEL: &str = "[Copy]";
    let width = LABEL.len() as u16;
    let rect = Rect::new(panel.right() - 1 - width, panel.y, width, 1);
    frame.render_widget(Line::styled(LABEL, Style::default().fg(Color::Cyan)), rect);
    rect
}

fn draw_header(frame: &mut Frame<'_>, app: &App, rect: Rect) {
    let data = app.data();
    let filter = &app.filter;
    let project = filter
        .project
        .map(|id| line(&data.project_path(id)))
        .unwrap_or_else(|| "All projects".into());
    let context = filter
        .context
        .and_then(|i| data.contexts.get(i))
        .map(|c| line(&c.name))
        .unwrap_or_else(|| "All contexts".into());
    let mode = if filter.archived {
        "ARCHIVED"
    } else {
        "ACTIVE"
    };
    let sort = match filter.sort {
        Sort::Name => "name",
        Sort::Recent => "recent",
    };
    let mut filters = vec![format!("{} results · sort: {sort}", app.snippets.len())];
    if app.marks.count() != 0 {
        filters.insert(0, format!("{} marked · B delete · Esc clear", app.marks.count()));
    }
    if !app.project_search.is_empty() {
        filters.push(format!("projects: {}", line(&app.project_search)));
    }
    if !filter.title.is_empty() {
        filters.push(format!("title: {}", line(&filter.title)));
    }
    if !filter.content.is_empty() {
        filters.push(format!("body: {}", line(&filter.content)));
    }
    if !filter.tags.is_empty() {
        filters.push(format!("tags: {}", tags(&filter.tags)));
    }
    if let Some(status) = filter.status {
        filters.push(format!("status: {}", status.label()));
    }
    if !app.right_search.is_empty() {
        filters.push(format!("history: {}", line(&app.right_search)));
    }
    let draft = if data.draft.is_some() {
        "  [U: parked draft]"
    } else {
        ""
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(format!(" SNEPIT [{mode}] · {context} · {project}{draft}"))
                .style(Style::default().add_modifier(Modifier::BOLD)),
            Line::from(format!(" {}", filters.join("  •  "))),
        ]),
        rect,
    );
}

fn draw_body(frame: &mut Frame<'_>, app: &mut App, rect: Rect) {
    let body = if app.scratch_open {
        let [body, scratch] = Layout::vertical([C::Min(1), C::Length(3)]).areas(rect);
        app.pointer.register(scratch);
        frame.render_widget(
            Paragraph::new(line(&app.data().scratch))
                .block(Block::bordered().title(" Scratch unfocused · \\ focus · Esc close ")),
            scratch,
        );
        body
    } else {
        rect
    };
    let [left, middle, right] =
        Layout::horizontal([C::Percentage(26), C::Percentage(42), C::Percentage(32)]).areas(body);
    let [props, history] =
        Layout::vertical([C::Length((body.height / 2).clamp(4, 9)), C::Min(1)]).areas(right);
    app.lists = [left, middle, history];
    for panel in [left, middle, props, history] {
        app.pointer.register(panel);
    }
    draw_left(frame, app, left);
    draw_middle(frame, app, middle);
    draw_right(frame, app, [props, history]);
}

fn draw_left(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let entries: Vec<_> = app
        .navigation
        .iter()
        .map(|nav| {
            let (selected, label) = match *nav {
                Nav::Context(None) => (app.filter.context.is_none(), "All contexts".into()),
                Nav::Context(Some(i)) => (
                    app.filter.context == Some(i),
                    format!("# {}", line(&app.data().contexts[i].name)),
                ),
                Nav::Project(None) => (app.filter.project.is_none(), "All projects".into()),
                Nav::Project(Some(id)) => (
                    app.filter.project == Some(id),
                    format!("/ {}", line(&app.data().project_path(id))),
                ),
            };
            ListItem::new(format!("{} {label}", if selected { "✓" } else { " " }))
        })
        .collect();
    frame.render_stateful_widget(
        list(entries, " Contexts / Projects ", app.focus == Pane::Left),
        area,
        &mut app.left,
    );
}

const PREVIEW_LINES: u16 = 3;
pub(super) const SNIPPET_ROW_HEIGHT: u16 = 1 + PREVIEW_LINES;

fn snippet_row(item: &snepit::model::Snippet, marked: bool) -> ListItem<'static> {
    let title = line(&item.title);
    let mut rows = vec![Line::styled(
        if marked { format!("[x] {title}") } else { title },
        Style::default().add_modifier(Modifier::BOLD),
    )];
    let body = item.body.lines().skip_while(|s| s.trim().is_empty());
    rows.extend(
        body.take(PREVIEW_LINES.into())
            .map(|s| Line::from(format!("  {}", line(s)))),
    );
    if rows.len() == 1 {
        rows.push(Line::from("  (empty content)"));
    }
    rows.resize_with(SNIPPET_ROW_HEIGHT.into(), Line::default);
    ListItem::new(rows)
}

fn draw_middle(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    if app.snippets.is_empty() {
        let text = if app.data().snippets.is_empty() {
            "No snippets. Focus the Snippets pane: a to capture, R to recover a deleted snippet."
        } else {
            "No matches. Press Esc to clear filters or C to switch archive view."
        };
        frame.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: true })
                .block(panel(" Snippets ", app.focus == Pane::Middle)),
            area,
        );
        return;
    }
    let entries: Vec<_> = app
        .snippets
        .iter()
        .map(|id| snippet_row(&app.data().snippets[id], app.marks.contains(*id)))
        .collect();
    frame.render_stateful_widget(
        list(entries, " Snippets ", app.focus == Pane::Middle),
        area,
        &mut app.middle,
    );
}

fn draw_right(frame: &mut Frame<'_>, app: &mut App, areas: [Rect; 2]) {
    let focused = app.focus == Pane::Right;
    let properties = app
        .snippet_id()
        .map(|id| {
            let item = &app.data().snippets[&id];
            let project = item
                .project
                .map(|id| app.data().project_path(id))
                .unwrap_or_else(|| "Unfiled".into());
            [
                line(&item.title),
                format!("ID (i to copy): {id}"),
                format!("Project: {}", line(&project)),
                format!(
                    "Status: {}{}",
                    item.status.label(),
                    if item.archived { " · archived" } else { "" }
                ),
                format!("Tags: {}", tags(&item.tags)),
                format!("Modified: {}", date(item.modified)),
                format!("Notes: {}", line(&item.notes)),
            ]
            .into_iter()
            .filter(|value| fuzzy(&app.right_search, value))
            .collect::<Vec<_>>()
            .join("\n")
        })
        .unwrap_or_else(|| "No snippet selected".into());
    frame.render_widget(
        Paragraph::new(properties).block(panel(" Properties ", focused)),
        areas[0],
    );
    let entries: Vec<_> = app
        .displayed_versions()
        .map(|rev| ListItem::new(version_label(rev)))
        .collect();
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new(app.history_placeholder()).block(panel(" History ", focused)),
            areas[1],
        );
    } else {
        frame.render_stateful_widget(
            list(entries, " History ", focused),
            areas[1],
            &mut app.right,
        );
    }
}

fn list<'a>(items: Vec<ListItem<'a>>, title: &'a str, focused: bool) -> List<'a> {
    let highlight = if focused {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default().add_modifier(Modifier::UNDERLINED)
    };
    List::new(items)
        .block(panel(title, focused))
        .highlight_style(highlight)
}

fn panel(title: &str, focused: bool) -> Block<'_> {
    Block::bordered().title(title).border_style(if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default()
    })
}
