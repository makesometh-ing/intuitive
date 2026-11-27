//! Writes text to the system clipboard with the platform clipboard command.
//!
//! macOS uses `pbcopy`. Other platforms use `wl-copy`, then `xclip -selection clipboard` when
//! `wl-copy` isn't installed. The text is written to the command's standard input. The command's
//! output is discarded, so it can't draw over the TUI. Errors never contain the copied text.

use std::io::Write;
use std::process::{Command, Stdio};

const COMMANDS: &[&[&str]] = if cfg!(target_os = "macos") {
    &[&["pbcopy"]]
} else {
    &[&["wl-copy"], &["xclip", "-selection", "clipboard"]]
};

/// Copies `text` to the clipboard.
///
/// # Errors
/// Returns a message without `text` when no clipboard command is installed or the command fails.
pub fn copy(text: &str) -> Result<(), String> {
    for command in COMMANDS {
        let child = Command::new(command[0])
            .args(&command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(format!(
                    "The clipboard command {} can't be started: {e}",
                    command[0]
                ));
            }
        };
        let written = child
            .stdin
            .take()
            .expect("stdin is piped")
            .write_all(text.as_bytes());
        let status = child
            .wait()
            .map_err(|e| format!("The clipboard command {} failed: {e}", command[0]))?;
        if written.is_err() || !status.success() {
            return Err(format!(
                "The clipboard command {} failed: {status}",
                command[0]
            ));
        }
        return Ok(());
    }
    let names: Vec<&str> = COMMANDS.iter().map(|c| c[0]).collect();
    Err(format!(
        "A clipboard command isn't installed: {}",
        names.join(" or ")
    ))
}
