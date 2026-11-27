//! Draws the panes of the TUI.
//!
//! The layout follows the Doppler TUI: Environments above Projects on the left, Secrets on the
//! right, and Status and Filter below Secrets. Each pane title shows the key that focuses it.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use crate::app::{App, Entry, Pane, Secrets};

/// The text shown in place of every secret value.
pub const MASK: &str = "********";

const ACCENT: Color = Color::Magenta;
// A 256-color index, so the cursor row stays dark with every terminal theme.
const CURSOR: Color = Color::Indexed(237);

/// Draws all panes of `app` in `frame`.
pub fn draw(frame: &mut Frame, app: &App) {
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(25), Constraint::Fill(1)]).areas(frame.area());
    let [environments, projects] =
        Layout::vertical([Constraint::Percentage(50), Constraint::Fill(1)]).areas(left);
    let [secrets, bottom] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(3)]).areas(right);
    let [status, filter] =
        Layout::horizontal([Constraint::Fill(2), Constraint::Fill(1)]).areas(bottom);

    let environment_names = app
        .selected_project()
        .map(|p| p.environments.iter().map(|e| e.name.as_str()).collect())
        .unwrap_or_default();
    draw_list(
        frame,
        environments,
        "Environments (1)",
        app.focus == Pane::Environments,
        environment_names,
        app.environment,
        app.environment_cursor,
    );
    let project_names = app.projects.iter().map(|p| p.name.as_str()).collect();
    draw_list(
        frame,
        projects,
        "Projects (2)",
        app.focus == Pane::Projects,
        project_names,
        app.project,
        app.project_cursor,
    );
    draw_secrets(frame, secrets, app);
    frame.render_widget(
        Paragraph::new(status_text(app)).block(Block::bordered().title("Status")),
        status,
    );
    let filter_text = match &app.filter_input {
        // The block cursor shows that the Filter pane receives the typed keys.
        Some(input) => format!("{input}█"),
        None => app.filter.clone(),
    };
    frame.render_widget(
        Paragraph::new(filter_text)
            .block(block("Filter (/)".to_owned(), app.filter_input.is_some())),
        filter,
    );
}

fn block(title: String, focused: bool) -> Block<'static> {
    let style = if focused {
        Style::new().fg(ACCENT)
    } else {
        Style::new()
    };
    Block::bordered().title(Span::styled(title, style))
}

fn draw_list(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    focused: bool,
    names: Vec<&str>,
    selected: Option<usize>,
    cursor: usize,
) {
    let items: Vec<ListItem> = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            if Some(i) == selected {
                ListItem::new(Line::from(format!("* {name}")))
                    .style(Style::new().fg(ACCENT).add_modifier(Modifier::BOLD))
            } else {
                ListItem::new(name.to_owned())
            }
        })
        .collect();
    // The cursor row has a background in every list, as in the Doppler TUI.
    let list = List::new(items)
        .block(block(title.to_owned(), focused))
        .highlight_style(Style::new().bg(CURSOR));
    let mut state = ListState::default().with_selected(Some(cursor));
    frame.render_stateful_widget(list, area, &mut state);
}

/// The height of a secret row: a line of text between two borders.
const SECRET_ROW_HEIGHT: u16 = 3;
/// The height of a path row.
const PATH_ROW_HEIGHT: u16 = 1;

fn draw_secrets(frame: &mut Frame, area: Rect, app: &App) {
    let location = match (app.selected_project(), app.environment_slug()) {
        (Some(project), Some(environment)) => format!(" [{} / {environment}]", project.name),
        _ => String::new(),
    };
    let focused = app.focus == Pane::Secrets;
    let block = block(format!("Secrets (3){location}"), focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let entries = app.entries();
    if entries.is_empty() {
        return;
    }
    let cursor = app.secret_cursor.min(entries.len() - 1);
    let height = |entry: &Entry| match entry {
        Entry::Path(_) => PATH_ROW_HEIGHT,
        Entry::Secret(_) => SECRET_ROW_HEIGHT,
    };

    // The first visible row moves only as far as needed to keep the cursor row visible.
    let mut top = app.secret_top.get().min(cursor);
    while top < cursor && entries[top..=cursor].iter().map(height).sum::<u16>() > inner.height {
        top += 1;
    }
    app.secret_top.set(top);

    let mut y = inner.y;
    for (index, entry) in entries.iter().enumerate().skip(top) {
        let rows = height(entry);
        if y + rows > inner.bottom() {
            break;
        }
        let area = Rect {
            y,
            height: rows,
            ..inner
        };
        let under_cursor = index == cursor;
        match entry {
            Entry::Path(path) => {
                let style = if under_cursor {
                    Style::new()
                        .fg(ACCENT)
                        .bg(CURSOR)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::new().add_modifier(Modifier::BOLD)
                };
                frame.render_widget(Paragraph::new(format!("▾ {path}")).style(style), area);
            }
            Entry::Secret(secret) => {
                let border = if under_cursor {
                    Style::new().fg(ACCENT)
                } else {
                    Style::new().fg(Color::DarkGray)
                };
                let [path, name, value] = Layout::horizontal([
                    Constraint::Percentage(20),
                    Constraint::Percentage(30),
                    Constraint::Fill(1),
                ])
                .areas(area);
                for (text, cell) in [
                    (secret.path.as_str(), path),
                    (secret.key.as_str(), name),
                    (MASK, value),
                ] {
                    frame.render_widget(
                        Paragraph::new(text).block(Block::bordered().border_style(border)),
                        cell,
                    );
                }
            }
        }
        y += rows;
    }
}

fn status_text(app: &App) -> String {
    if let Some(notice) = &app.notice {
        return notice.clone();
    }
    if app.projects.is_empty() {
        return "No projects found".to_owned();
    }
    match &app.secrets {
        Secrets::Loading => "Loading secrets".to_owned(),
        Secrets::Loaded(_) if app.entries().is_empty() => format!("Nothing under {}", app.filter),
        Secrets::Loaded(_) => "Ready".to_owned(),
        Secrets::Failed(e) => format!("Secrets not loaded: {e}"),
    }
}
