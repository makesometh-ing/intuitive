//! Adding, editing and deleting secrets as pending changes, and syncing them with s.

mod support;

use serde_json::{Value, json};
use support::{Server, TOKEN, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"}]}]}"#;
const SECRETS: &str = r#"{"secrets":[{"id":"s1","secretKey":"API_KEY","secretValue":"value-one","secretPath":"/","type":"shared"},{"id":"s2","secretKey":"DATABASE_URL","secretValue":"value-two","secretPath":"/backend","type":"shared"}]}"#;
const FOLDERS: &str = r#"{"folders":[{"relativePath":"/backend"}]}"#;

/// The rows of the Secrets pane at start, from the top: the path row of `/`, `API_KEY`, the path
/// row of `/backend` and `DATABASE_URL`.
fn start(routes: Vec<(&str, String)>) -> (TempDir, Server, Tui) {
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

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

/// Types `keys` and waits until the binary has applied them.
fn send(tui: &mut Tui, keys: &str) {
    tui.send(keys);
    settle();
}

/// Returns the method, the path and the body of each request that isn't a `GET`, in order.
fn writes(server: &Server) -> Vec<(String, Value)> {
    server
        .requests()
        .into_iter()
        .filter(|r| r.method != "GET")
        .map(|r| (r.target(), r.body))
        .collect()
}

/// Returns the number of times the secrets were read.
fn secret_reads(server: &Server) -> usize {
    server
        .requests()
        .iter()
        .filter(|r| r.path == "/api/v4/secrets")
        .count()
}

fn shared(path: &str, extra: Value) -> Value {
    let mut body =
        json!({"projectId": "p1", "environment": "dev", "secretPath": path, "type": "shared"});
    for (key, value) in extra.as_object().expect("extra is an object") {
        body[key] = value.clone();
    }
    body
}

/// Returns the text of the Status pane, with its lines joined by spaces.
fn status(tui: &Tui) -> String {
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
fn wait_for_status(tui: &Tui, text: &str) {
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
fn assert_hidden(tui: &Tui, values: &[&str]) {
    let screen = tui.screen();
    for value in values {
        assert!(
            !screen.contains(value),
            "the screen doesn't show {value}:\n{screen}"
        );
    }
}

#[test]
fn adds_two_secrets_and_syncs_them_in_order() {
    let after = r#"{"secrets":[{"id":"s1","secretKey":"API_KEY","secretValue":"value-one","secretPath":"/","type":"shared"},{"id":"s3","secretKey":"NEW_KEY","secretValue":"new-value-1","secretPath":"/","type":"shared"},{"id":"s2","secretKey":"DATABASE_URL","secretValue":"value-two","secretPath":"/backend","type":"shared"}]}"#;
    let (_dir, server, mut tui) = start(vec![("/api/v4/secrets", after.to_owned())]);

    send(&mut tui, "a");
    tui.wait_for(&["Add secret", "Path", "Name", "Value"]);
    send(&mut tui, "NEW_KEY\tnew-value-1");
    print_capture("add pop-over", &tui.screen());
    send(&mut tui, "\r");
    let screen = tui.wait_for(&["+ /", "NEW_KEY", "1 pending change, press s to sync"]);
    print_capture("pending add", &screen);
    assert_hidden(&tui, &["new-value-1"]);

    // The cursor is on NEW_KEY. The next row is the path row of `/backend`.
    send(&mut tui, "ja");
    // `j`, `k`, `q`, `?` and `/` are typed into the field. Ctrl-J moves to the Value field.
    send(&mut tui, "jkq?/\nv2");
    send(&mut tui, "\r");
    tui.wait_for(&["+ /backend", "jkq?/", "2 pending changes, press s to sync"]);

    send(&mut tui, "s");
    let screen = tui.wait_for(&["Sync 2 changes", "add / NEW_KEY", "add /backend jkq?/"]);
    print_capture("sync confirmation", &screen);
    assert_hidden(&tui, &["new-value-1", "v2"]);
    send(&mut tui, "\x1b");
    assert!(
        writes(&server).is_empty(),
        "Esc closes the confirmation without a request"
    );
    tui.wait_for(&["2 pending changes"]);

    send(&mut tui, "s");
    send(&mut tui, "\r");
    let screen = tui.wait_for(&["Synced 2 changes"]);
    print_capture("after the sync", &screen);
    assert_eq!(
        writes(&server),
        vec![
            (
                "POST /api/v4/secrets/NEW_KEY".to_owned(),
                shared("/", json!({"secretValue": "new-value-1"}))
            ),
            (
                "POST /api/v4/secrets/jkq%3F%2F".to_owned(),
                shared("/backend", json!({"secretValue": "v2"}))
            ),
        ]
    );
    assert_eq!(
        secret_reads(&server),
        2,
        "the secrets are read again after the sync"
    );
    assert!(
        !screen.contains("+ /"),
        "the stored secrets don't have a marker:\n{screen}"
    );
    assert_hidden(&tui, &["new-value-1", "v2"]);
    assert!(!tui.output().contains(TOKEN));
}

#[test]
fn rejects_an_empty_name_whitespace_and_a_duplicate_name_and_esc_cancels() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "a\r");
    tui.wait_for(&["Enter a name"]);
    send(&mut tui, "BAD NAME\r");
    tui.wait_for(&["A name can't contain whitespace"]);
    for _ in 0.."BAD NAME".len() {
        send(&mut tui, "\x7f");
    }
    send(&mut tui, "API_KEY\r");
    let screen = tui.wait_for(&["API_KEY already exists in /"]);
    print_capture("duplicate name", &screen);
    send(&mut tui, "\x1b");
    tui.wait_for(&["Ready"]);
    assert!(!tui.screen().contains("Add secret"));

    // Up moves to the Path field. `backend/` is normalized to `/backend`.
    send(&mut tui, "a");
    send(&mut tui, "API_KEY\x1b[Abackend/\r");
    tui.wait_for(&["+ /backend", "1 pending change"]);
    send(&mut tui, "s\x1b");
    assert!(writes(&server).is_empty());
}

#[test]
fn keeps_a_failed_change_pending_and_reports_an_approval() {
    let (_dir, server, mut tui) = start(vec![
        (
            "POST /api/v4/secrets/FAILS",
            "HTTP 400 Bad Request".to_owned(),
        ),
        (
            "POST /api/v4/secrets/WAITS",
            r#"{"approval":{"id":"a1"}}"#.to_owned(),
        ),
    ]);
    send(&mut tui, "a");
    send(&mut tui, "FAILS\tone\r");
    send(&mut tui, "a");
    send(&mut tui, "WAITS\ttwo\r");
    tui.wait_for(&["2 pending changes"]);
    send(&mut tui, "s\r");
    wait_for_status(
        &tui,
        "Sync failed for / FAILS: HTTP 400: test error. 1 change waits for approval in Infisical",
    );
    print_capture("failed change and approval", &tui.screen());
    assert_eq!(
        writes(&server).len(),
        2,
        "the sync continues after a failed change"
    );
    send(&mut tui, "k");
    let screen = tui.wait_for(&["1 pending change, press s to sync", "FAILS"]);
    assert!(
        !screen.contains("WAITS"),
        "the change that waits for approval isn't pending"
    );
}

#[test]
fn edits_the_name_and_the_value_with_one_patch_request() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "je");
    let screen = tui.wait_for(&["Edit secret", "value-one"]);
    print_capture("edit pop-over", &screen);
    send(&mut tui, "\x7f\x7f\x7fTOKEN\t-2\r");
    let screen = tui.wait_for(&["~ /", "API_TOKEN", "1 pending change"]);
    print_capture("pending edit", &screen);
    assert_hidden(&tui, &["value-one"]);
    send(&mut tui, "s");
    tui.wait_for(&["edit / API_KEY: name, value"]);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![(
            "PATCH /api/v4/secrets/API_KEY".to_owned(),
            shared(
                "/",
                json!({"newSecretName": "API_TOKEN", "secretValue": "value-one-2"})
            )
        )]
    );
}

#[test]
fn an_edit_back_to_the_original_removes_the_change_and_a_value_edit_doesnt_rename() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "je\tx\r");
    tui.wait_for(&["1 pending change"]);
    send(&mut tui, "e\t\x7f\r");
    tui.wait_for(&["Ready"]);
    // A name that is used by the edited secret itself isn't a duplicate.
    send(&mut tui, "e\t-new\r");
    tui.wait_for(&["1 pending change"]);
    send(&mut tui, "s");
    tui.wait_for(&["edit / API_KEY: value"]);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![(
            "PATCH /api/v4/secrets/API_KEY".to_owned(),
            shared("/", json!({"secretValue": "value-one-new"}))
        )]
    );
}

#[test]
fn an_edit_of_a_pending_add_changes_the_add() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "a");
    send(&mut tui, "NEW_KEY\tfirst\r");
    send(&mut tui, "e\t\x7f\x7f\x7f\x7f\x7fsecond\r");
    tui.wait_for(&["+ /", "1 pending change"]);
    send(&mut tui, "s");
    tui.wait_for(&["add / NEW_KEY"]);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![(
            "POST /api/v4/secrets/NEW_KEY".to_owned(),
            shared("/", json!({"secretValue": "second"}))
        )]
    );
}

#[test]
fn deletes_a_secret_at_the_sync_and_blocks_its_edit() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "jjjd");
    let screen = tui.wait_for(&["- /backend", "DATABASE_URL", "1 pending change"]);
    print_capture("pending delete", &screen);
    send(&mut tui, "e");
    tui.wait_for(&["DATABASE_URL will be deleted. Press u first to edit it"]);
    send(&mut tui, "s");
    tui.wait_for(&["delete /backend DATABASE_URL"]);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![(
            "DELETE /api/v4/secrets/DATABASE_URL".to_owned(),
            shared("/backend", json!({}))
        )]
    );
}

#[test]
fn a_delete_removes_a_pending_add_and_replaces_a_pending_edit() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "a");
    send(&mut tui, "NEW_KEY\tvalue\r");
    tui.wait_for(&["1 pending change"]);
    send(&mut tui, "d");
    tui.wait_for(&["Ready"]);
    assert!(!tui.screen().contains("NEW_KEY"));

    // The cursor is on the path row of `/backend`, below the removed row.
    send(&mut tui, "ke\x7f\x7f\x7fX\r");
    tui.wait_for(&["~ /", "API_X"]);
    send(&mut tui, "d");
    tui.wait_for(&["- /", "API_KEY", "1 pending change"]);
    send(&mut tui, "s");
    tui.wait_for(&["delete / API_KEY"]);
    send(&mut tui, "\r");
    tui.wait_for(&["Synced 1 change"]);
    assert_eq!(
        writes(&server),
        vec![(
            "DELETE /api/v4/secrets/API_KEY".to_owned(),
            shared("/", json!({}))
        )]
    );
}

#[test]
fn u_undoes_an_add_an_edit_and_a_delete() {
    let (_dir, server, mut tui) = start(vec![]);
    send(&mut tui, "a");
    send(&mut tui, "NEW_KEY\tvalue\r");
    tui.wait_for(&["1 pending change"]);
    send(&mut tui, "u");
    tui.wait_for(&["Ready"]);
    assert!(!tui.screen().contains("NEW_KEY"));

    // The cursor is on the path row of `/backend`, below the removed row.
    send(&mut tui, "ke\x7f\x7f\x7fX\r");
    tui.wait_for(&["API_X", "1 pending change"]);
    send(&mut tui, "u");
    tui.wait_for(&["Ready", "API_KEY"]);
    assert!(!tui.screen().contains("API_X"));

    send(&mut tui, "d");
    tui.wait_for(&["- /", "1 pending change"]);
    send(&mut tui, "u");
    let screen = tui.wait_for(&["Ready"]);
    assert!(!screen.contains("- /"));
    send(&mut tui, "s");
    assert!(
        !tui.screen().contains("Sync "),
        "s without pending changes does nothing"
    );
    assert!(writes(&server).is_empty());
}
