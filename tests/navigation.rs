//! Pane focus, cursor movement and switching projects and environments.

mod support;

use support::{Server, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[
  {"id":"p-payments","name":"payments","environments":[
    {"name":"Development","slug":"dev"},{"name":"Staging","slug":"staging"},{"name":"Production","slug":"prod"}]},
  {"id":"p-website","name":"website","environments":[
    {"name":"Production","slug":"prod"},{"name":"Development","slug":"dev"}]}
]}"#;

fn secrets(key: &str) -> String {
    format!(
        r#"{{"secrets":[{{"id":"{key}","secretKey":"{key}","secretValue":"v","secretPath":"/","type":"shared"}}]}}"#
    )
}

fn start(staging_delay_ms: u64) -> (TempDir, Server, Tui) {
    let dir = TempDir::new();
    let staging = if staging_delay_ms > 0 {
        format!("DELAY {staging_delay_ms}\n{}", secrets("STAGING_KEY"))
    } else {
        secrets("STAGING_KEY")
    };
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        (
            "/api/v4/secrets?projectId=p-payments&environment=dev",
            secrets("DEV_KEY"),
        ),
        (
            "/api/v4/secrets?projectId=p-payments&environment=staging",
            staging,
        ),
        (
            "/api/v4/secrets?projectId=p-payments&environment=prod",
            secrets("PROD_KEY"),
        ),
        (
            "/api/v4/secrets?projectId=p-website&environment=dev",
            secrets("WEBSITE_DEV_KEY"),
        ),
    ]);
    write_cli(dir.path(), "0.45.15", &server.url);
    let tui = Tui::start(dir.path(), dir.path(), 24, 110);
    tui.wait_for(&["DEV_KEY", "Ready"]);
    (dir, server, tui)
}

/// Returns the line of `screen` that contains `text`.
fn line<'a>(screen: &'a str, text: &str) -> &'a str {
    screen
        .lines()
        .find(|l| l.contains(text))
        .unwrap_or_else(|| panic!("the screen shows {text:?}:\n{screen}"))
}

#[test]
fn switches_the_environment_with_j_and_enter() {
    let (_dir, _server, mut tui) = start(0);
    tui.send("1j");
    let before = tui.wait_for(&["DEV_KEY"]);
    print_capture("cursor on Staging, Development still selected", &before);
    assert!(
        line(&before, "Development").contains("* Development"),
        "Development stays selected until Enter"
    );
    tui.send("\r");
    let after = tui.wait_for(&["Secrets (3) [payments / staging]", "STAGING_KEY", "Ready"]);
    print_capture("after Enter on Staging", &after);
    assert!(line(&after, "Staging").contains("* Staging"));
    assert!(
        !after.contains("DEV_KEY"),
        "the rows of the previous environment are removed"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn switches_the_project_and_selects_its_dev_environment() {
    let (_dir, _server, mut tui) = start(0);
    tui.send("2j\r");
    let screen = tui.wait_for(&["Secrets (3) [website / dev]", "WEBSITE_DEV_KEY", "Ready"]);
    print_capture("after Enter on website", &screen);
    assert!(screen.contains("* website"));
    assert!(line(&screen, "Development").contains("* Development"));
    assert!(
        screen.contains("Production"),
        "the environments of website are listed"
    );
    assert!(
        !screen.contains("Staging"),
        "the environments of payments aren't listed"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn k_stops_at_the_first_row_and_j_stops_at_the_last_row() {
    let (_dir, _server, mut tui) = start(0);
    tui.send("1kkkk\r");
    tui.wait_for(&["Secrets (3) [payments / dev]", "DEV_KEY"]);
    tui.send("jjjjjj\r");
    let screen = tui.wait_for(&["Secrets (3) [payments / prod]", "PROD_KEY", "Ready"]);
    print_capture("after j past the last environment", &screen);
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn highlights_the_title_of_the_focused_pane_and_the_cursor_row() {
    let (_dir, _server, mut tui) = start(0);
    let magenta = vt100::Color::Idx(5);
    assert_eq!(
        tui.colors_of("Secrets (3)").0,
        magenta,
        "the Secrets pane has focus at startup"
    );
    tui.send("2");
    tui.wait_for(&["Projects (2)"]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        tui.colors_of("Projects (2)").0,
        magenta,
        "2 focuses the Projects pane"
    );
    assert_ne!(
        tui.colors_of("Secrets (3)").0,
        magenta,
        "the Secrets pane loses focus"
    );
    tui.send("j");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_ne!(
        tui.colors_of("website").1,
        vt100::Color::Default,
        "the cursor row has a background"
    );
    assert_eq!(
        tui.colors_of("* payments").1,
        vt100::Color::Default,
        "the selected row without the cursor has no background"
    );
    print_capture("Projects focused, cursor on website", &tui.screen());
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn discards_a_late_response_for_an_earlier_selection() {
    let (_dir, _server, mut tui) = start(1500);
    tui.send("1j\r");
    let loading = tui.wait_for(&["Secrets (3) [payments / staging]", "Loading secrets"]);
    print_capture("staging requested, response delayed", &loading);
    assert!(
        !loading.contains("DEV_KEY"),
        "the rows of the previous environment are removed at once"
    );
    tui.send("j\r");
    tui.wait_for(&["Secrets (3) [payments / prod]", "PROD_KEY", "Ready"]);
    // The staging response arrives 1.5 s after it was requested.
    std::thread::sleep(std::time::Duration::from_millis(2000));
    let screen = tui.screen();
    print_capture("2 s after the staging response arrived", &screen);
    assert!(
        screen.contains("PROD_KEY") && !screen.contains("STAGING_KEY"),
        "the late staging response is discarded:\n{screen}"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}
