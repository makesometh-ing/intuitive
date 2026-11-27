//! Box focus with h and l, copying a box with y, and the grouped help pop-over.

mod support;

use support::{Server, TempDir, Tui, clipboard, print_capture, write_cli, write_clipboard};

const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"}]}]}"#;
const LONG_NAME: &str = "A_VERY_LONG_SECRET_NAME_THAT_IS_WIDER_THAN_THE_NAME_BOX_OF_THE_ROW";
const LONG_VALUE: &str =
    "postgres://user:clipboard-only-password@db.internal.example:5432/payments?sslmode=require";

fn start(clipboard_works: bool) -> (TempDir, Server, Tui) {
    let dir = TempDir::new();
    let secrets = format!(
        r#"{{"secrets":[{{"id":"s1","secretKey":"{LONG_NAME}","secretValue":"{LONG_VALUE}","secretPath":"/backend/services/payments-api","type":"shared"}}]}}"#
    );
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        ("/api/v4/secrets", secrets),
    ]);
    write_cli(dir.path(), "0.45.15", &server.url);
    write_clipboard(dir.path(), clipboard_works);
    let mut tui = Tui::start(dir.path(), dir.path(), 24, 110);
    tui.wait_for(&["Ready", "A_VERY_LONG"]);
    // The first row is the path row of `/`; the secret row follows the path row of its folder.
    tui.send("jj");
    settle();
    (dir, server, tui)
}

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

/// Returns the box of the cursor row that has the thick border: path, name or value.
fn focused_box(tui: &Tui) -> &'static str {
    let screen = tui.screen();
    let line = screen
        .lines()
        .find(|l| l.contains("A_VERY_LONG"))
        .expect("the secret row is drawn");
    let after = line
        .split('┃')
        .nth(1)
        .map(str::trim_start)
        .unwrap_or_default();
    if after.starts_with("/backend") {
        "path"
    } else if after.starts_with("A_VERY_LONG") {
        "name"
    } else if after.starts_with("********") {
        "value"
    } else {
        panic!("a box of the cursor row has a thick border:\n{screen}")
    }
}

#[test]
fn h_and_l_move_the_focus_across_the_boxes_and_stop_at_the_ends() {
    let (_dir, _server, mut tui) = start(true);
    assert_eq!(
        focused_box(&tui),
        "path",
        "the path box has the focus first"
    );
    let mut seen = Vec::new();
    for key in ["l", "l", "l", "h", "h", "h"] {
        tui.send(key);
        settle();
        seen.push(focused_box(&tui));
    }
    print_capture("value box focused", &{
        tui.send("ll");
        settle();
        tui.screen()
    });
    assert_eq!(seen, ["name", "value", "value", "name", "path", "path"]);
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn y_copies_the_full_text_of_the_focused_box() {
    let (dir, _server, mut tui) = start(true);
    tui.send("y");
    tui.wait_for(&["Copied the path of A_VERY_LONG"]);
    assert_eq!(
        clipboard(dir.path()).as_deref(),
        Some("/backend/services/payments-api")
    );
    tui.send("ly");
    let screen = tui.wait_for(&["Copied the name of A_VERY_LONG"]);
    print_capture("name copied", &screen);
    assert_eq!(
        clipboard(dir.path()).as_deref(),
        Some(LONG_NAME),
        "the full name is copied, not the text that fits in the box"
    );
    assert!(
        !screen.contains(LONG_NAME),
        "the name box shows only the text that fits"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn y_copies_a_masked_value_and_keeps_it_masked() {
    let (dir, _server, mut tui) = start(true);
    tui.send("lly");
    let screen = tui.wait_for(&["Copied the value of A_VERY_LONG"]);
    print_capture("masked value copied", &screen);
    assert_eq!(clipboard(dir.path()).as_deref(), Some(LONG_VALUE));
    assert!(screen.contains("********"), "the value stays masked");
    assert!(
        !tui.output().contains("clipboard-only-password"),
        "the copied value isn't written to the terminal"
    );
    tui.send("q");
    assert!(tui.wait_exit());
    assert!(
        !tui.output().contains("clipboard-only-password"),
        "the copied value isn't written at exit"
    );
}

#[test]
fn reports_a_failed_clipboard_command_without_the_text() {
    let (dir, _server, mut tui) = start(false);
    tui.send("lly");
    let screen = tui.wait_for(&["The clipboard command"]);
    print_capture("clipboard command failed", &screen);
    assert!(
        screen.contains("failed"),
        "the Status pane says that the command failed:\n{screen}"
    );
    assert_eq!(clipboard(dir.path()), None);
    assert!(
        !tui.output().contains("clipboard-only-password"),
        "the value isn't written to the terminal"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn groups_the_help_by_pane_with_aligned_keys_and_one_close_hint() {
    let (_dir, _server, mut tui) = start(true);
    tui.send("?");
    let screen = tui.wait_for(&["Press ? or Esc to close"]);
    print_capture("grouped help", &screen);
    for heading in ["General", "Environments & Projects", "Secrets", "Filter"] {
        assert!(
            screen
                .lines()
                .any(|l| l.contains(&format!("│ {heading} "))
                    || l.contains(&format!("  {heading}  "))),
            "the help has the heading {heading}:\n{screen}"
        );
    }
    for action in [
        "focus the left box",
        "focus the right box",
        "copy the full box text",
    ] {
        assert!(
            screen.contains(action),
            "the Secrets group lists {action:?}"
        );
    }
    assert_eq!(screen.matches("to close").count(), 1, "one close hint");
    for key in ["a", "d", "e", "s"] {
        assert!(
            !screen
                .lines()
                .any(|l| l.contains(&format!("   {key}          "))),
            "the help doesn't list the key {key}:\n{screen}"
        );
    }
    for word in ["edit", "add", "sync", "save"] {
        assert!(
            !screen.lines().any(|l| l.contains(&format!(" {word} "))),
            "the help doesn't list {word:?}:\n{screen}"
        );
    }
    // The action text of every key in a column starts at the same column.
    let starts: std::collections::HashSet<usize> = [
        "focus the Environments pane",
        "open this help",
        "select the highlighted row",
        "quit",
    ]
    .iter()
    .map(|action| {
        let line = screen
            .lines()
            .find(|l| l.contains(action))
            .expect("the action is listed");
        line[..line.find(action).expect("the action is in the line")]
            .chars()
            .count()
    })
    .collect();
    assert_eq!(
        starts.len(),
        1,
        "the actions of the left column are aligned"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}
