# Agent instructions

## Spec and tickets

`SPEC.md` is the spec for the current work. `TICKETS.jsonl` contains the tickets. Each line is one ticket as a JSON object. Track work only in `TICKETS.jsonl`. The finished read-only prototype spec and its tickets are in `specs/prototype/`.

1. Select the ticket with the lowest `id` and `status` `ready-for-agent`. Every ticket listed in its `blocked_by` must have `status` `done`, in `TICKETS.jsonl` or in `specs/prototype/TICKETS.jsonl`. Work on one ticket at a time. The tickets change the same app state and screen code.
2. Read the ticket and `SPEC.md`. When the ticket and the spec conflict, stop and ask the user.
3. Set `status` to `in-progress` and commit the change.
4. Implement the ticket. When the work changes a decision in `SPEC.md`, update `SPEC.md` in the same commit.
5. Post each item in `proof` in the chat. A build or an API response isn't proof of a working terminal interface. See "Terminal proof" below.
6. Set `status` to `done` only when every `acceptance` item passes and every `proof` item is posted. Commit and push.

Edit `TICKETS.jsonl` with `jq`, or rewrite only the line of the ticket. Keep one ticket on each line.

## Terminal proof

Automated tests run the compiled binary in a pseudo-terminal with test data. Keep these tests. For a screenshot, run the binary with test data in a background Rex session:

1. Start the session with `rex new` and `--shell=none --keep-open`. Don't ask a Rex app to display it.
2. Send keys with `rex send` and `rex send-key`.
3. Capture only the pane with `rex capture --trim --format=vt`.
4. Render the capture to PNG with `python scripts/vt-to-png.py CAPTURE.vt OUTPUT.png`. The script runs Charm's `freeze` with the colors and font of the user's terminal, without opening a window.
5. Open the PNG and check it before you post it. Then quit the binary and remove the session with `rex kill`.

Don't open Ghostty or another terminal app, and don't drive visible windows with `agent-desktop`. When a PNG can't be made without opening a window, report that.

## Live data

Live runs against the user's Infisical instance are read-only. A live run that writes needs the user's approval in chat for that run, and uses only the project that the user gives. Show their terminal captures with values masked. Live project names, folder paths and key names are kept out of commits.

## Rust coding rules

When writing or reviewing Rust, follow `CODING_RULES.md`. The guide is copied verbatim from https://microsoft.github.io/rust-guidelines/agents/all.txt. Its license is in `CODING_RULES_LICENSE.md`. The `M-MIMALLOC-APPS` recommendation does not apply to this project. Follow the dependency approval requirement below.

## Dependencies

Ratatui is the TUI library. Before you add any other dependency, research and rank the options. Then get the user's approval.
