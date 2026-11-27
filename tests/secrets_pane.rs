//! The Secrets pane: one row of bordered boxes for each secret, the cursor row and scrolling.

mod support;

use support::{Server, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"}]}]}"#;

fn start(keys: &[(&str, &str)]) -> (TempDir, Server, Tui) {
    let dir = TempDir::new();
    let secrets: Vec<String> = keys
        .iter()
        .map(|(path, key)| format!(r#"{{"id":"{key}","secretKey":"{key}","secretValue":"value-{key}","secretPath":"{path}","type":"shared"}}"#))
        .collect();
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        (
            "/api/v4/secrets",
            format!(r#"{{"secrets":[{}]}}"#, secrets.join(",")),
        ),
    ]);
    write_cli(dir.path(), "0.45.15", &server.url);
    let tui = Tui::start(dir.path(), dir.path(), 24, 110);
    tui.wait_for(&["Ready"]);
    (dir, server, tui)
}

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

#[test]
fn draws_each_secret_as_a_row_of_path_name_and_value_boxes() {
    let (_dir, _server, mut tui) = start(&[("/", "API_KEY"), ("/backend", "DATABASE_URL")]);
    let screen = tui.screen();
    print_capture("secret boxes", &screen);
    let line = screen
        .lines()
        .find(|l| l.contains("API_KEY"))
        .expect("the API_KEY row is drawn");
    let cells: Vec<&str> = line
        .split('│')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    assert_eq!(
        &cells[cells.len() - 3..],
        ["/", "API_KEY", "********"],
        "the row has a path box, a name box and a value box: {line:?}"
    );
    let widths: Vec<usize> = line
        .split('│')
        .filter(|c| !c.trim().is_empty())
        .map(|c| c.chars().count())
        .collect();
    let [path, name, value] = widths[widths.len() - 3..] else {
        panic!("three boxes: {line:?}")
    };
    assert!(
        value > name && value > path,
        "the value box is the widest: {line:?}"
    );
    let top = screen
        .lines()
        .position(|l| l.contains("API_KEY"))
        .expect("the row is drawn")
        - 1;
    assert!(
        screen
            .lines()
            .nth(top)
            .expect("the border line exists")
            .contains("┌"),
        "each row has a top border"
    );
    assert!(!screen.contains("value-"), "values are masked");
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn highlights_the_border_of_the_cursor_row() {
    let (_dir, _server, mut tui) = start(&[("/", "API_KEY"), ("/", "DATABASE_URL")]);
    let magenta = vt100::Color::Idx(5);
    assert_eq!(
        tui.colors_of("▾ /").0,
        magenta,
        "the path row of / has the cursor at startup"
    );
    assert_ne!(tui.colors_of("│API_KEY").0, magenta);
    tui.send("j");
    settle();
    assert_eq!(
        tui.colors_of("│API_KEY").0,
        magenta,
        "j moves the cursor to the first secret"
    );
    assert_ne!(tui.colors_of("│DATABASE_URL").0, magenta);
    tui.send("j");
    settle();
    assert_eq!(
        tui.colors_of("│DATABASE_URL").0,
        magenta,
        "j moves the cursor to the next row"
    );
    assert_ne!(tui.colors_of("│API_KEY").0, magenta);
    print_capture("cursor on the second row", &tui.screen());
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn scrolls_to_keep_the_cursor_row_visible() {
    let keys: Vec<String> = (0..20).map(|i| format!("KEY_{i:02}")).collect();
    let rows: Vec<(&str, &str)> = keys.iter().map(|k| ("/", k.as_str())).collect();
    let (_dir, _server, mut tui) = start(&rows);
    let first = tui.screen();
    assert!(
        first.contains("KEY_00") && !first.contains("KEY_19"),
        "the list starts at the top:\n{first}"
    );
    // The path row of `/` is the first row, so KEY_12 is 13 rows below it.
    tui.send(&"j".repeat(13));
    settle();
    let screen = tui.screen();
    print_capture("cursor on KEY_12", &screen);
    assert!(
        screen.contains("KEY_12") && !screen.contains("KEY_00"),
        "the list scrolls down to the cursor:\n{screen}"
    );
    assert_eq!(
        tui.colors_of("│KEY_12").0,
        vt100::Color::Idx(5),
        "KEY_12 has the cursor"
    );
    tui.send(&"k".repeat(13));
    settle();
    let back = tui.screen();
    assert!(
        back.contains("KEY_00"),
        "the list scrolls up to the cursor:\n{back}"
    );
    tui.send("q");
    assert!(tui.wait_exit());
}
