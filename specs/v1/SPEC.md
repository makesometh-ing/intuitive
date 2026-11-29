# Intuitive v1: add, edit, move and delete Infisical secrets

## Problem Statement

Intuitive 0.1.0 is read-only. To add, change, move or delete a secret, an Infisical user leaves the TUI and uses the Infisical web app or the CLI. The CLI can't rename a secret or move it to a different path. The Doppler TUI lets a user change secrets in place, review the changes, then save them in one step. Infisical users don't have an equivalent.

## Solution

Add the Doppler TUI write workflow to Intuitive. In the Secrets pane:

- `a` opens a pop-over to add a secret.
- `e` opens a pop-over to edit the path, name and value of the secret under the cursor.
- `d` marks the secret under the cursor for deletion.
- `u` undoes the pending change of the secret under the cursor.
- `s` shows the pending changes and syncs them to Infisical after confirmation.

The pop-over has three fields: path, name and value. Enter saves the pop-over as a pending change on your laptop. Infisical isn't changed until the sync. Pending changes are marked in the Secrets pane. Intuitive asks to sync or discard pending changes before it changes the environment or quits.

The read-only behaviour in `specs/prototype/SPEC.md` stays the same, except where this spec changes it.

## User Stories

1. As an Infisical user, I want the TUI to open before the project list loads, so that I can see that startup is waiting for the server.
2. As an Infisical user, I want to press `a` to add a secret, so that I don't have to leave the TUI.
3. As an Infisical user, I want the add pop-over to start with the path of the row under the cursor, so that I add the secret to the folder I'm looking at.
4. As an Infisical user, I want to enter the path, name and value in one pop-over, so that I create a secret in one step.
5. As an Infisical user, I want to move between the fields of the pop-over with Tab and Shift-Tab, Down and Up, or Ctrl-J and Ctrl-K, so that `j` and `k` can be typed in a field.
6. As an Infisical user, I want Enter to save the pop-over as a pending change, so that I can review my changes before Infisical is changed.
7. As an Infisical user, I want Esc to close the pop-over without a change, so that I can stop an edit.
8. As an Infisical user, I want to press `e` to edit the path, name and value of a secret, so that I can change all three in one step.
9. As an Infisical user, I want the pop-over to show the current value in plain text, so that I can edit it.
10. As an Infisical user, I want a rename to keep the secret's version history, so that I don't lose its earlier values.
11. As an Infisical user, I want to move a secret to a different path, so that I can reorganize my folders.
12. As an Infisical user, I want missing folders to be created when I add or move a secret to a new path, so that I don't have to create folders in the web app first.
13. As an Infisical user, I want to press `d` to mark a secret for deletion, so that I can delete it at the next sync.
14. As an Infisical user, I want a secret marked for deletion to stay in the list until the sync, so that I can see what will be deleted.
15. As an Infisical user, I want each pending change marked in the Secrets pane, so that I can see which secrets will change.
16. As an Infisical user, I want the Status pane to show the number of pending changes, so that I know that a sync is necessary.
17. As an Infisical user, I want to press `u` to undo the pending change of a secret, so that I can correct a mistake before the sync.
18. As an Infisical user, I want two edits of the same secret to become one pending change, so that the sync sends only the final state.
19. As an Infisical user, I want a deleted pending secret to disappear without a request, so that a secret that I added by mistake isn't created.
20. As an Infisical user, I want to press `s` to see every pending change before it's sent, so that I can check it.
21. As an Infisical user, I want the sync confirmation not to show values, so that values aren't exposed on the screen.
22. As an Infisical user, I want each change sent in the order I made it, so that a sync gives the result I expect.
23. As an Infisical user, I want a failed change to stay pending with its error, so that I can fix it and sync again.
24. As an Infisical user, I want the list read again from Infisical after a sync, so that I see the stored result.
25. As an Infisical user, I want to be told when a change waits for approval in Infisical, so that I know it isn't applied yet.
26. As an Infisical user, I want a prompt to sync, discard or cancel before I change the project or environment with pending changes, so that I don't lose my changes.
27. As an Infisical user, I want the same prompt before I quit with pending changes, so that I don't lose my changes.
28. As an Infisical user, I want an empty name, a name with whitespace or a duplicate name in the same path to be rejected in the pop-over, so that I don't sync a change that will fail.
29. As an Infisical user, I want to enter and paste multi-line values, for example PEM keys, so that I can store them without other tools.
30. As an Infisical user, I want secret references such as `${OTHER_KEY}` to be saved unchanged, so that a sync doesn't replace them with their values.
31. As an Infisical user, I want the help pop-over to list the write keys and the pop-over keys, so that I can find them.
32. As an Infisical user, I want the README to say that a move starts a new version history, so that I know the effect before I move a secret.
33. As a developer, I want automated terminal tests that check every write request sent to the test server, so that I can verify the sync without an Infisical account.
34. As a developer, I want a screenshot of each new pop-over with test data, so that I can check the layout.

## Implementation Decisions

### Startup

- Open the full-screen TUI after the CLI session is verified. Load the project list from the API in a worker thread. The Status pane shows `Loading projects` until the list arrives. When the project list request fails, restore the terminal and exit with the server diagnostic.

### Pending changes

- Pending changes are kept in memory for the selected environment only. They are lost when the binary exits. Intuitive doesn't write them to a file.
- There is at most one pending change for each secret. Each pending change is one of these kinds:
  - **add**: path, name and value of a new secret.
  - **edit**: the secret ID and its original path and name, with the new path, name and value.
  - **delete**: the secret ID and its path and name.
- A new change to a secret is merged with its pending change:
  - An edit of a pending add changes the add.
  - An edit of a pending edit changes the edit. When the new path, name and value are equal to the original, the pending change is removed.
  - A delete of a pending add removes the add.
  - A delete of a pending edit becomes a delete of the original secret.
  - A secret with a pending delete can't be edited. Press `u` first.
- The Secrets pane shows each secret with its pending path, name and value. A marker in the path box shows the kind of change: `+` for add, `~` for edit and `-` for delete. The border of a changed row has a color for each kind. A deleted secret stays in the list until the sync.
- `/` and each folder that directly contains a secret, including a pending secret, have a path row in the Secrets pane. A folder without secrets doesn't have a path row, before or after a sync. To filter by that folder, type its path in the Filter pane. This replaces the path row for each empty folder in `specs/prototype/SPEC.md`.
- When there are pending changes, the Status pane shows their count, for example `3 pending changes, press s to sync`.
- `u` removes the pending change of the secret under the cursor.

### Pop-over for add and edit

- `a` and `e` work in the Secrets pane. `a` works on a path row or a secret row. `e` works only on a secret row. `e` on a path row does nothing.
- The pop-over has three fields: Path, Name and Value. The focused field has a distinct border. The cursor starts in the Name field.
- For `a`, Path starts with the path of the row under the cursor, or with the current path filter when the list is empty. Name and Value start empty.
- For `e`, the fields start with the pending path, name and value of the secret. The value is shown in plain text in the pop-over. It's masked again in the Secrets pane after the pop-over closes.
- Tab, Down and Ctrl-J move to the next field. Shift-Tab, Up and Ctrl-K move to the previous field. The focus stops at the first and the last field. Left and Right move the cursor in a field. Backspace deletes the character before the cursor. Every other printable key is typed into the field, including `j`, `k`, `q`, `?` and `/`.
- Enter validates the fields. When they are valid, the pop-over closes and the change is pending. When a field isn't valid, the pop-over stays open and shows the error below the field.
- Esc closes the pop-over without a change.
- Validation:
  - Path is normalized as the path filter is: a leading `/` is added and a trailing `/` is removed.
  - Name must not be empty and must not contain whitespace.
  - Name must be different from every other secret in the same pending path, including pending adds.
  - Other name rules are checked by Infisical at sync. A rejected name stays pending with the server error.
- Multi-line values: Enter saves the pop-over, so a newline can't be typed. In the Value field, a newline is shown as `\n` and a backslash as `\\`. When the pop-over is saved, `\n` becomes a newline and `\\` becomes a backslash. Bracketed paste is enabled. Pasted text is inserted into the focused field. In the Value field, each pasted newline is shown as `\n`. In the Path and Name fields, pasted newlines are removed. Pasted text doesn't trigger Enter or a key binding.
- Values are saved without change. Secret references aren't expanded.

### Sync

- `s` opens a confirmation pop-over that lists each pending change in the order it was made, for example `add /backend API_KEY`, `edit /backend DATABASE_URL: name, value`, `move /backend PASSWORD to /backend/db` and `delete / OLD_KEY`. Values aren't shown. Enter starts the sync. Esc or `q` closes the pop-over without a request. `s` without pending changes does nothing.
- Each change is sent as separate requests, in the order the changes were made. The batch endpoints aren't used. The Status pane shows the progress, for example `Syncing 2 of 5`. Keys are ignored during the sync, except `?`.
- Requests for each kind of change. Each request contains the project ID and the environment slug of the change.
  - **add**: create each missing folder of the path, then `POST /api/v4/secrets/{name}` with the path and the value.
  - **edit without a path change**: `PATCH /api/v4/secrets/{original name}` with the path, `newSecretName` when the name changed, and `secretValue` when the value changed. A rename with this request keeps the secret's version history.
  - **edit with a path change**: create each missing folder of the new path, then `POST /api/v4/secrets/move` with the secret ID, the source path, the destination path, the same environment and `shouldOverwrite` set to `false`. Then, when the name or value also changed, send the `PATCH` request with the new path. When the move succeeds and the `PATCH` request fails, the change stays pending as an edit at the new path.
  - **delete**: `DELETE /api/v4/secrets/{name}` with the path.
- A missing folder is a path that isn't in the folder list of the environment. Folders are created with `POST /api/v2/folders`, one segment at a time from the top. A created folder isn't deleted when a later request fails.
- When a request fails, the change stays pending. The Status pane shows the HTTP status and the `message` of the server response, with the path and the name of the secret, for example `Sync failed for /backend API_KEY: HTTP 400: Secret already exist`. When more than one change fails, the Status pane shows the count and the first failure. The sync continues with the next change.
- When the server returns an approval request in place of a secret, the change is removed from the pending changes. The Status pane says that the change waits for approval in Infisical.
- After the last change, the secrets and folders of the environment are read again. Failed changes are shown with the list that was read again.
- Request bodies and diagnostics don't show values or the token in the Status pane, stdout or stderr.

### Unsynced changes

- With pending changes, Enter on a different project or environment, and `q`, open a pop-over: `3 changes aren't synced`. `s` syncs, then continues the action when every change succeeds. `d` discards the pending changes and continues the action. Esc cancels the action.

### Help

- The Secrets group of the help pop-over lists `a`, `e`, `d`, `u` and `s`. A new group, Add and edit pop-over, lists the keys that move between fields, Enter and Esc. The help fits an 80×24 terminal. To fit, keys with the same action in two directions share a line, for example `j / k` for move down or up.

### Code structure

- The API client gets one function for each request kind: create a secret, update a secret, move a secret, delete a secret and create a folder. Each function takes the project ID, the environment slug and the path of the change. The selection on the screen isn't read.
- The pending changes are part of the app state. Sync runs in a worker thread, as the reads do. The results are returned to the UI thread.

## Testing Decisions

- The tests use the current seam: the compiled binary in a pseudo-terminal, with a test `infisical` executable first in `PATH` and a local test HTTP server. They don't need an Infisical account or network access. They check the screen and the requests. They don't call private functions.
- The test HTTP server is extended:
  - Routes are matched by method and path.
  - The JSON body of each request is recorded.
  - A route can return a sequence of responses. A reload after a sync can then return the updated list.
- A good test sends the keys of one workflow, checks the screen, then checks the method, path and body of each write request, in order. A test also checks that the terminal output doesn't contain a value or the token.
- Prior art: the copy tests check the test clipboard and the absence of the copied text in the output. The navigation tests use a delayed response. The startup tests check stderr.
- Each ticket posts:
  - the `cargo test` output.
  - a PNG of each new pop-over or screen state with test data. Make it with the method in `AGENTS.md`: a background Rex session and `scripts/vt-to-png.py`.
- A live run that writes to Infisical needs the user's approval in chat for that run. It uses only the project that the user gives. Its captures show values masked. Live project names, paths and key names aren't committed.

## Out of Scope

- Creating, renaming, moving or deleting folders, projects or environments. Missing folders are created only for an add or a move.
- Moving or copying a secret to a different environment.
- Editing tags, comments, metadata, reminders and personal overrides.
- Imported secrets.
- Batch requests.
- Saving pending changes to a file.
- Checking for changes made in Infisical by another user since the list was read.
- Logging in, switching organizations or managing credentials.

## Further Notes

A move with `POST /api/v4/secrets/move` creates a new secret at the destination with a new ID. The new secret starts its own version history. The history of the original secret isn't moved. A rename without a path change keeps the history. The README says this.
