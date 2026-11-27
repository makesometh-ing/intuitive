//! Holds the state of the TUI and loads secrets in a worker thread.
//!
//! A load result carries the project ID and environment slug it was requested for. A result for
//! a selection that is no longer current is discarded.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::api::{Client, Project, Secret};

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
    pub secrets: Secrets,
    pub filter: String,
    sender: Sender<Loaded>,
    receiver: Receiver<Loaded>,
}

impl App {
    /// Creates the state with the first project selected and starts loading its secrets.
    pub fn new(client: Client, projects: Vec<Project>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            client,
            project: None,
            environment: None,
            focus: Pane::Secrets,
            secrets: Secrets::Loading,
            filter: "/".to_owned(),
            sender,
            receiver,
            projects,
        };
        if !app.projects.is_empty() {
            app.select_project(0);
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
        self.secrets = Secrets::Loading;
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
                self.secrets = match loaded.result {
                    Ok(secrets) => Secrets::Loaded(secrets),
                    Err(e) => Secrets::Failed(e),
                };
            }
        }
    }

    /// Returns the slug of the selected environment.
    pub fn environment_slug(&self) -> Option<&str> {
        let project = self.selected_project()?;
        self.environment
            .and_then(|i| project.environments.get(i))
            .map(|e| e.slug.as_str())
    }
}
