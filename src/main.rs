//! A full-screen terminal browser for Infisical secrets.
//!
//! The existing login of the `infisical` CLI is used. Projects, environments and secrets are read
//! from the Infisical HTTP API.

mod api;
mod app;
mod changes;
mod clipboard;
mod config;
mod form;
mod session;
mod ui;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind,
};
use ratatui::crossterm::execute;

use crate::api::Client;
use crate::app::App;

fn main() -> ExitCode {
    match start() {
        Ok(app) => {
            let result = ratatui::run(|terminal| run(terminal, app));
            match result {
                Ok(None) => ExitCode::SUCCESS,
                Ok(Some(message)) => fail(&message),
                Err(e) => fail(&format!("The terminal failed: {e}")),
            }
        }
        Err(message) => fail(&message),
    }
}

/// Checks the CLI session before the full-screen TUI opens, and starts loading the projects.
fn start() -> Result<App, String> {
    let cwd =
        std::env::current_dir().map_err(|e| format!("The current directory can't be read: {e}"))?;
    let initial = config::initial(&cwd, |name| std::env::var(name).ok())?;
    let version = session::cli_version().map_err(|e| e.to_string())?;
    eprintln!("Infisical CLI: {version}");
    eprintln!("Checking the Infisical CLI session");
    let session = session::load(&version).map_err(|e| e.to_string())?;
    let api_url = session.api_url.clone();
    let client = Client::new(session.api_url, &session.token);
    eprintln!("Loading projects from {api_url}");
    let (sender, receiver) = mpsc::channel();
    let worker = client.clone();
    thread::spawn(move || {
        let projects = worker.projects().map_err(|e| match e {
            ureq::Error::StatusCode(code) => {
                format!(
                    "The Infisical server at {api_url} returned HTTP {code} for the project list."
                )
            }
            other => format!("The Infisical server at {api_url} can't be reached: {other}"),
        });
        // The receiver is dropped when the TUI quits.
        let _ = sender.send(projects);
    });
    Ok(App::new(client, receiver, initial))
}

fn fail(message: &str) -> ExitCode {
    let _ = writeln!(io::stderr(), "intuitive: {message}");
    ExitCode::FAILURE
}

/// Runs the TUI until `q`, with bracketed paste. Returns the diagnostic when the project list
/// can't be loaded.
fn run(terminal: &mut DefaultTerminal, app: App) -> io::Result<Option<String>> {
    execute!(io::stdout(), EnableBracketedPaste)?;
    let result = run_loop(terminal, app);
    execute!(io::stdout(), DisableBracketedPaste)?;
    result
}

fn run_loop(terminal: &mut DefaultTerminal, mut app: App) -> io::Result<Option<String>> {
    loop {
        if let Err(message) = app.receive() {
            return Ok(Some(message));
        }
        if app.quit {
            return Ok(None);
        }
        terminal.draw(|frame| ui::draw(frame, &app))?;
        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press && app.handle_key(key) => {
                    return Ok(None);
                }
                Event::Paste(text) => app.paste(&text),
                _ => {}
            }
        }
    }
}
