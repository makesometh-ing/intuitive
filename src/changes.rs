//! Pending changes to the secrets of an environment, and the sync that sends them to Infisical.
//!
//! A change keeps the project ID, the environment slug, the path and the ID of its secret. The
//! sync sends each change to that location, independently of the selection on the screen.

use std::collections::HashSet;
use std::sync::mpsc::Sender;

use crate::api::{Client, Outcome, Secret};

/// A change to one secret, kept on the user's laptop until the sync.
#[derive(Clone, Debug)]
pub enum Change {
    /// A new secret. Its ID starts with `local-` until the sync.
    Add(Secret),
    /// A new path, name or value for a stored secret.
    Edit {
        original: Secret,
        new: Secret,
    },
    Delete(Secret),
}

impl Change {
    /// Returns the ID of the changed secret.
    pub fn id(&self) -> &str {
        &self.shown().id
    }

    /// Returns the secret as it will be after the sync. A deleted secret is returned unchanged.
    pub fn shown(&self) -> &Secret {
        match self {
            Self::Add(secret) | Self::Delete(secret) => secret,
            Self::Edit { new, .. } => new,
        }
    }

    /// Returns the path and the name of the stored secret, or of the new secret for an add.
    pub fn location(&self) -> (&str, &str) {
        let secret = match self {
            Self::Add(secret)
            | Self::Delete(secret)
            | Self::Edit {
                original: secret, ..
            } => secret,
        };
        (&secret.path, &secret.key)
    }

    /// Returns the marker shown in the path box of the changed secret.
    pub fn marker(&self) -> char {
        match self {
            Self::Add(_) => '+',
            Self::Edit { .. } => '~',
            Self::Delete(_) => '-',
        }
    }

    /// Describes the change without its value, for example `add /backend API_KEY`.
    pub fn describe(&self) -> String {
        match self {
            Self::Add(s) => format!("add {} {}", s.path, s.key),
            Self::Delete(s) => format!("delete {} {}", s.path, s.key),
            Self::Edit { original, new } => {
                let fields: Vec<&str> = [
                    (original.key != new.key).then_some("name"),
                    (original.value != new.value).then_some("value"),
                ]
                .into_iter()
                .flatten()
                .collect();
                let mut text = if original.path == new.path {
                    format!("edit {} {}", original.path, original.key)
                } else {
                    format!("move {} {} to {}", original.path, original.key, new.path)
                };
                if !fields.is_empty() {
                    text.push_str(&format!(": {}", fields.join(", ")));
                }
                text
            }
        }
    }
}

/// The result of the sync of one change.
pub enum Synced {
    Applied,
    Approval,
    /// The change stays pending, as returned. The error doesn't contain the value.
    Failed(Box<Change>, String),
}

/// A message from the sync worker.
pub enum Progress {
    /// The change at this index, counted from 1, is being sent.
    Sending(usize),
    Done(Vec<Synced>),
}

/// Sends `changes` in order and reports to `progress`.
///
/// `folders` is the folder list of the environment. A folder of an added or moved secret that
/// isn't in the list is created first, one segment at a time from the top.
pub fn sync(
    client: &Client,
    folders: &[String],
    changes: Vec<Change>,
    progress: &Sender<Progress>,
) {
    let mut known: HashSet<String> = folders.iter().cloned().collect();
    let mut results = Vec::new();
    for (index, change) in changes.into_iter().enumerate() {
        // The receiver is dropped when the TUI quits.
        let _ = progress.send(Progress::Sending(index + 1));
        results.push(send(client, &mut known, change));
    }
    let _ = progress.send(Progress::Done(results));
}

fn send(client: &Client, known: &mut HashSet<String>, change: Change) -> Synced {
    let result = match &change {
        Change::Add(s) => create_folders(client, known, s, &s.path).and_then(|()| {
            client.create_secret(&s.project_id, &s.environment, &s.path, &s.key, &s.value)
        }),
        Change::Delete(s) => client.delete_secret(&s.project_id, &s.environment, &s.path, &s.key),
        Change::Edit { original, new } => {
            if original.path != new.path
                && let Err(e) = create_folders(client, known, new, &new.path).and_then(|()| {
                    client.move_secret(
                        &original.project_id,
                        &original.environment,
                        &original.id,
                        &original.path,
                        &new.path,
                    )
                })
            {
                return Synced::Failed(Box::new(change), e);
            }
            if original.key == new.key && original.value == new.value {
                Ok(Outcome::Applied)
            } else {
                client.update_secret(
                    &original.project_id,
                    &original.environment,
                    &new.path,
                    &original.key,
                    (original.key != new.key).then_some(new.key.as_str()),
                    (original.value != new.value).then_some(new.value.as_str()),
                )
            }
        }
    };
    match result {
        Ok(Outcome::Applied) => Synced::Applied,
        Ok(Outcome::Approval) => Synced::Approval,
        Err(e) => match change {
            // A failed move returns before this match. After a move, the change stays pending as
            // an edit at the new path.
            Change::Edit { mut original, new } => {
                original.path.clone_from(&new.path);
                Synced::Failed(Box::new(Change::Edit { original, new }), e)
            }
            other => Synced::Failed(Box::new(other), e),
        },
    }
}

/// Creates each folder of `path` that isn't in `known`, from the top.
fn create_folders(
    client: &Client,
    known: &mut HashSet<String>,
    secret: &Secret,
    path: &str,
) -> Result<(), String> {
    let mut parent = String::from("/");
    for segment in path.split('/').filter(|s| !s.is_empty()) {
        let folder = if parent == "/" {
            format!("/{segment}")
        } else {
            format!("{parent}/{segment}")
        };
        if !known.contains(&folder) {
            client.create_folder(&secret.project_id, &secret.environment, &parent, segment)?;
            known.insert(folder.clone());
        }
        parent = folder;
    }
    Ok(())
}
