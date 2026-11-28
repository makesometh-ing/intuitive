//! Startup diagnostics when the CLI, the session or the server can't be used.

mod support;

use support::{Cli, Reply, Server, TOKEN, TempDir, Tui, cli_calls, print_capture, session_json};

const PROJECTS: &str = r#"{"projects":[{"id":"p1","name":"payments","environments":[{"name":"Development","slug":"dev"}]}]}"#;
const SECRETS: &str = r#"{"secrets":[]}"#;
/// The stderr of `infisical login status --json` 0.45.15 when `INFISICAL_PROFILE` is set to an unknown profile.
const PROFILE_ERROR: &str = "error: profile not found: profile 'does-not-exist' (selected via INFISICAL_PROFILE environment variable) does not exist. Run [infisical profile list] to see available profiles, or [infisical login --save-as does-not-exist] to create it";
const USER_ERROR: &str = "Unable to read logged-in user details";

/// Runs the binary until it exits with a failure status, and returns its output.
fn run_to_failure(dir: &TempDir, label: &str) -> String {
    let mut tui = Tui::start(dir.path(), dir.path(), 24, 100);
    assert!(
        !tui.wait_exit(),
        "{label}: the binary exits with a failure status"
    );
    let output = tui.output();
    print_capture(label, output.trim_end());
    assert!(!output.contains(TOKEN), "{label}: the token isn't written");
    output
}

/// Runs the binary until it exits, checks that it stayed out of full-screen mode, and returns its output.
fn run_failing(dir: &TempDir, label: &str) -> String {
    let output = run_to_failure(dir, label);
    assert!(
        !output.contains("\x1b[?1049h"),
        "{label}: the full-screen TUI isn't opened"
    );
    output
}

/// Runs the binary until it exits after the project list fails, checks that the full-screen TUI
/// was closed before the diagnostic, and returns its output.
fn run_failing_projects(dir: &TempDir, label: &str) -> String {
    let output = run_to_failure(dir, label);
    let closed = output
        .rfind("\x1b[?1049l")
        .unwrap_or_else(|| panic!("{label}: the full-screen TUI is closed"));
    assert!(
        output[closed..].contains("intuitive: The Infisical server"),
        "{label}: the diagnostic is written after the terminal is restored"
    );
    output
}

#[test]
fn reports_a_missing_cli() {
    let dir = TempDir::new();
    let output = run_failing(&dir, "CLI not in PATH");
    assert!(
        output.contains("The Infisical CLI isn't installed. `infisical` wasn't found in PATH.")
    );
}

#[test]
fn reports_an_unsupported_login_status_command_with_the_cli_version() {
    let dir = TempDir::new();
    let mut cli = Cli::verified("0.43.0", "http://127.0.0.1:1");
    cli.status = Reply::fail("", "Error: unknown flag: --json");
    cli.write(dir.path());
    let output = run_failing(&dir, "login status --json not supported");
    assert!(output.contains("The installed Infisical CLI (infisical version 0.43.0) doesn't support `infisical login status --json`."));
    assert!(
        !cli_calls(dir.path())
            .iter()
            .any(|c| c.starts_with("user get token")),
        "the token isn't requested"
    );
}

#[test]
fn reports_a_signed_out_cli_without_requesting_the_token() {
    let dir = TempDir::new();
    let mut cli = Cli::verified("0.45.15", "http://127.0.0.1:1");
    cli.status = Reply::fail(r#"{"sessions":[]}"#, "");
    cli.write(dir.path());
    let output = run_failing(&dir, "signed out");
    assert!(output.contains(
        "The Infisical CLI isn't signed in. Run `infisical login`, then start intuitive again."
    ));
    assert!(
        !cli_calls(dir.path())
            .iter()
            .any(|c| c.starts_with("user get token")),
        "the token isn't requested"
    );
}

#[test]
fn reports_an_unknown_profile_with_each_line_of_the_cli_error() {
    let dir = TempDir::new();
    let mut cli = Cli::verified("0.45.15", "http://127.0.0.1:1");
    cli.status = Reply::fail("", &format!("{PROFILE_ERROR}\n{USER_ERROR}\n"));
    cli.write(dir.path());
    let output = run_failing(&dir, "unknown profile").replace("\r\n", "\n");
    assert!(output.contains(&format!(
        "intuitive: The Infisical CLI couldn't read a login session:\n  {PROFILE_ERROR}\n  {USER_ERROR}\nFix the CLI session, then start intuitive again.\n"
    )));
    assert!(
        !output.contains("infisical login status --json` failed"),
        "the command isn't repeated"
    );
    assert!(
        !cli_calls(dir.path())
            .iter()
            .any(|c| c.starts_with("user get token")),
        "the token isn't requested"
    );
}

#[test]
fn reports_an_expired_session_without_requesting_the_token() {
    let dir = TempDir::new();
    let mut cli = Cli::verified("0.45.15", "http://127.0.0.1:1");
    cli.status = Reply::fail(
        &session_json("expired", "http://127.0.0.1:1", "skipped"),
        "",
    );
    cli.write(dir.path());
    let output = run_failing(&dir, "expired session");
    assert!(output.contains(
        "The Infisical CLI session is expired. Run `infisical login`, then start intuitive again."
    ));
    assert!(
        !cli_calls(dir.path())
            .iter()
            .any(|c| c.starts_with("user get token")),
        "the token isn't requested"
    );
}

#[test]
fn reports_a_server_error_separately_from_login_errors() {
    let dir = TempDir::new();
    let server = Server::start(vec![(
        "/api/v1/projects",
        "HTTP 500 Internal Server Error".to_owned(),
    )]);
    Cli::verified("0.45.15", &server.url).write(dir.path());
    let output = run_failing_projects(&dir, "server returns HTTP 500");
    assert!(output.contains(&format!(
        "The Infisical server at {}/api returned HTTP 500 for the project list.",
        server.url
    )));
    assert!(
        !output.contains("infisical login"),
        "the diagnostic isn't a login diagnostic"
    );
}

#[test]
fn reports_an_unreachable_server() {
    let dir = TempDir::new();
    // Port 1 on the loopback interface doesn't accept connections.
    Cli::verified("0.45.15", "http://127.0.0.1:1").write(dir.path());
    let output = run_failing_projects(&dir, "server can't be reached");
    assert!(output.contains("The Infisical server at http://127.0.0.1:1/api can't be reached"));
    assert!(
        !output.contains("infisical login"),
        "the diagnostic isn't a login diagnostic"
    );
}

#[test]
fn starts_with_a_different_cli_version_that_supports_the_commands() {
    let dir = TempDir::new();
    let server = Server::start(vec![
        ("/api/v1/projects", PROJECTS.to_owned()),
        ("/api/v4/secrets", SECRETS.to_owned()),
    ]);
    Cli::verified("9.1.0", &server.url).write(dir.path());
    let mut tui = Tui::start(dir.path(), dir.path(), 24, 100);
    let screen = tui.wait_for(&["Ready", "* payments"]);
    print_capture("CLI version 9.1.0", &screen);
    assert!(
        tui.output()
            .contains("Infisical CLI: infisical version 9.1.0")
    );
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn opens_the_tui_before_the_project_list_arrives() {
    let dir = TempDir::new();
    let server = Server::start(vec![
        ("/api/v1/projects", format!("DELAY 3000\n{PROJECTS}")),
        ("/api/v4/secrets", SECRETS.to_owned()),
    ]);
    Cli::verified("0.45.15", &server.url).write(dir.path());
    let mut tui = Tui::start(dir.path(), dir.path(), 24, 100);
    let screen = tui.wait_for(&["Loading projects", "Environments (1)"]);
    print_capture("project list delayed", &screen);
    assert!(
        !screen.contains("payments") && !screen.contains("Development"),
        "the Projects and Environments panes are empty"
    );
    tui.send("2\r?");
    let screen = tui.wait_for(&["Press ? or Esc to close"]);
    print_capture("help while the project list is delayed", &screen);
    tui.send("?");
    let screen = tui.wait_for(&["Ready", "* payments", "* Development"]);
    print_capture("project list arrived", &screen);
    tui.send("q");
    assert!(tui.wait_exit());
}

#[test]
fn quits_before_the_project_list_arrives() {
    let dir = TempDir::new();
    let server = Server::start(vec![(
        "/api/v1/projects",
        format!("DELAY 10000\n{PROJECTS}"),
    )]);
    Cli::verified("0.45.15", &server.url).write(dir.path());
    let mut tui = Tui::start(dir.path(), dir.path(), 24, 100);
    tui.wait_for(&["Loading projects"]);
    tui.send("q");
    assert!(tui.wait_exit(), "q exits with a success status");
    assert!(
        tui.output().contains("\x1b[?1049l"),
        "the terminal is restored"
    );
}
