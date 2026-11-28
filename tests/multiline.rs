//! Multi-line values: `\n` and `\\` in the Value field, and bracketed paste.

mod support;

use serde_json::json;
use support::writing::{FOLDERS, PROJECTS, send, shared, start, writes};
use support::{Server, TempDir, Tui, print_capture, write_cli};

const PEM: &str = "-----BEGIN KEY-----\nMIIBfixture\n-----END KEY-----\n";

fn paste(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~")
}

#[test]
fn a_typed_backslash_n_is_a_newline_and_a_typed_double_backslash_is_a_backslash() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "a");
    send(&mut tui, "MULTI\tline1\\nC:\\\\dir\r");
    send(&mut tui, "s\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![(
            "POST /api/v4/secrets/MULTI".to_owned(),
            shared("/", json!({"secretValue": "line1\nC:\\dir"}))
        )]
    );
}

#[test]
fn pasted_text_is_inserted_with_escaped_newlines_and_doesnt_save_the_pop_over() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "a");
    send(&mut tui, &paste("TLS\nKEY"));
    send(&mut tui, "\t");
    send(&mut tui, &paste(&PEM.replace('\n', "\r\n")));
    let screen = tui.wait_for(&[
        "Add secret",
        "TLSKEY",
        "-----BEGIN KEY-----\\nMIIBfixture\\n-----END KEY-----\\n",
    ]);
    print_capture("pasted PEM key", &screen);
    assert!(writes(&server).is_empty());
    send(&mut tui, "\r");
    tui.wait_for(&["1 pending change"]);
    send(&mut tui, "s\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![(
            "POST /api/v4/secrets/TLSKEY".to_owned(),
            shared("/", json!({"secretValue": PEM}))
        )]
    );
}

#[test]
fn an_unchanged_multi_line_value_doesnt_make_a_change_and_paste_is_disabled_at_exit() {
    let dir = TempDir::new();
    let secrets = json!({"secrets": [{"id": "s1", "secretKey": "TLS_KEY", "secretValue": PEM, "secretPath": "/", "type": "shared"}]});
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        ("/api/v4/secrets", secrets.to_string()),
        ("/api/v2/folders", FOLDERS.to_owned()),
    ]);
    write_cli(dir.path(), "0.45.15", &server.url);
    let mut tui = Tui::start(dir.path(), dir.path(), 30, 120);
    tui.wait_for(&["Ready", "TLS_KEY"]);
    send(&mut tui, "je");
    let screen = tui.wait_for(&["Edit secret", "-----BEGIN KEY-----\\nMIIBfixture"]);
    print_capture("multi-line value in the edit pop-over", &screen);
    send(&mut tui, "\r");
    tui.wait_for(&["Ready"]);
    send(&mut tui, "q");
    assert!(tui.wait_exit());
    let output = tui.output();
    assert!(output.contains("\x1b[?2004h"), "bracketed paste is enabled");
    let disabled = output
        .rfind("\x1b[?2004l")
        .expect("bracketed paste is disabled");
    assert!(
        disabled > output.rfind("\x1b[?2004h").unwrap_or(0),
        "bracketed paste is disabled after it is enabled"
    );
}
