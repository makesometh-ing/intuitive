//! Folder path rows in the Secrets pane and the path filter.

mod support;

use support::{Server, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"}]}]}"#;
const FOLDERS: &str = r#"{"folders":[
  {"id":"f1","name":"backend","relativePath":"/backend"},
  {"id":"f4","name":"frontend","relativePath":"/frontend"},
  {"id":"f2","name":"db","relativePath":"/backend/db"},
  {"id":"f3","name":"empty","relativePath":"/empty"}
]}"#;
const SECRETS: &str = r#"{"secrets":[
  {"id":"s1","secretKey":"API_KEY","secretValue":"a","secretPath":"/","type":"shared"},
  {"id":"s2","secretKey":"DATABASE_URL","secretValue":"b","secretPath":"/backend","type":"shared"},
  {"id":"s3","secretKey":"PASSWORD","secretValue":"c","secretPath":"/backend/db","type":"shared"},
  {"id":"s4","secretKey":"API_KEY","secretValue":"d","secretPath":"/frontend","type":"shared"}
]}"#;

fn start() -> (TempDir, Server, Tui) {
    let dir = TempDir::new();
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        ("/api/v2/folders", FOLDERS.to_owned()),
        ("/api/v4/secrets", SECRETS.to_owned()),
    ]);
    write_cli(dir.path(), "0.45.15", &server.url);
    let tui = Tui::start(dir.path(), dir.path(), 30, 110);
    tui.wait_for(&["Ready", "PASSWORD"]);
    (dir, server, tui)
}

/// Returns the path rows and secret names of the Secrets pane, from top to bottom.
fn rows(screen: &str) -> Vec<String> {
    let mut rows = Vec::new();
    for line in screen.lines() {
        let cells: Vec<&str> = line
            .split('│')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .collect();
        if let Some(path) = cells.iter().find(|c| c.starts_with("▾ ")) {
            rows.push((*path).to_owned());
        } else if cells.len() >= 3 && cells[cells.len() - 1] == "********" {
            rows.push(format!(
                "{} {}",
                cells[cells.len() - 3],
                cells[cells.len() - 2]
            ));
        }
    }
    rows
}

/// Waits until the Secrets pane shows `expected`, and returns the screen.
fn wait_rows(tui: &Tui, expected: &[&str]) -> String {
    let start = std::time::Instant::now();
    loop {
        let screen = tui.screen();
        if rows(&screen) == expected {
            return screen;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "the Secrets pane didn't show {expected:?}:\n{screen}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

#[test]
fn shows_a_path_row_for_every_folder_including_empty_folders() {
    let (_dir, server, mut tui) = start();
    let screen = tui.screen();
    print_capture("all folders", &screen);
    assert_eq!(
        rows(&screen),
        [
            "▾ /",
            "/ API_KEY",
            "▾ /backend",
            "/backend DATABASE_URL",
            "▾ /backend/db",
            "/backend/db PASSWORD",
            "▾ /empty",
            "▾ /frontend",
            "/frontend API_KEY"
        ],
        "path rows are sorted, empty folders have a path row, and the duplicate API_KEY has a row in each folder"
    );
    let folders = server
        .requests()
        .into_iter()
        .find(|r| r.path == "/api/v2/folders")
        .expect("the folders are requested");
    for (name, value) in [
        ("projectId", "p1"),
        ("environment", "dev"),
        ("path", "/"),
        ("recursive", "true"),
    ] {
        assert_eq!(
            folders.query.get(name).map(String::as_str),
            Some(value),
            "the folders request sets {name}"
        );
    }
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn enter_on_a_path_row_filters_by_that_path() {
    let (_dir, _server, mut tui) = start();
    tui.send("jj");
    settle();
    tui.send("\r");
    let screen = wait_rows(
        &tui,
        &[
            "▾ /backend",
            "/backend DATABASE_URL",
            "▾ /backend/db",
            "/backend/db PASSWORD",
        ],
    );
    print_capture("Enter on the /backend path row", &screen);
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn applies_a_typed_path_with_enter() {
    let (_dir, _server, mut tui) = start();
    tui.send("/frontend");
    let typing = tui.wait_for(&["/frontend█"]);
    print_capture("typing /frontend in the Filter pane", &typing);
    assert_eq!(
        rows(&typing).len(),
        9,
        "the filter isn't applied while it is typed"
    );
    tui.send("\r");
    let screen = wait_rows(&tui, &["▾ /frontend", "/frontend API_KEY"]);
    print_capture("after Enter", &screen);
    tui.send("q");
    assert!(tui.wait_exit(), "q quits again after the filter is applied");
}

#[test]
fn esc_keeps_the_previous_filter() {
    let (_dir, _server, mut tui) = start();
    tui.send("/backend");
    tui.wait_for(&["/backend█"]);
    tui.send("\x1b");
    settle();
    let screen = tui.screen();
    print_capture("after Esc", &screen);
    assert!(
        !screen.contains("█"),
        "the Filter pane isn't edited after Esc"
    );
    assert_eq!(rows(&screen).len(), 9, "the filter stays /");
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn a_typed_slash_resets_the_filter() {
    let (_dir, _server, mut tui) = start();
    tui.send("/backend/db/\r");
    // A trailing / is removed from a typed path.
    wait_rows(&tui, &["▾ /backend/db", "/backend/db PASSWORD"]);
    tui.send("/\r");
    settle();
    let screen = tui.screen();
    print_capture("after the filter is reset to /", &screen);
    assert_eq!(rows(&screen).len(), 9);
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn reports_a_filter_without_folders() {
    let (_dir, _server, mut tui) = start();
    tui.send("/missing\r");
    let screen = tui.wait_for(&["Nothing under /missing"]);
    print_capture("filter without folders", &screen);
    assert!(rows(&screen).is_empty());
    tui.send("q");
    assert!(tui.wait_exit());
}
