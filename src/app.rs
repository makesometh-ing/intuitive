//! Holds the state of the TUI and loads secrets in a worker thread.
//!
//! A load result carries the project ID and environment slug it was requested for. A result for
//! a selection that is no longer current is discarded.

use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use ratatui::crossterm::event::KeyCode;

use crate::api::{Client, Project, Secret};
use crate::config::Initial;

/// The pane that receives navigation keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Environments,
    Projects,
    Secrets,
}

/// The secrets of the selected environment.
pub enum Secrets {
    Loading,
    Loaded(Vec<Secret>),
    Failed(String),
}

struct Loaded {
    project_id: String,
    environment: String,
    result: Result<Vec<Secret>, String>,
}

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
    /// The ID of the secret whose value is shown in place of the mask.
    pub revealed: Option<String>,
    /// Whether the help pop-over is open.
    pub help: bool,
    /// A message about the startup selection, shown in the Status pane in place of `Ready`.
    pub notice: Option<String>,
    sender: Sender<Loaded>,
    receiver: Receiver<Loaded>,
}

impl App {
    /// Creates the state with the `initial` selection and starts loading its secrets.
    ///
    /// Without an initial project, the first project is selected. A configured project or
    /// environment that doesn't exist isn't replaced by another one: nothing is selected, and
    /// [`App::notice`] says why.
    pub fn new(client: Client, projects: Vec<Project>, initial: Initial) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            client,
            project: None,
            environment: None,
            focus: Pane::Secrets,
            environment_cursor: 0,
            project_cursor: 0,
            secret_cursor: 0,
            secret_top: Cell::new(0),
            secrets: Secrets::Loaded(Vec::new()),
            filter: "/".to_owned(),
            revealed: None,
            help: false,
            notice: None,
            sender,
            receiver,
            projects,
        };
        let project = match &initial.project_id {
            Some(id) => app.projects.iter().position(|p| &p.id == id),
            None => (!app.projects.is_empty()).then_some(0),
        };
        let Some(project) = project else {
            if let Some(id) = initial.project_id {
                app.notice = Some(format!("Configured project {id} isn't available"));
            }
            return app;
        };
        match initial.environment {
            None => app.select_project(project),
            Some(slug) => {
                app.project = Some(project);
                app.project_cursor = project;
                match app.projects[project]
                    .environments
                    .iter()
                    .position(|e| e.slug == slug)
                {
                    Some(environment) => app.select_environment(environment),
                    None => {
                        let name = app.projects[project].name.clone();
                        app.notice = Some(format!("Configured environment {slug} isn't in {name}"));
                    }
                }
            }
        }
        app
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
                self.secrets = Secrets::Loaded(Vec::new());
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
        let client = self.client.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = client
                .secrets(&project_id, &environment)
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
    pub fn receive(&mut self) {
        while let Ok(loaded) = self.receiver.try_recv() {
            let current = self.selected_project().map(|p| p.id.as_str())
                == Some(loaded.project_id.as_str())
                && self.environment_slug() == Some(loaded.environment.as_str());
            if current {
                self.revealed = None;
                self.secrets = match loaded.result {
                    Ok(secrets) => Secrets::Loaded(secrets),
                    Err(e) => Secrets::Failed(e),
                };
            }
        }
    }

    /// Returns the secret under the cursor in the Secrets pane.
    pub fn cursor_secret(&self) -> Option<&Secret> {
        match &self.secrets {
            Secrets::Loaded(secrets) => secrets.get(self.secret_cursor),
            Secrets::Loading | Secrets::Failed(_) => None,
        }
    }

    /// Returns the slug of the selected environment.
    pub fn environment_slug(&self) -> Option<&str> {
        let project = self.selected_project()?;
        self.environment
            .and_then(|i| project.environments.get(i))
            .map(|e| e.slug.as_str())
    }

    /// Applies a key press. Returns `true` when the key quits the TUI.
    ///
    /// While help is open, only `?`, Esc and `q` act.
    pub fn handle_key(&mut self, key: KeyCode) -> bool {
        if self.help {
            match key {
                KeyCode::Char('q') => return true,
                KeyCode::Char('?') | KeyCode::Esc => self.help = false,
                _ => {}
            }
            return false;
        }
        match key {
            KeyCode::Char('q') => return true,
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('v') => {
                let id = self.cursor_secret().map(|s| s.id.clone());
                self.revealed = if self.revealed == id { None } else { id };
            }
            KeyCode::Char('1') => self.focus = Pane::Environments,
            KeyCode::Char('2') => self.focus = Pane::Projects,
            KeyCode::Char('3') => self.focus = Pane::Secrets,
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Enter => match self.focus {
                Pane::Environments if self.environment_count() > 0 => {
                    self.select_environment(self.environment_cursor)
                }
                Pane::Projects if !self.projects.is_empty() => {
                    self.select_project(self.project_cursor)
                }
                _ => {}
            },
            _ => {}
        }
        false
    }

    fn move_cursor(&mut self, step: isize) {
        let len = match self.focus {
            Pane::Environments => self.environment_count(),
            Pane::Projects => self.projects.len(),
            Pane::Secrets => match &self.secrets {
                Secrets::Loaded(secrets) => secrets.len(),
                Secrets::Loading | Secrets::Failed(_) => 0,
            },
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
