//! Reads the existing Infisical login from the `infisical` CLI.
//!
//! The CLI is the only source of the session. This module doesn't read the CLI's credential store
//! and doesn't start a login. `infisical login status --json` is called first. The token is read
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
    /// The installed CLI doesn't support a command that intuitive runs.
    Unsupported {
        command: &'static str,
        version: String,
    },
    /// The CLI doesn't have a user session.
    NotSignedIn,
    /// The user session of the CLI is expired.
    Expired,
    /// The CLI couldn't verify the session with the Infisical server.
    Unverified { domain: String, state: String },
    /// `infisical login status --json` failed without JSON output. `lines` are the lines of its stderr.
    Unreadable { lines: Vec<String> },
    /// A CLI command failed or returned output that can't be read.
    Command {
        command: &'static str,
        detail: String,
    },
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CliMissing => write!(
                f,
                "The Infisical CLI isn't installed. `infisical` wasn't found in PATH."
            ),
            Self::Unsupported { command, version } => {
                write!(
                    f,
                    "The installed Infisical CLI ({version}) doesn't support `{command}`. Install a newer Infisical CLI."
                )
            }
            Self::NotSignedIn => write!(
                f,
                "The Infisical CLI isn't signed in. Run `infisical login`, then start intuitive again."
            ),
            Self::Expired => write!(
                f,
                "The Infisical CLI session is expired. Run `infisical login`, then start intuitive again."
            ),
            Self::Unverified { domain, state } => {
                write!(
                    f,
                    "The Infisical CLI couldn't verify the session with the server at {domain} (state: {state})."
                )
            }
            Self::Unreadable { lines } => {
                writeln!(f, "The Infisical CLI couldn't read a login session:")?;
                for line in lines {
                    writeln!(f, "  {line}")?;
                }
                write!(f, "Fix the CLI session, then start intuitive again.")
            }
            Self::Command { command, detail } => write!(f, "`{command}` failed: {detail}"),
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
    let output = run(VERSION, &["--version"])?;
    if !output.success {
        return Err(output.failure(VERSION));
    }
    Ok(output.stdout.trim().to_owned())
}

/// Returns the verified user session of the Infisical CLI.
///
/// `version` is the output of [`cli_version`]. It is shown when the CLI doesn't support a command.
///
/// # Errors
/// Returns an error when the CLI doesn't have a verified user session, or when a command isn't supported.
pub fn load(version: &str) -> Result<Session, SessionError> {
    let output = run(STATUS, &["login", "status", "--json", "--silent"])?;
    output.check_supported(STATUS, version)?;
    // `login status` exits with status 1 when the session isn't authenticated, and still prints JSON.
    let status: Status = serde_json::from_str(&output.stdout).map_err(|_| output.unreadable())?;
    let session = status
        .sessions
        .into_iter()
        .find(|s| s.principal_type.as_deref() == Some("user"))
        .ok_or(SessionError::NotSignedIn)?;
    let state = session.verification.map(|v| v.state).unwrap_or_default();
    match session.status.as_str() {
        "expired" => return Err(SessionError::Expired),
        "authenticated" if state == "verified" => {}
        "authenticated" => {
            return Err(SessionError::Unverified {
                domain: session.domain,
                state,
            });
        }
        _ => return Err(SessionError::NotSignedIn),
    }

    let output = run(TOKEN, &["user", "get", "token", "--plain", "--silent"])?;
    output.check_supported(TOKEN, version)?;
    if !output.success {
        return Err(output.failure(TOKEN));
    }
    let token = output.stdout.trim().to_owned();
    if token.is_empty() {
        return Err(SessionError::Command {
            command: TOKEN,
            detail: "the command printed an empty token".to_owned(),
        });
    }
    Ok(Session {
        api_url: api_url(&session.domain),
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

struct Output {
    success: bool,
    stdout: String,
    stderr: String,
}

impl Output {
    /// The CLI's command parser reports unknown commands and flags on stderr.
    fn check_supported(&self, command: &'static str, version: &str) -> Result<(), SessionError> {
        if !self.success
            && (self.stderr.contains("unknown command")
                || self.stderr.contains("unknown flag")
                || self.stderr.contains("unknown shorthand flag"))
        {
            return Err(SessionError::Unsupported {
                command,
                version: version.to_owned(),
            });
        }
        Ok(())
    }

    fn unreadable(&self) -> SessionError {
        let lines: Vec<String> = self
            .stderr
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        if lines.is_empty() {
            return self.failure(STATUS);
        }
        SessionError::Unreadable { lines }
    }

    fn failure(&self, command: &'static str) -> SessionError {
        let detail = if self.stderr.trim().is_empty() {
            "the command didn't print a readable result".to_owned()
        } else {
            self.stderr.trim().to_owned()
        };
        SessionError::Command { command, detail }
    }
}

fn run(command: &'static str, args: &[&str]) -> Result<Output, SessionError> {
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
    Ok(Output {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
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
