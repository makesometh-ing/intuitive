//! Holds the state of the TUI. Projects and secrets are loaded in worker threads.
//!
//! A load result carries the project ID and environment slug it was requested for. A result for
//! a selection that is no longer current is discarded.

use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::api::{Client, Project, Secret};
use crate::changes::{self, Change, Progress, Synced};
use crate::clipboard;
use crate::config::Initial;
use crate::form::{self, Form};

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
    /// The path of every folder, including empty folders. The sync creates each folder of a
    /// path that isn't in this list.
    pub folders: Vec<String>,
}

/// A row of the Secrets pane.
#[derive(Clone, Copy, Debug)]
pub enum Entry<'a> {
    /// A folder path, followed by the rows of the secrets in that folder.
    Path(&'a str),
    /// A secret as it will be after the sync, with its pending change.
    Secret(&'a Secret, Option<&'a Change>),
}

/// A pop-over that receives the keys.
pub enum Dialog {
    Form(Form),
    /// The list of pending changes, before the sync.
    Confirm,
    /// The question to sync or discard the pending changes before `Action`.
    Unsynced(Action),
}

/// An action that discards the pending changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SelectProject(usize),
    SelectEnvironment(usize),
    Quit,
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
    /// The pending changes of the selected environment, in the order they were made.
    pub changes: Vec<Change>,
    pub dialog: Option<Dialog>,
    /// The change that is being sent, counted from 1, and the number of changes in the sync.
    pub syncing: Option<(usize, usize)>,
    sync_receiver: Option<Receiver<Progress>>,
    /// The action that continues after a sync without a failed change.
    after_sync: Option<Action>,
    /// Whether the TUI quits.
    pub quit: bool,
    /// The number of secrets added on this laptop, used for their `local-` IDs.
    added: usize,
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
            changes: Vec::new(),
            dialog: None,
            syncing: None,
            sync_receiver: None,
            after_sync: None,
            quit: false,
            added: 0,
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
                self.changes.clear();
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
        self.secret_cursor = 0;
        self.revealed = None;
        self.filter = "/".to_owned();
        self.filter_input = None;
        self.changes.clear();
        self.load(project_id, environment);
    }

    /// Starts loading the secrets and folders of `environment` in `project_id`.
    fn load(&mut self, project_id: String, environment: String) {
        self.secrets = Secrets::Loading;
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
        let mut done = None;
        if let Some(receiver) = &self.sync_receiver {
            while let Ok(progress) = receiver.try_recv() {
                match progress {
                    Progress::Sending(index) => {
                        self.syncing = self.syncing.map(|(_, total)| (index, total));
                    }
                    Progress::Done(results) => done = Some(results),
                }
            }
        }
        if let Some(results) = done {
            self.finish_sync(results);
        }
        while let Ok(loaded) = self.receiver.try_recv() {
            let current = self.selected_project().map(|p| p.id.as_str())
                == Some(loaded.project_id.as_str())
                && self.environment_slug() == Some(loaded.environment.as_str());
            if current {
                self.revealed = None;
                self.secrets = match loaded.result {
                    Ok(listing) => {
                        rebind(&mut self.changes, &listing.secrets);
                        Secrets::Loaded(listing)
                    }
                    Err(e) => Secrets::Failed(e),
                };
            }
        }
        Ok(())
    }

    /// Returns the secret under the cursor in the Secrets pane.
    pub fn cursor_secret(&self) -> Option<&Secret> {
        match self.entries().get(self.secret_cursor) {
            Some(Entry::Secret(secret, _)) => Some(secret),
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
    /// `/` and every folder that directly contains a secret, including a pending secret, have a
    /// path row. The secrets of a folder follow its path row. The filter `/` includes every
    /// folder. Another filter includes that folder and every folder below it.
    pub fn entries(&self) -> Vec<Entry<'_>> {
        if !matches!(self.secrets, Secrets::Loaded(_)) {
            return Vec::new();
        }
        let rows = self.rows();
        let mut paths: Vec<&str> = std::iter::once("/")
            .chain(rows.iter().map(|(s, _)| s.path.as_str()))
            .filter(|path| in_filter(path, &self.filter))
            .collect();
        paths.sort_unstable();
        paths.dedup();
        let mut entries = Vec::new();
        for path in paths {
            entries.push(Entry::Path(path));
            entries.extend(
                rows.iter()
                    .filter(|(s, _)| s.path == path)
                    .map(|(s, c)| Entry::Secret(s, *c)),
            );
        }
        entries
    }

    /// Returns every secret of the environment as it will be after the sync, sorted by path and
    /// name, with its pending change.
    fn rows(&self) -> Vec<(&Secret, Option<&Change>)> {
        let Secrets::Loaded(listing) = &self.secrets else {
            return Vec::new();
        };
        let mut rows: Vec<(&Secret, Option<&Change>)> = listing
            .secrets
            .iter()
            .filter(|s| !self.changes.iter().any(|c| c.id() == s.id))
            .map(|s| (s, None))
            .chain(self.changes.iter().map(|c| (c.shown(), Some(c))))
            .collect();
        rows.sort_by(|a, b| (&a.0.path, &a.0.key).cmp(&(&b.0.path, &b.0.key)));
        rows
    }

    /// Applies a key press. Returns `true` when the key quits the TUI.
    ///
    /// While help is open, only `?`, Esc and `q` act. During a sync, only `?` acts.
    pub fn handle_key(&mut self, event: KeyEvent) -> bool {
        let key = event.code;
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
                KeyCode::Char('q') if self.syncing.is_none() => {
                    self.help = false;
                    self.request(Action::Quit);
                    return self.quit;
                }
                KeyCode::Char('?') | KeyCode::Esc => self.help = false,
                _ => {}
            }
            return false;
        }
        if self.syncing.is_some() {
            self.help = key == KeyCode::Char('?');
            return false;
        }
        if let Some(dialog) = self.dialog.take() {
            self.dialog_key(dialog, event);
            return self.quit;
        }
        self.message = None;
        match key {
            KeyCode::Char('a') if self.focus == Pane::Secrets => self.open_add(),
            KeyCode::Char('e') if self.focus == Pane::Secrets => self.open_edit(),
            KeyCode::Char('d') if self.focus == Pane::Secrets => self.delete(),
            KeyCode::Char('u') if self.focus == Pane::Secrets => self.undo(),
            KeyCode::Char('s') if !self.changes.is_empty() => self.dialog = Some(Dialog::Confirm),
            KeyCode::Char('q') => self.request(Action::Quit),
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
                    self.request(Action::SelectEnvironment(self.environment_cursor));
                }
                Pane::Projects if !self.projects.is_empty() => {
                    self.request(Action::SelectProject(self.project_cursor));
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
        self.quit
    }

    /// Inserts pasted text into the focused field of the add or edit pop-over.
    pub fn paste(&mut self, text: &str) {
        if let Some(Dialog::Form(form)) = &mut self.dialog
            && self.syncing.is_none()
            && !self.help
        {
            form.paste(text);
        }
    }

    fn dialog_key(&mut self, dialog: Dialog, event: KeyEvent) {
        let control = event.modifiers.contains(KeyModifiers::CONTROL);
        match dialog {
            Dialog::Form(mut form) => {
                match event.code {
                    KeyCode::Esc => return,
                    KeyCode::Enter => {
                        self.dialog = self.save(form).map(Dialog::Form);
                        return;
                    }
                    KeyCode::Tab | KeyCode::Down => form.focus(1),
                    KeyCode::BackTab | KeyCode::Up => form.focus(-1),
                    KeyCode::Char('j') if control => form.focus(1),
                    KeyCode::Char('k') if control => form.focus(-1),
                    KeyCode::Left => form.move_caret(-1),
                    KeyCode::Right => form.move_caret(1),
                    KeyCode::Backspace => form.backspace(),
                    KeyCode::Char(c)
                        if !control && !event.modifiers.contains(KeyModifiers::ALT) =>
                    {
                        form.insert(c.encode_utf8(&mut [0; 4]));
                    }
                    _ => {}
                }
                self.dialog = Some(Dialog::Form(form));
            }
            Dialog::Confirm => match event.code {
                KeyCode::Enter => self.start_sync(None),
                KeyCode::Esc | KeyCode::Char('q') => {}
                _ => self.dialog = Some(Dialog::Confirm),
            },
            Dialog::Unsynced(action) => match event.code {
                KeyCode::Char('s') => self.start_sync(Some(action)),
                KeyCode::Char('d') => {
                    self.changes.clear();
                    self.perform(action);
                }
                KeyCode::Esc => {}
                _ => self.dialog = Some(Dialog::Unsynced(action)),
            },
        }
    }

    /// Asks to sync or discard the pending changes before `action`, or applies `action` when
    /// there aren't any pending changes. With pending changes, a selection of the current
    /// project or environment does nothing.
    fn request(&mut self, action: Action) {
        if self.changes.is_empty() {
            self.perform(action);
            return;
        }
        let current = match action {
            Action::SelectProject(index) => self.project == Some(index),
            Action::SelectEnvironment(index) => self.environment == Some(index),
            Action::Quit => false,
        };
        if !current {
            self.dialog = Some(Dialog::Unsynced(action));
        }
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::SelectProject(index) => self.select_project(index),
            Action::SelectEnvironment(index) => self.select_environment(index),
            Action::Quit => self.quit = true,
        }
    }

    /// Opens the add pop-over with the path of the row under the cursor.
    fn open_add(&mut self) {
        if self.environment.is_none() || !matches!(self.secrets, Secrets::Loaded(_)) {
            return;
        }
        let path = match self.entries().get(self.secret_cursor) {
            Some(Entry::Path(path)) => (*path).to_owned(),
            Some(Entry::Secret(secret, _)) => secret.path.clone(),
            None => self.filter.clone(),
        };
        self.dialog = Some(Dialog::Form(Form::new(None, &path, "", "")));
    }

    /// Returns the secret under the cursor and its pending change.
    fn cursor_row(&self) -> Option<(Secret, Option<Change>)> {
        match self.entries().get(self.secret_cursor) {
            Some(Entry::Secret(secret, change)) => Some(((*secret).clone(), change.cloned())),
            Some(Entry::Path(_)) | None => None,
        }
    }

    /// Opens the edit pop-over for the secret under the cursor.
    fn open_edit(&mut self) {
        match self.cursor_row() {
            Some((secret, Some(Change::Delete(_)))) => {
                self.message = Some(format!(
                    "{} will be deleted. Press u first to edit it",
                    secret.key
                ));
            }
            Some((secret, _)) => {
                self.dialog = Some(Dialog::Form(Form::new(
                    Some(secret.id.clone()),
                    &secret.path,
                    &secret.key,
                    &secret.value,
                )));
            }
            None => {}
        }
    }

    /// Marks the secret under the cursor for deletion at the next sync.
    fn delete(&mut self) {
        let Some((secret, change)) = self.cursor_row() else {
            return;
        };
        let index = self.changes.iter().position(|c| c.id() == secret.id);
        match (change, index) {
            (Some(Change::Add(_)), Some(index)) => {
                self.changes.remove(index);
            }
            (Some(Change::Edit { original, .. }), Some(index)) => {
                self.changes[index] = Change::Delete(original);
            }
            (None, _) => self.changes.push(Change::Delete(secret)),
            _ => {}
        }
        self.revealed = None;
    }

    /// Removes the pending change of the secret under the cursor.
    fn undo(&mut self) {
        if let Some((secret, Some(_))) = self.cursor_row() {
            self.changes.retain(|c| c.id() != secret.id);
            self.put_cursor_on(&secret.id);
        }
    }

    /// Saves the pop-over as a pending change. Returns the pop-over with an error when a field
    /// isn't valid.
    fn save(&mut self, mut form: Form) -> Option<Form> {
        let path = normalize_path(&form.fields[form::PATH]);
        let key = form.fields[form::NAME].clone();
        let error = if key.is_empty() {
            Some("Enter a name".to_owned())
        } else if key.chars().any(char::is_whitespace) {
            Some("A name can't contain whitespace".to_owned())
        } else if self
            .rows()
            .iter()
            .any(|(s, _)| s.path == path && s.key == key && Some(&s.id) != form.target.as_ref())
        {
            Some(format!("{key} already exists in {path}"))
        } else {
            None
        };
        if let Some(error) = error {
            form.error = Some((form::NAME, error));
            return Some(form);
        }
        let value = form.value();
        if let Some(id) = form.target {
            self.save_edit(&id, path, key, value);
            self.put_cursor_on(&id);
            return None;
        }
        let (project_id, environment) = self
            .selected_project()
            .map(|p| p.id.clone())
            .zip(self.environment_slug().map(str::to_owned))?;
        self.added += 1;
        let secret = Secret {
            id: format!("local-{}", self.added),
            project_id,
            environment,
            path,
            key,
            value,
        };
        let id = secret.id.clone();
        self.changes.push(Change::Add(secret));
        self.put_cursor_on(&id);
        None
    }

    /// Changes the pending path, name and value of the secret with `id`.
    fn save_edit(&mut self, id: &str, path: String, key: String, value: String) {
        let index = self.changes.iter().position(|c| c.id() == id);
        let stored = match &self.secrets {
            Secrets::Loaded(listing) => listing.secrets.iter().find(|s| s.id == id).cloned(),
            Secrets::Loading | Secrets::Failed(_) => None,
        };
        let apply = |secret: &mut Secret| {
            secret.path = path;
            secret.key = key;
            secret.value = value;
        };
        match (index, stored) {
            (Some(index), _) => {
                let unchanged = match &mut self.changes[index] {
                    Change::Add(secret) => {
                        apply(secret);
                        false
                    }
                    Change::Edit { original, new } => {
                        apply(new);
                        (&original.path, &original.key, &original.value)
                            == (&new.path, &new.key, &new.value)
                    }
                    Change::Delete(_) => false,
                };
                if unchanged {
                    self.changes.remove(index);
                }
            }
            (None, Some(original)) => {
                let mut new = original.clone();
                apply(&mut new);
                if new != original {
                    self.changes.push(Change::Edit { original, new });
                }
            }
            (None, None) => {}
        }
    }

    /// Moves the cursor to the row of the secret with `id`, when the row is shown.
    fn put_cursor_on(&mut self, id: &str) {
        if let Some(index) = self
            .entries()
            .iter()
            .position(|e| matches!(e, Entry::Secret(s, _) if s.id == id))
        {
            self.secret_cursor = index;
        }
        self.revealed = None;
    }

    /// Starts sending the pending changes in a worker thread. `after` continues when every
    /// change succeeds.
    fn start_sync(&mut self, after: Option<Action>) {
        let Secrets::Loaded(listing) = &self.secrets else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let client = self.client.clone();
        let folders = listing.folders.clone();
        let pending = self.changes.clone();
        self.syncing = Some((0, pending.len()));
        self.after_sync = after;
        self.sync_receiver = Some(receiver);
        thread::spawn(move || changes::sync(&client, &folders, pending, &sender));
    }

    /// Keeps the failed changes, reports the result and reads the environment again.
    fn finish_sync(&mut self, results: Vec<Synced>) {
        self.syncing = None;
        self.sync_receiver = None;
        let total = results.len();
        let mut failed = Vec::new();
        let mut errors = Vec::new();
        let mut approvals = 0;
        for result in results {
            match result {
                Synced::Applied => {}
                Synced::Approval => approvals += 1,
                Synced::Failed(change, error) => {
                    let change = *change;
                    let (path, key) = change.location();
                    errors.push(format!("Sync failed for {path} {key}: {error}"));
                    failed.push(change);
                }
            }
        }
        let mut message = match errors.len() {
            0 => format!("Synced {}", plural(total, "change")),
            1 => errors[0].clone(),
            n => format!("{n} changes failed. {}", errors[0]),
        };
        if approvals > 0 {
            message.push_str(&format!(
                ". {} for approval in Infisical",
                if approvals == 1 {
                    "1 change waits".to_owned()
                } else {
                    format!("{approvals} changes wait")
                }
            ));
        }
        self.message = Some(message);
        let after = self.after_sync.take().filter(|_| failed.is_empty());
        self.changes = failed;
        if let (Some(project), Some(environment)) = (
            self.selected_project().map(|p| p.id.clone()),
            self.environment_slug().map(str::to_owned),
        ) {
            self.load(project, environment);
        }
        if let Some(action) = after {
            self.perform(action);
        }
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

/// Returns `count` with `noun`, in the plural when `count` isn't 1.
pub fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Sets the ID of each edit or delete whose secret isn't in `secrets` to the ID of the secret
/// with the same path and name. A move creates a new secret ID at the destination.
fn rebind(changes: &mut [Change], secrets: &[Secret]) {
    for change in changes {
        if let Change::Edit {
            original: target, ..
        }
        | Change::Delete(target) = change
            && !secrets.iter().any(|s| s.id == target.id)
            && let Some(stored) = secrets
                .iter()
                .find(|s| s.path == target.path && s.key == target.key)
        {
            target.id.clone_from(&stored.id);
            if let Change::Edit { new, .. } = change {
                new.id.clone_from(&stored.id);
            }
        }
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
