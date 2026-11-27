//! Reads the existing Infisical login from the `infisical` CLI.
//!
//! The CLI is the only source of the session: this module never reads the CLI's credential store
//! and never starts a login. `infisical login status --json` is called first. The token is read
//! only after a verified user session is found, because `infisical user get token` starts an
//! interactive login when the session is missing or expired.

use std::fmt;
use std::process::{Command, Stdio};

use serde::Deserialize;

/// A verified Infisical user session.
pub struct Session {
    /// Base URL of the Infisical API, for example `https://app.infisical.com/api`.
    pub api_url: String,
    /// Bearer token of the session. It is kept in memory only.
    pub token: String,
}

/// Why the Infisical CLI session can't be used.
#[derive(Debug)]
pub enum SessionError {
    /// The `infisical` executable isn't in `PATH`.
    CliMissing,
    /// A CLI command failed or returned output that can't be read.
    Command {
        command: &'static str,
        detail: String,
    },
    /// The CLI doesn't report a verified user session.
    NotSignedIn,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CliMissing => write!(
                f,
                "The Infisical CLI isn't installed. `infisical` wasn't found in PATH."
            ),
            Self::Command { command, detail } => write!(f, "`{command}` failed: {detail}"),
            Self::NotSignedIn => write!(
                f,
                "The Infisical CLI isn't signed in. Run `infisical login`, then start intuitive again."
            ),
        }
    }
}

impl std::error::Error for SessionError {}

const VERSION: &str = "infisical --version";
const STATUS: &str = "infisical login status --json";
const TOKEN: &str = "infisical user get token --plain";

/// Returns the version line that `infisical --version` prints.
///
/// # Errors
/// Returns [`SessionError::CliMissing`] when `infisical` isn't in `PATH`.
pub fn cli_version() -> Result<String, SessionError> {
    run(VERSION, &["--version"]).map(|out| out.trim().to_owned())
}

/// Returns the verified user session of the Infisical CLI.
///
/// # Errors
/// Returns [`SessionError::NotSignedIn`] when the CLI doesn't report a verified user session.
pub fn load() -> Result<Session, SessionError> {
    let status = run(STATUS, &["login", "status", "--json", "--silent"]).map_err(|e| match e {
        // `login status` exits with status 1 when there isn't a session.
        SessionError::Command { .. } => SessionError::NotSignedIn,
        other => other,
    })?;
    let status: Status = serde_json::from_str(&status).map_err(|e| SessionError::Command {
        command: STATUS,
        detail: e.to_string(),
    })?;
    let domain = status
        .sessions
        .into_iter()
        .find(|s| {
            s.principal_type.as_deref() == Some("user")
                && s.status == "authenticated"
                && s.verification
                    .as_ref()
                    .is_some_and(|v| v.state == "verified")
        })
        .map(|s| s.domain)
        .ok_or(SessionError::NotSignedIn)?;
    let token = run(TOKEN, &["user", "get", "token", "--plain", "--silent"])?
        .trim()
        .to_owned();
    if token.is_empty() {
        return Err(SessionError::Command {
            command: TOKEN,
            detail: "the command printed an empty token".to_owned(),
        });
    }
    Ok(Session {
        api_url: api_url(&domain),
        token,
    })
}

/// The CLI reports the domain without the `/api` suffix that the API routes start with.
fn api_url(domain: &str) -> String {
    format!(
        "{}/api",
        domain.trim_end_matches('/').trim_end_matches("/api")
    )
}

fn run(command: &'static str, args: &[&str]) -> Result<String, SessionError> {
    let output = Command::new("infisical")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                SessionError::CliMissing
            } else {
                SessionError::Command {
                    command,
                    detail: e.to_string(),
                }
            }
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(SessionError::Command {
            command,
            detail: format!("{} {stderr}", output.status),
        });
    }
    String::from_utf8(output.stdout).map_err(|e| SessionError::Command {
        command,
        detail: e.to_string(),
    })
}

#[derive(Deserialize)]
struct Status {
    sessions: Vec<StatusSession>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusSession {
    #[serde(default)]
    principal_type: Option<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    verification: Option<Verification>,
}

#[derive(Deserialize)]
struct Verification {
    state: String,
}

#[cfg(test)]
mod tests {
    use super::api_url;

    #[test]
    fn api_url_has_one_api_suffix() {
        assert_eq!(api_url("https://example.com"), "https://example.com/api");
        assert_eq!(api_url("https://example.com/"), "https://example.com/api");
        assert_eq!(
            api_url("https://example.com/api"),
            "https://example.com/api"
        );
    }
}
