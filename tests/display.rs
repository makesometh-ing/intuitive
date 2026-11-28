//! Value reveal, the help pop-over and the message for a terminal below the minimum size.

mod support;

use support::{Server, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"}]}]}"#;
const SECRETS: &str = r#"{"secrets":[
    {"id":"s1","secretKey":"API_KEY","secretValue":"value-API_KEY","secretPath":"/","type":"shared"},
    {"id":"s2","secretKey":"DATABASE_URL","secretValue":"value-DATABASE_URL","secretPath":"/backend","type":"shared"}
]}"#;
const RESIZE: &str = "resize the terminal to see all the panes";
const HELP: &str = "reveal or mask the value";

fn start() -> (TempDir, Server, Tui) {
    let dir = TempDir::new();
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        ("/api/v4/secrets", SECRETS.to_owned()),
    ]);
    write_cli(dir.path(), "0.45.15", &server.url);
    let tui = Tui::start(dir.path(), dir.path(), 24, 110);
    tui.wait_for(&["Ready", "API_KEY"]);
    (dir, server, tui)
}

/// Moves the cursor from the path row of `/` to the API_KEY row.
fn to_api_key(tui: &mut Tui) {
    tui.send("j");
    settle();
}

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

#[test]
fn reveals_and_masks_the_value_under_the_cursor_with_v() {
    let (_dir, _server, mut tui) = start();
    assert!(
        !tui.screen().contains("value-"),
        "values are masked at startup"
    );
    to_api_key(&mut tui);
    tui.send("v");
    let screen = tui.wait_for(&["value-API_KEY"]);
    print_capture("API_KEY revealed", &screen);
    assert!(
        !screen.contains("value-DATABASE_URL"),
        "only the value under the cursor is revealed:\n{screen}"
    );
    tui.send("v");
    settle();
    let screen = tui.screen();
    print_capture("API_KEY masked again", &screen);
    assert!(
        !screen.contains("value-"),
        "v masks the value again:\n{screen}"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn masks_the_value_again_when_the_cursor_moves() {
    let (_dir, _server, mut tui) = start();
    to_api_key(&mut tui);
    tui.send("v");
    tui.wait_for(&["value-API_KEY"]);
    tui.send("j");
    settle();
    let screen = tui.screen();
    print_capture("cursor moved after a reveal", &screen);
    assert!(!screen.contains("value-"), "j masks the value:\n{screen}");
    tui.send("k");
    settle();
    assert!(
        !tui.screen().contains("value-"),
        "the value stays masked when the cursor moves back"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn opens_help_with_question_mark_and_closes_it_with_question_mark_or_esc() {
    let (_dir, _server, mut tui) = start();
    let magenta = vt100::Color::Idx(5);
    tui.send("?");
    let screen = tui.wait_for(&[
        "Help",
        "focus the Environments pane",
        "focus the Projects pane",
        "focus the Secrets pane",
        "move down",
        "move up",
        "select the highlighted row",
        "filter by the path row",
        "type a path to filter by",
        HELP,
        "quit",
    ]);
    print_capture("help", &screen);
    tui.send("jv");
    settle();
    tui.send("?");
    settle();
    let screen = tui.screen();
    assert!(!screen.contains(HELP), "? closes help:\n{screen}");
    assert_eq!(
        tui.colors_of("▾ /").0,
        magenta,
        "j doesn't move the cursor from the path row of / while help is open"
    );
    assert!(
        !screen.contains("value-"),
        "v doesn't reveal a value while help is open:\n{screen}"
    );
    tui.send("?");
    tui.wait_for(&[HELP]);
    tui.send("\x1b");
    settle();
    let screen = tui.screen();
    print_capture("help closed with Esc", &screen);
    assert!(!screen.contains(HELP), "Esc closes help:\n{screen}");
    tui.send("?");
    tui.wait_for(&[HELP]);
    tui.send("q");
    assert!(tui.wait_exit(), "q quits while help is open");
}

#[test]
fn asks_for_a_wider_terminal_and_draws_the_panes_again_when_it_is_wide_enough() {
    let (_dir, _server, mut tui) = start();
    tui.resize(24, 60);
    let screen = tui.wait_for(&[RESIZE]);
    print_capture("terminal too narrow", &screen);
    assert_eq!(
        screen.trim(),
        RESIZE,
        "only the message is shown:\n{screen}"
    );
    tui.resize(24, 110);
    tui.wait_for(&["Secrets (3)", "API_KEY", "Ready"]);
    settle();
    let screen = tui.screen();
    print_capture("panes after the resize", &screen);
    assert!(
        !screen.contains(RESIZE),
        "the message is removed:\n{screen}"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn asks_for_a_taller_terminal_and_draws_the_panes_again_when_it_is_tall_enough() {
    let (_dir, _server, mut tui) = start();
    tui.resize(7, 110);
    let screen = tui.wait_for(&[RESIZE]);
    print_capture("terminal too short", &screen);
    assert_eq!(
        screen.trim(),
        RESIZE,
        "only the message is shown:\n{screen}"
    );
    tui.resize(24, 110);
    tui.wait_for(&["Secrets (3)", "API_KEY", "Ready"]);
    settle();
    assert!(!tui.screen().contains(RESIZE), "the message is removed");
    tui.send("q");
    assert!(tui.wait_exit());
}
