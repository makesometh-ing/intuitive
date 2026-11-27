# Intuitive: read-only Infisical TUI

## Problem Statement

Infisical does not include a full-screen secret browser. Browsing projects, environments and folders requires separate CLI commands or a browser. The prototype will prove that an existing Infisical login can be used to browse live data in a Doppler-style terminal interface.

## Solution

Build a Rust application with [Ratatui](https://ratatui.rs/). Put Environments above Projects on the left. Put Secrets on the right, with folder paths and separate name and value columns. Put the current path filter and status below Secrets. Start with `/` selected so all readable shared secrets in the selected environment are listed.

## User Stories

1. As an Infisical user, I want the TUI to use my existing CLI login, so that I can start without signing in again.
2. As an Infisical user, I want startup to report the installed CLI version, so that I can identify the version when a command fails.
3. As an Infisical user, I want a startup error when the CLI is missing or lacks a required command, so that I can fix the problem before opening the TUI.
4. As an Infisical user, I want a startup error when my session is missing or expired, so that I can sign in separately.
5. As an Infisical user, I want server errors reported separately from login errors, so that I can fix the correct problem.
6. As an Infisical user, I want to browse my projects and their environments, so that I can select the data to display.
7. As a developer, I want the linked project and environment selected from a config file in my current directory or a parent directory, so that I can launch the TUI from a subdirectory.
8. As a developer, I want the Git branch override applied to the initial environment, so that I start in the environment for my branch.
9. As an Infisical user, I want to see all readable shared secrets under `/`, so that I can browse an environment without opening every folder.
10. As an Infisical user, I want to see every accessible folder path, including empty folders, so that I can filter the list to a folder.
11. As an Infisical user, I want to see each secret's path, so that I can distinguish keys with the same name in different folders.
12. As an Infisical user, I want secret values masked by default, so that I can browse without exposing them.
13. As an Infisical user, I want to reveal the selected secret value, so that I can read it when needed.
14. As an Infisical user, I want keyboard navigation and a help screen, so that I can browse without a mouse.
15. As an Infisical user, I want a resize message on small terminals, so that I can make room for the three panes.
16. As a developer, I want automated terminal tests and a live terminal capture, so that I can verify the same workflow against test data and a real instance.

## Implementation Decisions

- Before opening the full-screen TUI, log the detected CLI version and the required commands. Reject a missing CLI or an incompatible command. Use command behavior to determine compatibility. Do not reject an otherwise compatible CLI based on its version number.
- Use `infisical login status --json` to check the active user session and get the server URL. Call `infisical user get token --plain` only after a valid session is verified. Keep the token in memory. Do not access the CLI's credential store or initiate login. If the session cannot be used without an authentication prompt, exit with instructions to sign in separately.
- Open the full-screen TUI after the CLI session is verified. Load the project list from the API in a worker thread. The Status pane shows `Loading projects` until the list arrives. When the project list request fails, restore the terminal and exit with the server diagnostic.
- Use the Infisical API to list projects and their environments. Fetch folders and secrets for the selected environment as needed. List folders separately to include empty folders. Do not expand secret references or include imports or personal overrides in the secret list.
- Search the current directory first. Continue through parent directories to the filesystem root. In each directory prefer `.infisical.yaml` over `.infisical.json`. Use the first config file found. For the initial project, prefer `INFISICAL_PROJECT_ID` over the configured project. For the initial environment, prefer `INFISICAL_ENVIRONMENT`, then the Git branch override, then the configured environment. Match the part of the branch name after the last slash. Without a configured selection, start in the first project and prefer its `dev` environment if present. Otherwise use its first environment. Report inaccessible configured projects or environments without silently substituting a different one.
- Press `1` for Environments, `2` for Projects or `3` for Secrets. Press `j` or `k` to move within the active pane. Press Enter to select a project, an environment or a path row. Press `?` for all prototype commands. Press `?` or Esc to close the help pop-over. Press `q` to quit.
- In the Secrets pane, show a path row for each folder, including empty folders. Show the secrets of a folder below its path row. Press Enter on a path row to set the path filter to that path. Press `/` to type a path in the Filter pane. Press Enter to apply the typed path or Esc to cancel it.
- Start the path filter at `/` on launch and on environment changes. `/` shows secrets from all accessible paths. A narrower path includes that folder and its descendants. The list will show the current environment only. Clear the previous environment's rows when the selection changes.
- In the Secrets pane, a secret row has three boxes: path, name and value. Press `h` or `l` to move the focus to the box on the left or right in the row under the cursor. The focused box has a distinct border. Press `y` to copy the full text of the focused box to the clipboard, not the text that fits in the box. Copying a masked value copies the value. The value stays masked on the screen. Clipboard contents are never written to the screen, stdout, stderr or diagnostics. The clipboard is written by the platform clipboard command: `pbcopy` on macOS, `wl-copy` or `xclip -selection clipboard` on Linux. Tests put a test clipboard command first in `PATH`.
- The help pop-over groups every shortcut under General, Environments & Projects, Secrets and Filter. Each group has a distinct heading. Key labels are aligned. Groups are separated by a blank line. One line says how to close the pop-over. Shortcuts for editing or saving aren't listed in the read-only version.
- Render masked values by default. Press `v` to reveal or mask the selected value. Mask it again when the selection changes. Do not display tokens or secret values in diagnostics.
- Reserve at least ten terminal columns for each project name, environment name, secret path, secret name and secret value. Reserve one row in each list and one secret row in the Secrets pane. Check the minimum size against the same layout that draws the panes. Show `resize the terminal to see all the panes` when the terminal cannot fit the layout. Restore the panes when it fits again.
- Keep CLI session handling separate from Infisical API requests. Keep the project ID, environment slug, folder path and secret ID for each result. Later write operations will use these values to identify the intended secret independently of the current selection. Do not add a write queue or write requests in this slice.

## Testing Decisions

Run integration tests against the compiled binary in a pseudo-terminal. Substitute a CLI executable in `PATH` and a local HTTP server. Use test data only. Verify output, requests and terminal state. Do not test private functions or create app interfaces only for test doubles.

| Build step | Required proof |
| --- | --- |
| Startup | Show the test results for an absent CLI, an unsupported CLI command, signed-out and expired sessions, an API failure and a compatible CLI at a different version. Check that failures exit before full-screen mode starts. Capture startup diagnostics. Check that the diagnostics do not contain the test token. |
| Browse | Run the binary from a nested directory. Verify config selection, Git branch overrides and legacy JSON support. Capture the project and environment lists. Check that `/` shows secrets in nested folders. Verify an empty folder, duplicate keys in different paths and the narrower path filter. Switch projects and environments. Check that stale secret rows are not shown. |
| Terminal | Send the documented keys in a pseudo-terminal. Capture the full-screen panes and help. Show masked and revealed values using test data. Resize below the minimum width and back. Capture the resize message and restored panes. |
| Live read-only run | Launch the same binary with a real CLI login. Browse projects, environments, paths and keys. Show a terminal capture with values masked. Keep live project names, folder paths and key names out of public artifacts. Do not write to Infisical during this run. |

Provide the test command, result and relevant terminal capture for each step before it is marked complete. A build or an API response alone is not proof of a working terminal interface.

## Out of Scope

- Adding, editing, moving or deleting secrets.
- Staging local edits and syncing them to Infisical.
- Logging in, switching organizations or managing credentials from the TUI.
- Creating projects, environments or folders.

## Further Notes

A future API rename can retain the original secret's version history. Moving a secret creates a new record at the destination. The new record starts its own version history. Document this behavior when move support is added.
