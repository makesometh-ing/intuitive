//! Draws the panes of the TUI.
//!
//! The layout follows the Doppler TUI: Environments above Projects on the left, Secrets on the
//! right, and Status and Filter below Secrets. Each pane title shows the key that focuses it.
//!
//! A terminal below the minimum size shows only [`RESIZE`]. The minimum size is checked against
//! the same layout that the panes are drawn with.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap,
};

use crate::app::{App, Column, Dialog, Entry, Pane, Secrets, plural};
use crate::changes::Change;
use crate::form::{self, Form};

/// The text shown in place of every secret value.
pub const MASK: &str = "********";

/// The only text shown when the terminal is below the minimum size.
pub const RESIZE: &str = "resize the terminal to see all the panes";

/// The minimum number of columns for a project name, environment name, secret path, secret name
/// or secret value.
const MIN_TEXT: u16 = 10;

/// The prefix of the selected item in a list.
const SELECTED: &str = "* ";

/// The groups of keys and actions listed in the help pop-over. When the help is drawn in two
/// columns, the first [`HELP_LEFT`] groups are in the left column.
const HELP: [(&str, &[(&str, &str)]); 5] = [
    (
        "General",
        &[
            ("1", "focus the Environments pane"),
            ("2", "focus the Projects pane"),
            ("3", "focus the Secrets pane"),
            ("?", "open this help"),
            ("q", "quit"),
        ],
    ),
    (
        "Environments & Projects",
        &[
            ("j / Down", "move down"),
            ("k / Up", "move up"),
            ("Enter", "select the highlighted row"),
        ],
    ),
    (
        "Filter",
        &[
            ("/", "type a path to filter by"),
            ("Enter", "apply the typed path"),
            ("Esc", "keep the previous filter"),
            ("Backspace", "delete a character"),
        ],
    ),
    (
        "Secrets",
        &[
            ("j / k", "move down or up"),
            ("h / l", "focus left / right box"),
            ("y", "copy the full box text"),
            ("v", "reveal or mask the value"),
            ("Enter", "filter by the path row"),
            ("a", "add a secret"),
            ("e", "edit the secret"),
            ("d", "delete the secret"),
            ("u", "undo the pending change"),
            ("s", "sync pending changes"),
        ],
    ),
    (
        "Add and edit pop-over",
        &[
            ("Tab", "next field"),
            ("Shift-Tab", "previous field"),
            ("Down / ^J", "next field"),
            ("Up / ^K", "previous field"),
            ("Enter", "save as a pending change"),
            ("Esc", "close without a change"),
        ],
    ),
];

/// The number of help groups in the left column.
const HELP_LEFT: usize = 3;

/// The line that says how to close the help pop-over.
const HELP_CLOSE: &str = "Press ? or Esc to close";

const ACCENT: Color = Color::Magenta;
// A 256-color index, so the cursor row stays dark with every terminal theme.
const CURSOR: Color = Color::Indexed(237);

/// The areas of the panes in a frame.
struct Panes {
    environments: Rect,
    projects: Rect,
    secrets: Rect,
    status: Rect,
    filter: Rect,
}

/// The most lines of the Status pane. A longer status is cut off.
const STATUS_LINES: u16 = 3;

/// Returns the panes of `area`, with `status_lines` lines of text in the Status pane.
fn panes(area: Rect, status_lines: u16) -> Panes {
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(25), Constraint::Fill(1)]).areas(area);
    let [environments, projects] =
        Layout::vertical([Constraint::Percentage(50), Constraint::Fill(1)]).areas(left);
    let [secrets, bottom] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(status_lines + 2)]).areas(right);
    let [status, filter] =
        Layout::horizontal([Constraint::Fill(2), Constraint::Fill(1)]).areas(bottom);
    Panes {
        environments,
        projects,
        secrets,
        status,
        filter,
    }
}

/// Returns the path, name and value boxes of the secret row in `row`.
fn secret_boxes(row: Rect) -> [Rect; 3] {
    Layout::horizontal([
        Constraint::Percentage(20),
        Constraint::Percentage(30),
        Constraint::Fill(1),
    ])
    .areas(row)
}

/// Returns whether the panes in `area` have room for one row of each list and one secret row.
///
/// Each list row and each secret box must have [`MIN_TEXT`] columns for its text.
fn fits(area: Rect) -> bool {
    let panes = panes(area, 1);
    let prefix = u16::try_from(SELECTED.len()).expect("the prefix is two characters");
    let lists = [panes.environments, panes.projects]
        .into_iter()
        .all(|pane| {
            let inner = Block::bordered().inner(pane);
            inner.width >= prefix + MIN_TEXT && inner.height >= 1
        });
    let secrets = Block::bordered().inner(panes.secrets);
    let row = Rect {
        height: SECRET_ROW_HEIGHT,
        ..secrets
    };
    lists
        && secrets.height >= SECRET_ROW_HEIGHT
        && secret_boxes(row)
            .into_iter()
            .all(|cell| Block::bordered().inner(cell).width >= MIN_TEXT)
}

/// Draws all panes of `app` in `frame`, or [`RESIZE`] when the frame is below the minimum size.
pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if !fits(area) {
        frame.render_widget(Paragraph::new(RESIZE).wrap(Wrap { trim: true }), area);
        return;
    }
    let status_text = status_text(app);
    let status_width = usize::from(panes(area, 1).status.width.saturating_sub(2)).max(1);
    let status_lines = status_text
        .chars()
        .count()
        .div_ceil(status_width)
        .clamp(1, usize::from(STATUS_LINES));
    let Panes {
        environments,
        projects,
        secrets,
        status,
        filter,
    } = panes(area, u16::try_from(status_lines).unwrap_or(1));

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
        Paragraph::new(status_text)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title("Status")),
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
    match &app.dialog {
        Some(Dialog::Form(form)) => draw_form(frame, area, form),
        Some(Dialog::Confirm) => draw_confirm(frame, area, app),
        Some(Dialog::Unsynced(_)) => draw_unsynced(frame, area, app),
        None => {}
    }
    if app.help {
        draw_help(frame, area);
    }
}

/// The style of the hint line at the bottom of a pop-over.
fn hint_style() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

fn draw_form(frame: &mut Frame, area: Rect, form: &Form) {
    let width = (area.width * 3 / 4).clamp(40.min(area.width), area.width);
    let popup = area.centered(Constraint::Length(width), Constraint::Length(15));
    frame.render_widget(Clear, popup);
    let title = if form.target.is_some() {
        "Edit secret"
    } else {
        "Add secret"
    };
    let block = block(title.to_owned(), true).padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(inner);
    for (index, label) in form::LABELS.iter().enumerate() {
        let focused = index == form.field;
        let field = Block::bordered()
            .title(*label)
            .border_type(if focused {
                BorderType::Thick
            } else {
                BorderType::Plain
            })
            .border_style(if focused {
                Style::new().fg(ACCENT)
            } else {
                Style::new()
            });
        let text_area = field.inner(rows[index * 2]);
        let mut text = form.fields[index].clone();
        let mut scroll = 0;
        if focused {
            // The block cursor shows where typed text is inserted.
            let at = text
                .char_indices()
                .nth(form.caret)
                .map_or(text.len(), |(i, _)| i);
            text.insert(at, '█');
            scroll = u16::try_from(
                form.caret
                    .saturating_sub(usize::from(text_area.width.saturating_sub(1))),
            )
            .unwrap_or(u16::MAX);
        }
        frame.render_widget(
            Paragraph::new(text).scroll((0, scroll)).block(field),
            rows[index * 2],
        );
        if let Some((_, error)) = form.error.as_ref().filter(|(field, _)| *field == index) {
            frame.render_widget(
                Paragraph::new(error.as_str()).style(Style::new().fg(Color::Red)),
                rows[index * 2 + 1],
            );
        }
    }
    frame.render_widget(
        Paragraph::new("Enter save  Esc cancel  Tab next  Shift-Tab previous").style(hint_style()),
        rows[6],
    );
}

fn draw_unsynced(frame: &mut Frame, area: Rect, app: &App) {
    let count = app.changes.len();
    let text = format!(
        "{} {} synced",
        plural(count, "change"),
        if count == 1 { "isn't" } else { "aren't" }
    );
    let hint = "s sync   d discard   Esc cancel";
    let width = text.len().max(hint.len()) + 4;
    let popup = area.centered(
        Constraint::Length(u16::try_from(width).unwrap_or(u16::MAX).min(area.width)),
        Constraint::Length(5),
    );
    frame.render_widget(Clear, popup);
    let block = block("Unsynced changes".to_owned(), true).padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let [body, _, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    frame.render_widget(Paragraph::new(text), body);
    frame.render_widget(Paragraph::new(hint).style(hint_style()), footer);
}

fn draw_confirm(frame: &mut Frame, area: Rect, app: &App) {
    let room = usize::from(area.height.saturating_sub(6)).max(1);
    let mut lines: Vec<String> = app.changes.iter().map(Change::describe).collect();
    if lines.len() > room {
        let more = lines.len() - room + 1;
        lines.truncate(room - 1);
        lines.push(format!("… and {more} more"));
    }
    let hint = "Enter sync   Esc cancel";
    let width = lines
        .iter()
        .map(|l| l.chars().count())
        .chain([hint.len()])
        .max()
        .unwrap_or(0)
        + 4;
    let popup = area.centered(
        Constraint::Length(u16::try_from(width).unwrap_or(u16::MAX).min(area.width)),
        Constraint::Length(u16::try_from(lines.len() + 4).unwrap_or(u16::MAX)),
    );
    frame.render_widget(Clear, popup);
    let title = format!("Sync {}", plural(app.changes.len(), "change"));
    let block = block(title, true).padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let [body, _, footer] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    frame.render_widget(Paragraph::new(lines.join("\n")), body);
    frame.render_widget(Paragraph::new(hint).style(hint_style()), footer);
}

fn draw_help(frame: &mut Frame, area: Rect) {
    let heading = Style::new()
        .fg(ACCENT)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    let key_width = HELP
        .iter()
        .flat_map(|(_, keys)| keys.iter().map(|(key, _)| key.len()))
        .max()
        .unwrap_or(0)
        + 2;
    let groups: Vec<Vec<Line>> = HELP
        .iter()
        .map(|(group, keys)| {
            let mut lines = vec![Line::from(Span::styled(*group, heading))];
            lines.extend(keys.iter().map(|(key, action)| {
                Line::from(vec![
                    Span::styled(
                        format!("{key:<key_width$}"),
                        Style::new().add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(*action),
                ])
            }));
            lines
        })
        .collect();
    // Groups are separated by a blank line, and the close hint follows a blank line.
    let stack = |groups: &[Vec<Line<'static>>]| -> Vec<Line<'static>> {
        groups
            .iter()
            .enumerate()
            .flat_map(|(i, g)| {
                (i > 0)
                    .then(Line::default)
                    .into_iter()
                    .chain(g.iter().cloned())
            })
            .collect()
    };
    let one_column = stack(&groups);
    // Two columns when one column is taller than the terminal.
    let columns = if one_column.len() + 4 <= usize::from(area.height) {
        vec![one_column]
    } else {
        vec![stack(&groups[..HELP_LEFT]), stack(&groups[HELP_LEFT..])]
    };
    let widths: Vec<usize> = columns
        .iter()
        .map(|c| c.iter().map(Line::width).max().unwrap_or(0))
        .collect();
    let rows = columns.iter().map(Vec::len).max().unwrap_or(0);
    // Each column is followed by a gap of 3, and the text has a border and a column of padding on each side.
    let width = widths.iter().map(|w| w + 3).sum::<usize>() - 3 + 4;
    let popup = area.centered(
        Constraint::Length(u16::try_from(width).expect("the help fits in a terminal row")),
        Constraint::Length(u16::try_from(rows + 4).expect("the help fits in a terminal")),
    );
    frame.render_widget(Clear, popup);
    let block = block("Help".to_owned(), true).padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let [body, _, hint] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    // A gap of 3 columns separates the columns.
    let areas = Layout::horizontal(
        widths
            .iter()
            .map(|w| Constraint::Length(u16::try_from(*w).expect("a column fits"))),
    )
    .spacing(3)
    .split(body);
    for (lines, area) in columns.into_iter().zip(areas.iter()) {
        frame.render_widget(Paragraph::new(lines), *area);
    }
    frame.render_widget(Paragraph::new(HELP_CLOSE).style(hint_style()), hint);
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
                ListItem::new(Line::from(format!("{SELECTED}{name}")))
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
        Entry::Secret(..) => SECRET_ROW_HEIGHT,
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
            Entry::Secret(secret, change) => {
                let border = match change {
                    _ if under_cursor => Style::new().fg(ACCENT),
                    Some(Change::Add(_)) => Style::new().fg(Color::Green),
                    Some(Change::Edit { .. }) => Style::new().fg(Color::Yellow),
                    Some(Change::Delete(_)) => Style::new().fg(Color::Red),
                    None => Style::new().fg(Color::DarkGray),
                };
                let path_text = match change {
                    Some(change) => format!("{} {}", change.marker(), secret.path),
                    None => secret.path.clone(),
                };
                let [path, name, value] = secret_boxes(area);
                let shown = if app.revealed.as_ref() == Some(&secret.id) {
                    secret.value.as_str()
                } else {
                    MASK
                };
                for (text, cell, column) in [
                    (path_text.as_str(), path, Column::Path),
                    (secret.key.as_str(), name, Column::Name),
                    (shown, value, Column::Value),
                ] {
                    // The focused box of the cursor row has a thick border.
                    let kind = if under_cursor && column == app.column {
                        BorderType::Thick
                    } else {
                        BorderType::Plain
                    };
                    frame.render_widget(
                        Paragraph::new(text)
                            .block(Block::bordered().border_type(kind).border_style(border)),
                        cell,
                    );
                }
            }
        }
        y += rows;
    }
}

fn status_text(app: &App) -> String {
    if let Some((index, total)) = app.syncing {
        return format!("Syncing {} of {total}", index.max(1));
    }
    if let Some(notice) = &app.notice {
        return notice.clone();
    }
    if let Some(message) = &app.message {
        return message.clone();
    }
    if app.loading_projects() {
        return "Loading projects".to_owned();
    }
    if app.projects.is_empty() {
        return "No projects found".to_owned();
    }
    match &app.secrets {
        Secrets::Loading => "Loading secrets".to_owned(),
        Secrets::Loaded(_) if !app.changes.is_empty() => format!(
            "{}, press s to sync",
            plural(app.changes.len(), "pending change")
        ),
        Secrets::Loaded(_) if app.entries().is_empty() => format!("Nothing under {}", app.filter),
        Secrets::Loaded(_) => "Ready".to_owned(),
        Secrets::Failed(e) => format!("Secrets not loaded: {e}"),
    }
}
