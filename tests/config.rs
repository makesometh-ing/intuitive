//! Initial project and environment from the project config file and the environment variables.

mod support;

use std::path::{Path, PathBuf};

use support::{Server, TempDir, Tui, print_capture, write_cli};

const PROJECTS: &str = r#"{"projects":[
  {"id":"p-payments","name":"payments","environments":[
    {"name":"Development","slug":"dev"},{"name":"Staging","slug":"staging"},{"name":"Production","slug":"prod"}]},
  {"id":"p-website","name":"website","environments":[
    {"name":"Development","slug":"dev"},{"name":"Production","slug":"prod"}]}
]}"#;

/// A repository in a temporary directory, with a nested working directory and a test CLI.
struct Repo {
    dir: TempDir,
    server: Server,
}

impl Repo {
    fn new() -> Self {
        let dir = TempDir::new();
        let server = Server::start(vec![
            ("/api/v1/projects", PROJECTS.to_owned()),
            ("/api/v4/secrets", r#"{"secrets":[]}"#.to_owned()),
        ]);
        std::fs::create_dir_all(dir.path().join("bin")).expect("bin can be created");
        std::fs::create_dir_all(dir.path().join("repo/services/api"))
            .expect("the nested directory can be created");
        write_cli(&dir.path().join("bin"), "0.45.15", &server.url);
        Self { dir, server }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.root().join(name);
        std::fs::create_dir_all(path.parent().expect("a file has a parent"))
            .expect("the parent can be created");
        std::fs::write(path, text).expect("the file can be written");
    }

    /// Starts the binary in the nested directory and returns the screen once secrets are loaded or a notice is shown.
    fn run(&self, label: &str, env: &[(&str, &str)], expected: &[&str]) -> String {
        let cwd = self.root().join("services/api");
        let mut tui = Tui::start_with_env(&cwd, &self.dir.path().join("bin"), 24, 110, env);
        let screen = tui.wait_for(expected);
        print_capture(label, &screen);
        tui.send("q");
        assert!(tui.wait_exit(), "{label}: q exits");
        screen
    }
}

fn path_text(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn reads_yaml_from_a_parent_directory() {
    let repo = Repo::new();
    repo.write(".infisical.yaml", "version: 1\ngeneral: {}\nsecrets-management:\n  project-id: p-website\n  environment: prod\n");
    repo.run(
        "YAML in a parent directory",
        &[],
        &[
            "Secrets (3) [website / prod]",
            "* website",
            "* Production",
            "Ready",
        ],
    );
}

#[test]
fn reads_legacy_json() {
    let repo = Repo::new();
    repo.write(".infisical.json", r#"{"workspaceId":"p-payments","defaultEnvironment":"staging","gitBranchToEnvironmentMapping":null}"#);
    repo.run(
        "legacy JSON",
        &[],
        &["Secrets (3) [payments / staging]", "* Staging", "Ready"],
    );
}

#[test]
fn reads_yaml_before_json_in_the_same_directory() {
    let repo = Repo::new();
    repo.write(
        ".infisical.yaml",
        "secrets-management:\n  project-id: p-website\n  environment: dev\n",
    );
    repo.write(
        ".infisical.json",
        r#"{"workspaceId":"p-payments","defaultEnvironment":"prod"}"#,
    );
    repo.run(
        "YAML and JSON in one directory",
        &[],
        &["Secrets (3) [website / dev]", "Ready"],
    );
}

#[test]
fn reads_the_nearest_file_first() {
    let repo = Repo::new();
    repo.write(
        ".infisical.yaml",
        "secrets-management:\n  project-id: p-website\n",
    );
    repo.write(
        "services/.infisical.json",
        r#"{"workspaceId":"p-payments","defaultEnvironment":"prod"}"#,
    );
    repo.run(
        "JSON nearer than YAML",
        &[],
        &["Secrets (3) [payments / prod]", "Ready"],
    );
}

#[test]
fn applies_the_git_branch_override_to_the_last_part_of_the_branch_name() {
    let repo = Repo::new();
    repo.write(
        ".infisical.yaml",
        "secrets-management:\n  project-id: p-payments\n  environment: dev\n  overrides:\n    git-branch:\n      - branch: staging\n        environment: staging\n",
    );
    repo.write(".git/HEAD", "ref: refs/heads/release/staging\n");
    repo.run(
        "branch release/staging",
        &[],
        &["Secrets (3) [payments / staging]", "Ready"],
    );
}

#[test]
fn applies_the_legacy_json_branch_mapping() {
    let repo = Repo::new();
    repo.write(".infisical.json", r#"{"workspaceId":"p-payments","defaultEnvironment":"dev","gitBranchToEnvironmentMapping":{"main":"prod"}}"#);
    repo.write(".git/HEAD", "ref: refs/heads/main\n");
    repo.run(
        "legacy JSON branch mapping",
        &[],
        &["Secrets (3) [payments / prod]", "Ready"],
    );
}

#[test]
fn environment_variables_take_precedence_over_the_file() {
    let repo = Repo::new();
    repo.write(
        ".infisical.yaml",
        "secrets-management:\n  project-id: p-payments\n  environment: dev\n",
    );
    repo.write(".git/HEAD", "ref: refs/heads/main\n");
    repo.run(
        "INFISICAL_PROJECT_ID",
        &[("INFISICAL_PROJECT_ID", "p-website")],
        &["Secrets (3) [website / dev]", "Ready"],
    );
    repo.run(
        "INFISICAL_ENVIRONMENT",
        &[("INFISICAL_ENVIRONMENT", "prod")],
        &["Secrets (3) [payments / prod]", "Ready"],
    );
}

#[test]
fn reports_an_inaccessible_project_without_selecting_another() {
    let repo = Repo::new();
    repo.write(
        ".infisical.yaml",
        "secrets-management:\n  project-id: p-missing\n",
    );
    let screen = repo.run(
        "inaccessible project",
        &[],
        &["Configured project p-missing isn't available"],
    );
    assert!(
        !screen.contains("* payments") && !screen.contains("* website"),
        "a project isn't selected:\n{screen}"
    );
    assert!(
        repo.server
            .requests()
            .iter()
            .all(|r| r.path != "/api/v4/secrets"),
        "secrets aren't requested"
    );
}

#[test]
fn reports_a_missing_environment_without_selecting_another() {
    let repo = Repo::new();
    repo.write(
        ".infisical.yaml",
        "secrets-management:\n  project-id: p-website\n  environment: staging\n",
    );
    let screen = repo.run(
        "missing environment",
        &[],
        &["Configured environment staging isn't in website"],
    );
    assert!(
        screen.contains("* website"),
        "the configured project is selected"
    );
    assert!(
        !screen.contains("* Development") && !screen.contains("* Production"),
        "an environment isn't selected:\n{screen}"
    );
}

#[test]
fn reports_an_invalid_config_file_before_the_tui_opens() {
    let repo = Repo::new();
    repo.write(".infisical.json", "{ not json");
    let cwd = repo.root().join("services/api");
    let mut tui = Tui::start(&cwd, &repo.dir.path().join("bin"), 24, 110);
    assert!(!tui.wait_exit(), "an invalid config file stops startup");
    let output = tui.output();
    print_capture("invalid config file", output.trim_end());
    assert!(output.contains(&format!(
        "{}/.infisical.json can't be read",
        path_text(&repo.root())
    )));
    assert!(!output.contains("\x1b[?1049h"));
}

#[test]
fn uses_the_default_selection_without_a_config_file() {
    let repo = Repo::new();
    repo.run(
        "no config file",
        &[],
        &["Secrets (3) [payments / dev]", "Ready"],
    );
}
