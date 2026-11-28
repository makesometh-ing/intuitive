//! Test data and helpers for the tests that add, edit, move and delete secrets.

use serde_json::{Value, json};

use super::{Server, TempDir, Tui, write_cli};

pub const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"}]}]}"#;
pub const SECRETS: &str = r#"{"secrets":[{"id":"s1","secretKey":"API_KEY","secretValue":"value-one","secretPath":"/","type":"shared"},{"id":"s2","secretKey":"DATABASE_URL","secretValue":"value-two","secretPath":"/backend","type":"shared"}]}"#;
pub const FOLDERS: &str = r#"{"folders":[{"relativePath":"/backend"}]}"#;

/// The rows of the Secrets pane at start, from the top: the path row of `/`, `API_KEY`, the path
/// row of `/backend` and `DATABASE_URL`.
pub fn start(routes: Vec<(&str, String)>) -> (TempDir, Server, Tui) {
    let dir = TempDir::new();
    let mut all = vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        ("/api/v4/secrets", SECRETS.to_owned()),
        ("/api/v2/folders", FOLDERS.to_owned()),
    ];
    all.extend(routes);
    let server = Server::start(all);
    write_cli(dir.path(), "0.45.15", &server.url);
    let tui = Tui::start(dir.path(), dir.path(), 30, 120);
    tui.wait_for(&["Ready", "DATABASE_URL"]);
    (dir, server, tui)
}

pub fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

/// Types `keys` and waits until the binary has applied them.
pub fn send(tui: &mut Tui, keys: &str) {
    tui.send(keys);
    settle();
}

/// Returns the method, the path and the body of each request that isn't a `GET`, in order.
pub fn writes(server: &Server) -> Vec<(String, Value)> {
    server
        .requests()
        .into_iter()
        .filter(|r| r.method != "GET")
        .map(|r| (r.target(), r.body))
        .collect()
}

/// Returns the number of times the secrets were read.
pub fn secret_reads(server: &Server) -> usize {
    server
        .requests()
        .iter()
        .filter(|r| r.path == "/api/v4/secrets")
        .count()
}

pub fn shared(path: &str, extra: Value) -> Value {
    let mut body =
        json!({"projectId": "p1", "environment": "dev", "secretPath": path, "type": "shared"});
    for (key, value) in extra.as_object().expect("extra is an object") {
        body[key] = value.clone();
    }
    body
}

/// Returns the text of the Status pane, with its lines joined by spaces.
pub fn status(tui: &Tui) -> String {
    let screen = tui.screen();
    let lines: Vec<Vec<char>> = screen.lines().map(|l| l.chars().collect()).collect();
    let (top, column) = lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| {
            l.windows(7)
                .position(|w| w.iter().collect::<String>() == "┌Status")
                .map(|c| (i, c))
        })
        .expect("the Status pane is drawn");
    lines[top + 1..]
        .iter()
        .take_while(|l| l.get(column) == Some(&'│'))
        .map(|l| {
            l[column + 1..]
                .iter()
                .take_while(|c| **c != '│')
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Waits until the Status pane shows `text`.
pub fn wait_for_status(tui: &Tui, text: &str) {
    let start = std::time::Instant::now();
    while !status(tui).contains(text) {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the Status pane didn't show {text:?}:\n{}",
            tui.screen()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Asserts that the screen doesn't show any of `values`.
pub fn assert_hidden(tui: &Tui, values: &[&str]) {
    let screen = tui.screen();
    for value in values {
        assert!(
            !screen.contains(value),
            "the screen doesn't show {value}:\n{screen}"
        );
    }
}
