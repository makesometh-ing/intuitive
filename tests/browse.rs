//! Startup and browsing of the first environment of the first project.

mod support;

use support::{Server, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[
  {"id":"p-payments","name":"payments","slug":"payments","type":"secret-manager","environments":[
    {"id":"e1","name":"Production","slug":"prod"},
    {"id":"e2","name":"Development","slug":"dev"},
    {"id":"e3","name":"Staging","slug":"staging"}]},
  {"id":"p-website","name":"website","slug":"website","type":"secret-manager","environments":[
    {"id":"e4","name":"Production","slug":"prod"}]}
]}"#;

const SECRETS: &str = r#"{"imports":[],"secrets":[
  {"id":"s3","secretKey":"PASSWORD","secretValue":"value-of-password","secretPath":"/backend/db","type":"shared"},
  {"id":"s1","secretKey":"API_KEY","secretValue":"value-of-api-key","secretPath":"/","type":"shared"},
  {"id":"s2","secretKey":"DATABASE_URL","secretValue":"value-of-database-url","secretPath":"/backend","type":"shared"},
  {"id":"s4","secretKey":"API_KEY","secretValue":"value-of-personal-key","secretPath":"/","type":"personal"}
]}"#;

#[test]
fn shows_the_secrets_of_the_first_project_in_all_folders_with_masked_values() {
    let dir = TempDir::new();
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        (
            "/api/v4/secrets?projectId=p-payments&environment=dev",
            SECRETS.to_owned(),
        ),
    ]);
    write_cli(dir.path(), "0.45.15-test", &server.url);

    let mut tui = Tui::start(dir.path(), dir.path(), 24, 110);
    let screen = tui.wait_for(&["Ready", "PASSWORD"]);
    print_capture("startup and browse", &screen);

    let output = tui.output();
    let version = output
        .find("Infisical CLI: infisical version 0.45.15-test")
        .expect("the CLI version is written");
    let full_screen = output
        .find("\x1b[?1049h")
        .expect("the alternate screen is entered");
    assert!(
        version < full_screen,
        "the CLI version is written before the full-screen TUI opens"
    );
    assert!(tui.alternate_screen());

    for text in [
        "Environments (1)",
        "* Development",
        "Production",
        "Staging",
        "Projects (2)",
        "* payments",
        "website",
        "Secrets (3) [payments / dev]",
        "Status",
        "Filter (/)",
    ] {
        assert!(screen.contains(text), "the screen shows {text:?}");
    }
    let rows: Vec<&str> = screen.lines().filter(|l| l.contains("********")).collect();
    assert_eq!(rows.len(), 3, "one row for each shared secret:\n{screen}");
    for (row, (path, key)) in rows.iter().zip([
        ("/", "API_KEY"),
        ("/backend", "DATABASE_URL"),
        ("/backend/db", "PASSWORD"),
    ]) {
        let words: Vec<&str> = row
            .split(|c: char| c.is_whitespace() || c == '│')
            .filter(|w| !w.is_empty())
            .collect();
        assert!(
            words.contains(&path) && words.contains(&key),
            "the row {row:?} shows {path} and {key}"
        );
    }
    assert!(
        !screen.contains("value-of-"),
        "secret values are masked:\n{screen}"
    );
    assert!(
        !output.contains(support::TOKEN),
        "the token isn't written to the terminal"
    );

    let requests = server.requests();
    assert!(
        requests.iter().all(|r| r.method == "GET"),
        "every request is a GET: {requests:?}"
    );
    let projects = requests
        .iter()
        .find(|r| r.path == "/api/v1/projects")
        .expect("the projects are requested");
    assert_eq!(
        projects.query.get("type").map(String::as_str),
        Some("secret-manager")
    );
    let secrets = requests
        .iter()
        .find(|r| r.path == "/api/v4/secrets")
        .expect("the secrets are requested");
    for (name, value) in [
        ("projectId", "p-payments"),
        ("environment", "dev"),
        ("secretPath", "/"),
        ("recursive", "true"),
        ("expandSecretReferences", "false"),
        ("includeImports", "false"),
        ("includePersonalOverrides", "false"),
    ] {
        assert_eq!(
            secrets.query.get(name).map(String::as_str),
            Some(value),
            "the secrets request sets {name}"
        );
    }

    tui.send("q");
    assert!(tui.wait_exit(), "q exits with a success status");
    assert!(!tui.alternate_screen(), "the terminal is restored after q");
}

#[test]
fn selects_the_first_environment_when_the_first_project_has_no_dev_environment() {
    let dir = TempDir::new();
    let projects = PROJECTS
        .replace(r#""slug":"dev""#, r#""slug":"qa""#)
        .replace("Development", "QA");
    let server = Server::start(vec![
        ("/api/v1/projects", projects),
        (
            "/api/v4/secrets?projectId=p-payments&environment=prod",
            SECRETS.to_owned(),
        ),
    ]);
    write_cli(dir.path(), "0.45.15-test", &server.url);

    let mut tui = Tui::start(dir.path(), dir.path(), 24, 110);
    let screen = tui.wait_for(&["Ready", "Secrets (3) [payments / prod]", "* Production"]);
    print_capture("first environment when dev doesn't exist", &screen);
    tui.send("q");
    assert!(tui.wait_exit());
}
