//! The question to sync or discard pending changes before the selection changes or the binary
//! quits.

mod support;

use support::writing::{FOLDERS, SECRETS, send, wait_for_status, writes};
use support::{Server, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"},{"name":"Staging","slug":"staging"}]},{"id":"p2","name":"website","environments":[{"name":"Production","slug":"prod"}]}]}"#;
const QUESTION: &str = "1 change isn't synced";

/// Starts the binary in `payments / dev` with one pending add.
fn start_with_a_change(routes: Vec<(&str, String)>) -> (TempDir, Server, Tui) {
    let dir = TempDir::new();
    let mut all = vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        ("/api/v4/secrets?environment=dev", SECRETS.to_owned()),
        ("/api/v4/secrets", r#"{"secrets":[]}"#.to_owned()),
        ("/api/v2/folders", FOLDERS.to_owned()),
    ];
    all.extend(routes);
    let server = Server::start(all);
    write_cli(dir.path(), "0.45.15", &server.url);
    let mut tui = Tui::start(dir.path(), dir.path(), 30, 120);
    tui.wait_for(&["Ready", "DATABASE_URL"]);
    send(&mut tui, "a");
    send(&mut tui, "NEW_KEY\tvalue\r");
    tui.wait_for(&["1 pending change"]);
    (dir, server, tui)
}

#[test]
fn s_syncs_then_selects_the_other_environment() {
    let (_dir, server, mut tui) = start_with_a_change(vec![]);
    send(&mut tui, "1j\r");
    let screen = tui.wait_for(&[QUESTION, "s sync   d discard   Esc cancel"]);
    print_capture("unsynced changes", &screen);
    send(&mut tui, "s");
    tui.wait_for(&["[payments / staging]", "Synced 1 change"]);
    assert_eq!(writes(&server).len(), 1);
}

#[test]
fn d_discards_the_changes_and_selects_the_other_project() {
    let (_dir, server, mut tui) = start_with_a_change(vec![]);
    send(&mut tui, "2j\r");
    tui.wait_for(&[QUESTION]);
    send(&mut tui, "d");
    let screen = tui.wait_for(&["[website / prod]", "Ready"]);
    assert!(!screen.contains("NEW_KEY"));
    assert!(writes(&server).is_empty());
}

#[test]
fn esc_keeps_the_changes_and_the_selection() {
    let (_dir, server, mut tui) = start_with_a_change(vec![]);
    send(&mut tui, "1j\r");
    tui.wait_for(&[QUESTION]);
    send(&mut tui, "\x1b");
    let screen = tui.wait_for(&["[payments / dev]", "NEW_KEY", "1 pending change"]);
    assert!(!screen.contains(QUESTION));
    // Enter on the selected environment doesn't ask.
    send(&mut tui, "k\r");
    assert!(!tui.screen().contains(QUESTION));
    assert!(writes(&server).is_empty());
}

#[test]
fn q_asks_and_d_quits_without_a_request() {
    let (_dir, server, mut tui) = start_with_a_change(vec![]);
    send(&mut tui, "q");
    tui.wait_for(&[QUESTION]);
    send(&mut tui, "\x1b");
    tui.wait_for(&["1 pending change"]);
    send(&mut tui, "?");
    tui.wait_for(&["Press ? or Esc to close"]);
    send(&mut tui, "q");
    tui.wait_for(&[QUESTION]);
    send(&mut tui, "d");
    assert!(tui.wait_exit());
    assert!(writes(&server).is_empty());
}

#[test]
fn q_then_s_syncs_and_quits() {
    let (_dir, server, mut tui) = start_with_a_change(vec![]);
    send(&mut tui, "q");
    tui.wait_for(&[QUESTION]);
    send(&mut tui, "s");
    assert!(tui.wait_exit());
    assert_eq!(writes(&server).len(), 1);
}

#[test]
fn a_failed_change_keeps_the_selection() {
    let (_dir, server, mut tui) = start_with_a_change(vec![(
        "POST /api/v4/secrets/NEW_KEY",
        "HTTP 500 Error".to_owned(),
    )]);
    send(&mut tui, "1j\r");
    tui.wait_for(&[QUESTION]);
    send(&mut tui, "s");
    wait_for_status(&tui, "Sync failed for / NEW_KEY: HTTP 500: test error");
    let screen = tui.wait_for(&["[payments / dev]", "NEW_KEY"]);
    print_capture("failed sync keeps the selection", &screen);
    assert_eq!(writes(&server).len(), 1);
}
