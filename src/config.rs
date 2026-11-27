//! Reads the initial project and environment from the Infisical project config file.
//!
//! The rules are the rules of the Infisical CLI. The current directory is searched first, then
//! each parent directory up to the root. In each directory `.infisical.yaml` is read before
//! `.infisical.json`, and the first file found is used. `INFISICAL_PROJECT_ID` and
//! `INFISICAL_ENVIRONMENT` take precedence over the file. The Git branch override is matched
//! against the part of the current branch name after the last `/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The project and environment to select at startup. `None` uses the default selection.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Initial {
    pub project_id: Option<String>,
    pub environment: Option<String>,
}

/// Returns the initial selection for `cwd`, with the environment variables read by `var`.
///
/// # Errors
/// Returns a message when a config file exists but can't be read.
pub fn initial(cwd: &Path, var: impl Fn(&str) -> Option<String>) -> Result<Initial, String> {
    let file = find(cwd)?;
    let branch = current_branch(cwd);
    let var = |name: &str| var(name).filter(|v| !v.is_empty());
    let project_id = var("INFISICAL_PROJECT_ID").or_else(|| {
        file.as_ref()
            .map(|f| f.project_id.clone())
            .filter(|p| !p.is_empty())
    });
    let environment = var("INFISICAL_ENVIRONMENT")
        .or_else(|| file.as_ref().and_then(|f| f.environment(branch.as_deref())));
    Ok(Initial {
        project_id,
        environment,
    })
}

/// The settings of a project config file, in the same form for both file formats.
#[derive(Debug, Default)]
struct File {
    project_id: String,
    environment: String,
    branches: Vec<(String, String)>,
}

impl File {
    fn environment(&self, branch: Option<&str>) -> Option<String> {
        let branch = branch.map(|b| b.rsplit('/').next().unwrap_or(b));
        let from_branch = branch
            .and_then(|b| self.branches.iter().find(|(name, _)| name == b))
            .map(|(_, environment)| environment.clone());
        from_branch
            .or_else(|| Some(self.environment.clone()))
            .filter(|e| !e.is_empty())
    }
}

fn find(cwd: &Path) -> Result<Option<File>, String> {
    for dir in cwd.ancestors() {
        let yaml = dir.join(".infisical.yaml");
        if yaml.is_file() {
            return read(&yaml, parse_yaml).map(Some);
        }
        let json = dir.join(".infisical.json");
        if json.is_file() {
            return read(&json, parse_json).map(Some);
        }
    }
    Ok(None)
}

fn read(path: &Path, parse: fn(&str) -> Result<File, String>) -> Result<File, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{} can't be read: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{} can't be read: {e}", path.display()))
}

fn parse_yaml(text: &str) -> Result<File, String> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Yaml {
        #[serde(rename = "secrets-management")]
        secrets_management: SecretsManagement,
    }
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "kebab-case")]
    struct SecretsManagement {
        project_id: String,
        environment: String,
        default_environment: String,
        overrides: Overrides,
        mappings: Mappings,
    }
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "kebab-case")]
    struct Overrides {
        git_branch: Vec<BranchOverride>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct BranchOverride {
        branch: String,
        environment: String,
    }
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "kebab-case")]
    struct Mappings {
        git_branch_to_environment: HashMap<String, String>,
    }

    let yaml: Yaml = if text.trim().is_empty() {
        Yaml::default()
    } else {
        serde_saphyr::from_str(text).map_err(|e| e.to_string())?
    };
    let sm = yaml.secrets_management;
    // The older keys are read only when the newer keys aren't set.
    let environment = if sm.environment.is_empty() {
        sm.default_environment
    } else {
        sm.environment
    };
    let branches = if sm.overrides.git_branch.is_empty() {
        sm.mappings.git_branch_to_environment.into_iter().collect()
    } else {
        sm.overrides
            .git_branch
            .into_iter()
            .map(|o| (o.branch, o.environment))
            .collect()
    };
    Ok(File {
        project_id: sm.project_id,
        environment,
        branches,
    })
}

fn parse_json(text: &str) -> Result<File, String> {
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct Json {
        workspace_id: String,
        default_environment: String,
        git_branch_to_environment_mapping: Option<HashMap<String, String>>,
    }
    let json: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(File {
        project_id: json.workspace_id,
        environment: json.default_environment,
        branches: json
            .git_branch_to_environment_mapping
            .unwrap_or_default()
            .into_iter()
            .collect(),
    })
}

/// Returns the branch checked out in the Git repository that contains `cwd`.
///
/// `.git/HEAD` is read directly, so the `git` executable isn't needed. A `.git` file, which a
/// worktree or a submodule has, contains the path of the Git directory.
fn current_branch(cwd: &Path) -> Option<String> {
    let dot_git = cwd
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|p| p.exists())?;
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let target = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
        if target.is_absolute() {
            target
        } else {
            dot_git.parent()?.join(target)
        }
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    head.trim()
        .strip_prefix("ref: refs/heads/")
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{File, parse_yaml};

    #[test]
    fn branch_override_matches_the_last_part_of_the_branch_name() {
        let file = File {
            project_id: String::new(),
            environment: "dev".to_owned(),
            branches: vec![("staging".to_owned(), "stg".to_owned())],
        };
        assert_eq!(
            file.environment(Some("release/staging")).as_deref(),
            Some("stg")
        );
        assert_eq!(file.environment(Some("staging-2")).as_deref(), Some("dev"));
        assert_eq!(file.environment(None).as_deref(), Some("dev"));
    }

    #[test]
    fn yaml_reads_the_older_keys_only_when_the_newer_keys_are_not_set() {
        let old = parse_yaml("secrets-management:\n  project-id: p\n  default-environment: qa\n  mappings:\n    git-branch-to-environment:\n      main: prod\n").expect("valid YAML");
        assert_eq!(
            (old.environment.as_str(), old.branches.as_slice()),
            ("qa", [("main".to_owned(), "prod".to_owned())].as_slice())
        );
        let new = parse_yaml("secrets-management:\n  project-id: p\n  environment: dev\n  default-environment: qa\n  overrides:\n    git-branch:\n      - branch: main\n        environment: live\n  mappings:\n    git-branch-to-environment:\n      main: prod\n").expect("valid YAML");
        assert_eq!(
            (new.environment.as_str(), new.branches.as_slice()),
            ("dev", [("main".to_owned(), "live".to_owned())].as_slice())
        );
    }

    #[test]
    fn yaml_accepts_flow_style_and_comments() {
        let file = parse_yaml("version: 1\ngeneral: {}\n# linked by infisical init\nsecrets-management:\n    project-id: \"abc\" # quoted\n").expect("valid YAML");
        assert_eq!(file.project_id, "abc");
    }
}
