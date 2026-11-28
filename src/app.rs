//! Holds the state of the TUI. Projects and secrets are loaded in worker threads.
//!
//! A load result carries the project ID and environment slug it was requested for. A result for
//! a selection that is no longer current is discarded.

use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use ratatui::crossterm::event::KeyCode;

use crate::api::{Client, Project, Secret};
use crate::clipboard;
use crate::config::Initial;

/// The pane that receives navigation keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Environments,
    Projects,
    Secrets,
}

/// A box of a secret row in the Secrets pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Path,
    Name,
    Value,
}

/// The secrets of the selected environment.
pub enum Secrets {
    Loading,
    Loaded(Listing),
    Failed(String),
}

/// The secrets and folders of an environment.
#[derive(Default)]
pub struct Listing {
    pub secrets: Vec<Secret>,
    /// The path of every folder, including empty folders.
    pub folders: Vec<String>,
}

/// A row of the Secrets pane.
#[derive(Clone, Copy, Debug)]
pub enum Entry<'a> {
    /// A folder path, followed by the rows of the secrets in that folder.
    Path(&'a str),
    Secret(&'a Secret),
}

struct Loaded {
    project_id: String,
    environment: String,
    result: Result<Listing, String>,
}

/// Receives the project list, or the diagnostic when it can't be loaded.
pub type ProjectList = Receiver<Result<Vec<Project>, String>>;

/// The state of the TUI.
pub struct App {
    client: Client,
    pub projects: Vec<Project>,
    pub project: Option<usize>,
    pub environment: Option<usize>,
    pub focus: Pane,
    /// The row under the cursor in the Environments pane.
    pub environment_cursor: usize,
    /// The row under the cursor in the Projects pane.
    pub project_cursor: usize,
    /// The row under the cursor in the Secrets pane.
    pub secret_cursor: usize,
    /// The first visible row of the Secrets pane. The draw step updates it to keep the cursor row visible.
    pub secret_top: Cell<usize>,
    pub secrets: Secrets,
    pub filter: String,
    /// The text typed in the Filter pane, while the path filter is edited.
    pub filter_input: Option<String>,
    /// The ID of the secret whose value is shown in place of the mask.
    pub revealed: Option<String>,
    /// Whether the help pop-over is open.
    pub help: bool,
    /// The focused box of the row under the cursor in the Secrets pane.
    pub column: Column,
    /// The result of the last action, shown in the Status pane until the next key press.
    pub message: Option<String>,
    /// A message about the startup selection, shown in the Status pane in place of `Ready`.
    pub notice: Option<String>,
    /// The project list result, until it arrives. The initial selection is applied when it arrives.
    pending_projects: Option<(ProjectList, Initial)>,
    sender: Sender<Loaded>,
    receiver: Receiver<Loaded>,
}

impl App {
    /// Creates the state. The `initial` selection is applied when the project list arrives from
    /// `projects`.
    pub fn new(client: Client, projects: ProjectList, initial: Initial) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            client,
            project: None,
            environment: None,
            focus: Pane::Secrets,
            environment_cursor: 0,
            project_cursor: 0,
            secret_cursor: 0,
            secret_top: Cell::new(0),
            secrets: Secrets::Loaded(Listing::default()),
            filter: "/".to_owned(),
            filter_input: None,
            revealed: None,
            help: false,
            column: Column::Path,
            message: None,
            notice: None,
            pending_projects: Some((projects, initial)),
            sender,
            receiver,
            projects: Vec::new(),
        }
    }

    /// Returns whether the project list hasn't arrived yet.
    pub fn loading_projects(&self) -> bool {
        self.pending_projects.is_some()
    }

    /// Sets the project list and selects the `initial` project and environment.
    ///
    /// Without an initial project, the first project is selected. A configured project or
    /// environment that doesn't exist isn't replaced by another one: nothing is selected, and
    /// [`App::notice`] says why.
    fn set_projects(&mut self, projects: Vec<Project>, initial: Initial) {
        self.projects = projects;
        let project = match &initial.project_id {
            Some(id) => self.projects.iter().position(|p| &p.id == id),
            None => (!self.projects.is_empty()).then_some(0),
        };
        let Some(project) = project else {
            if let Some(id) = initial.project_id {
                self.notice = Some(format!("Configured project {id} isn't available"));
            }
            return;
        };
        match initial.environment {
            None => self.select_project(project),
            Some(slug) => {
                self.project = Some(project);
                self.project_cursor = project;
                match self.projects[project]
                    .environments
                    .iter()
                    .position(|e| e.slug == slug)
                {
                    Some(environment) => self.select_environment(environment),
                    None => {
                        let name = self.projects[project].name.clone();
                        self.notice =
                            Some(format!("Configured environment {slug} isn't in {name}"));
                    }
                }
            }
        }
    }

    /// Returns the selected project.
    pub fn selected_project(&self) -> Option<&Project> {
        self.project.and_then(|i| self.projects.get(i))
    }

    /// Selects the project at `index` and its default environment.
    pub fn select_project(&mut self, index: usize) {
        self.project = Some(index);
        self.project_cursor = index;
        self.environment_cursor = 0;
        let environments = &self.projects[index].environments;
        let default =
            environments
                .iter()
                .position(|e| e.slug == "dev")
                .or(if environments.is_empty() {
                    None
                } else {
                    Some(0)
                });
        match default {
            Some(environment) => self.select_environment(environment),
            None => {
                self.environment = None;
                self.secrets = Secrets::Loaded(Listing::default());
                self.secret_cursor = 0;
                self.revealed = None;
            }
        }
    }

    /// Selects the environment at `index` of the selected project and starts loading its secrets.
    pub fn select_environment(&mut self, index: usize) {
        let project = self
            .selected_project()
            .expect("an environment is selected only after a project is selected");
        let project_id = project.id.clone();
        let environment = project.environments[index].slug.clone();
        self.environment = Some(index);
        self.environment_cursor = index;
        self.secrets = Secrets::Loading;
        self.secret_cursor = 0;
        self.revealed = None;
        self.filter = "/".to_owned();
        self.filter_input = None;
        let client = self.client.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = client
                .secrets(&project_id, &environment)
                .and_then(|secrets| {
                    Ok(Listing {
                        secrets,
                        folders: client.folders(&project_id, &environment)?,
                    })
                })
                .map_err(|e| e.to_string());
            // The receiver is dropped when the TUI quits.
            let _ = sender.send(Loaded {
                project_id,
                environment,
                result,
            });
        });
    }

    /// Applies the load results that have arrived since the last call.
    ///
    /// # Errors
    /// Returns the diagnostic when the project list can't be loaded.
    pub fn receive(&mut self) -> Result<(), String> {
        if let Some((projects, _)) = &self.pending_projects
            && let Ok(projects) = projects.try_recv()
            && let Some((_, initial)) = self.pending_projects.take()
        {
            self.set_projects(projects?, initial);
        }
        while let Ok(loaded) = self.receiver.try_recv() {
            let current = self.selected_project().map(|p| p.id.as_str())
                == Some(loaded.project_id.as_str())
                && self.environment_slug() == Some(loaded.environment.as_str());
            if current {
                self.revealed = None;
                self.secrets = match loaded.result {
                    Ok(listing) => Secrets::Loaded(listing),
                    Err(e) => Secrets::Failed(e),
                };
            }
        }
        Ok(())
    }

    /// Returns the secret under the cursor in the Secrets pane.
    pub fn cursor_secret(&self) -> Option<&Secret> {
        match self.entries().get(self.secret_cursor) {
            Some(Entry::Secret(secret)) => Some(secret),
            Some(Entry::Path(_)) | None => None,
        }
    }

    /// Returns the slug of the selected environment.
    pub fn environment_slug(&self) -> Option<&str> {
        let project = self.selected_project()?;
        self.environment
            .and_then(|i| project.environments.get(i))
            .map(|e| e.slug.as_str())
    }

    /// Returns the rows of the Secrets pane for the current path filter.
    ///
    /// Every folder in the filter has a path row, including `/` and empty folders. The secrets of
    /// a folder follow its path row. The filter `/` includes every folder. Another filter includes
    /// that folder and every folder below it.
    pub fn entries(&self) -> Vec<Entry<'_>> {
        let Secrets::Loaded(listing) = &self.secrets else {
            return Vec::new();
        };
        let mut paths: Vec<&str> = std::iter::once("/")
            .chain(listing.folders.iter().map(String::as_str))
            .chain(listing.secrets.iter().map(|s| s.path.as_str()))
            .filter(|path| in_filter(path, &self.filter))
            .collect();
        paths.sort_unstable();
        paths.dedup();
        let mut entries = Vec::new();
        for path in paths {
            entries.push(Entry::Path(path));
            entries.extend(
                listing
                    .secrets
                    .iter()
                    .filter(|s| s.path == path)
                    .map(Entry::Secret),
            );
        }
        entries
    }

    /// Applies a key press. Returns `true` when the key quits the TUI.
    ///
    /// While help is open, only `?`, Esc and `q` act.
    pub fn handle_key(&mut self, key: KeyCode) -> bool {
        if let Some(input) = &mut self.filter_input {
            match key {
                KeyCode::Enter => {
                    let filter = normalize_path(input);
                    self.filter_input = None;
                    self.set_filter(filter);
                }
                KeyCode::Esc => self.filter_input = None,
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(c) => input.push(c),
                _ => {}
            }
            return false;
        }
        if self.help {
            match key {
                KeyCode::Char('q') => return true,
                KeyCode::Char('?') | KeyCode::Esc => self.help = false,
                _ => {}
            }
            return false;
        }
        self.message = None;
        match key {
            KeyCode::Char('q') => return true,
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('h') if self.focus == Pane::Secrets => {
                self.column = match self.column {
                    Column::Path | Column::Name => Column::Path,
                    Column::Value => Column::Name,
                }
            }
            KeyCode::Char('l') if self.focus == Pane::Secrets => {
                self.column = match self.column {
                    Column::Path => Column::Name,
                    Column::Name | Column::Value => Column::Value,
                }
            }
            KeyCode::Char('y') if self.focus == Pane::Secrets => self.copy_focused_box(),
            KeyCode::Char('v') => {
                let id = self.cursor_secret().map(|s| s.id.clone());
                self.revealed = if self.revealed == id { None } else { id };
            }
            KeyCode::Char('1') => self.focus = Pane::Environments,
            KeyCode::Char('2') => self.focus = Pane::Projects,
            KeyCode::Char('3') => self.focus = Pane::Secrets,
            KeyCode::Char('/') => self.filter_input = Some("/".to_owned()),
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Enter => match self.focus {
                Pane::Environments if self.environment_count() > 0 => {
                    self.select_environment(self.environment_cursor)
                }
                Pane::Projects if !self.projects.is_empty() => {
                    self.select_project(self.project_cursor)
                }
                Pane::Secrets => {
                    if let Some(Entry::Path(path)) = self.entries().get(self.secret_cursor) {
                        let path = (*path).to_owned();
                        self.set_filter(path);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        false
    }

    /// Copies the full text of the focused box. [`App::message`] names the box, not the text.
    fn copy_focused_box(&mut self) {
        let Some(secret) = self.cursor_secret() else {
            self.message = Some("Move the cursor to a secret to copy it".to_owned());
            return;
        };
        let (text, part) = match self.column {
            Column::Path => (&secret.path, "path"),
            Column::Name => (&secret.key, "name"),
            Column::Value => (&secret.value, "value"),
        };
        let key = secret.key.clone();
        self.message = Some(match clipboard::copy(text) {
            Ok(()) => format!("Copied the {part} of {key}"),
            Err(e) => e,
        });
    }

    fn set_filter(&mut self, filter: String) {
        self.filter = filter;
        self.revealed = None;
        self.secret_cursor = 0;
        self.secret_top.set(0);
    }

    fn move_cursor(&mut self, step: isize) {
        let len = match self.focus {
            Pane::Environments => self.environment_count(),
            Pane::Projects => self.projects.len(),
            Pane::Secrets => self.entries().len(),
        };
        let cursor = match self.focus {
            Pane::Environments => &mut self.environment_cursor,
            Pane::Projects => &mut self.project_cursor,
            Pane::Secrets => &mut self.secret_cursor,
        };
        if len > 0 {
            let moved = cursor.saturating_add_signed(step).min(len - 1);
            if self.focus == Pane::Secrets && moved != *cursor {
                self.revealed = None;
            }
            *cursor = moved;
        }
    }

    fn environment_count(&self) -> usize {
        self.selected_project().map_or(0, |p| p.environments.len())
    }
}

/// Returns whether `path` is the folder `filter` or a folder below it.
fn in_filter(path: &str, filter: &str) -> bool {
    filter == "/"
        || path == filter
        || path
            .strip_prefix(filter)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Returns `input` as a folder path: with a leading `/` and without a trailing `/`.
fn normalize_path(input: &str) -> String {
    let trimmed = input.trim().trim_matches('/');
    format!("/{trimmed}")
}

#[cfg(test)]
mod tests {
    use super::{in_filter, normalize_path};

    #[test]
    fn a_filter_includes_its_folder_and_the_folders_below_it() {
        assert!(in_filter("/backend", "/"));
        assert!(in_filter("/backend", "/backend"));
        assert!(in_filter("/backend/db", "/backend"));
        assert!(!in_filter("/backend-old", "/backend"));
        assert!(!in_filter("/", "/backend"));
    }

    #[test]
    fn typed_paths_are_normalized() {
        assert_eq!(normalize_path("backend/"), "/backend");
        assert_eq!(normalize_path(" /backend/db "), "/backend/db");
        assert_eq!(normalize_path(""), "/");
        assert_eq!(normalize_path("/"), "/");
    }
}
