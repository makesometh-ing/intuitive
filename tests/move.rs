//! Moving a secret to a different path, and creating the missing folders of an add or a move.

mod support;

use serde_json::{Value, json};
use support::print_capture;
use support::writing::{send, shared, start, wait_for_status, writes};

fn folder(name: &str, parent: &str) -> (String, Value) {
    (
        "POST /api/v2/folders".to_owned(),
        json!({"projectId": "p1", "environment": "dev", "name": name, "path": parent}),
    )
}

fn moved(id: &str, from: &str, to: &str) -> (String, Value) {
    (
        "POST /api/v4/secrets/move".to_owned(),
        json!({
            "projectId": "p1",
            "sourceEnvironment": "dev",
            "sourceSecretPath": from,
            "destinationEnvironment": "dev",
            "destinationSecretPath": to,
            "secretIds": [id],
            "shouldOverwrite": false,
        }),
    )
}

#[test]
fn moves_a_secret_to_a_missing_folder() {
    let (_dir, server, mut tui) = start(vec![]);
    // Up moves from the Name field to the Path field, with the cursor after `/`.
    send(&mut tui, "je\x1b[Abackend/db\r");
    let screen = tui.wait_for(&["▾ /backend/db", "~ /backend/db", "1 pending change"]);
    print_capture("pending move", &screen);
    send(&mut tui, "s");
    let screen = tui.wait_for(&["move / API_KEY to /backend/db"]);
    print_capture("sync confirmation with a move", &screen);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![folder("db", "/backend"), moved("s1", "/", "/backend/db")]
    );
}

#[test]
fn shows_the_same_path_rows_for_a_pending_move_and_after_the_sync() {
    // After the sync, the server returns API_KEY in `/new/nested`, and the folders `/new` and
    // `/new/nested`.
    let after = r#"{"secrets":[{"id":"s9","secretKey":"API_KEY","secretValue":"value-one","secretPath":"/new/nested","type":"shared"},{"id":"s2","secretKey":"DATABASE_URL","secretValue":"value-two","secretPath":"/backend","type":"shared"}]}"#;
    let folders = r#"{"folders":[{"relativePath":"/backend"},{"relativePath":"/new"},{"relativePath":"/new/nested"}]}"#;
    let (_dir, _server, mut tui) = start(vec![
        ("/api/v4/secrets", after.to_owned()),
        ("/api/v2/folders", folders.to_owned()),
    ]);
    send(&mut tui, "je\x1b[Anew/nested\r");
    let screen = tui.wait_for(&["▾ /new/nested", "~ /new/nested", "1 pending change"]);
    print_capture("pending move to a new nested folder", &screen);
    assert_eq!(path_rows(&screen), ["/", "/backend", "/new/nested"]);
    send(&mut tui, "s\r");
    let screen = tui.wait_for(&["Synced 1 change"]);
    print_capture("after the sync of the move", &screen);
    assert_eq!(path_rows(&screen), ["/", "/backend", "/new/nested"]);
}

/// Returns the paths of the path rows of the Secrets pane, from top to bottom.
fn path_rows(screen: &str) -> Vec<&str> {
    screen
        .lines()
        .filter_map(|l| l.split("▾ ").nth(1))
        .map(|rest| rest.split_whitespace().next().unwrap_or_default())
        .collect()
}

#[test]
fn moves_and_renames_a_secret_with_a_move_and_a_patch_request() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "je\x7f\x7f\x7fX\x1b[Abackend\r");
    send(&mut tui, "s");
    tui.wait_for(&["move / API_KEY to /backend: name"]);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![
            moved("s1", "/", "/backend"),
            (
                "PATCH /api/v4/secrets/API_KEY".to_owned(),
                shared("/backend", json!({"newSecretName": "API_X"}))
            ),
        ]
    );
}

#[test]
fn creates_each_missing_folder_from_the_top_for_a_move_and_an_add() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "je\x1b[Aa/b\r");
    send(&mut tui, "a\x1b[A/c\tNEW_KEY\tvalue\r");
    tui.wait_for(&["2 pending changes"]);
    send(&mut tui, "s\r");
    tui.wait_for(&["Synced 2 changes"]);
    assert_eq!(
        writes(&server),
        vec![
            folder("a", "/"),
            folder("b", "/a"),
            moved("s1", "/", "/a/b"),
            folder("c", "/a/b"),
            (
                "POST /api/v4/secrets/NEW_KEY".to_owned(),
                shared("/a/b/c", json!({"secretValue": "value"}))
            ),
        ]
    );
}

#[test]
fn keeps_a_moved_secret_pending_at_its_new_path_when_the_patch_request_fails() {
    // After the move, the server returns API_KEY in `/backend` with a new ID.
    let after = r#"{"secrets":[{"id":"s9","secretKey":"API_KEY","secretValue":"value-one","secretPath":"/backend","type":"shared"},{"id":"s2","secretKey":"DATABASE_URL","secretValue":"value-two","secretPath":"/backend","type":"shared"}]}"#;
    let (_dir, server, mut tui) = start(vec![
        ("/api/v4/secrets", after.to_owned()),
        (
            "PATCH /api/v4/secrets/API_KEY",
            "HTTP 400 Bad Request".to_owned(),
        ),
        ("PATCH /api/v4/secrets/API_KEY", "{}".to_owned()),
    ]);
    send(&mut tui, "je\x7f\x7f\x7fX\x1b[Abackend\r");
    send(&mut tui, "s\r");
    wait_for_status(
        &tui,
        "Sync failed for /backend API_KEY: HTTP 400: test error",
    );
    send(&mut tui, "k");
    let screen = tui.wait_for(&["~ /backend", "API_X", "1 pending change"]);
    print_capture("edit pending at the new path", &screen);
    assert!(
        !screen.contains("API_KEY"),
        "the moved secret is shown once, with its pending name:\n{screen}"
    );
    send(&mut tui, "s");
    tui.wait_for(&["edit /backend API_KEY: name"]);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    let patch = (
        "PATCH /api/v4/secrets/API_KEY".to_owned(),
        shared("/backend", json!({"newSecretName": "API_X"})),
    );
    assert_eq!(
        writes(&server),
        vec![moved("s1", "/", "/backend"), patch.clone(), patch]
    );
}
