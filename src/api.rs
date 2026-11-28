//! Reads and writes projects, folders and secrets with the Infisical HTTP API.
//!
//! Every request has the session's Bearer token. The client is blocking. Callers on the UI thread
//! run it in a worker thread.

use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ureq::RequestBuilder;
use ureq::typestate::WithBody;

/// The result of a write request that the server accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    /// A secret approval policy applies. The change is applied when it's approved in Infisical.
    Approval,
}

/// An Infisical project with its environments.
#[derive(Clone, Debug, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub environments: Vec<Environment>,
}

/// An environment of a project.
#[derive(Clone, Debug, Deserialize)]
pub struct Environment {
    pub name: String,
    pub slug: String,
}

/// A shared secret, with the location that identifies it for later writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
    pub id: String,
    pub project_id: String,
    pub environment: String,
    pub path: String,
    pub key: String,
    pub value: String,
}

/// A blocking client for the Infisical API.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    api_url: String,
    authorization: String,
}

impl Client {
    /// Creates a client for the API at `api_url` that sends `token` as a Bearer token.
    pub fn new(api_url: String, token: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into();
        Self {
            agent,
            api_url,
            authorization: format!("Bearer {token}"),
        }
    }

    /// Returns the secrets manager projects that the session can read, with their environments.
    ///
    /// # Errors
    /// Returns an error when the request fails or the response can't be read.
    pub fn projects(&self) -> Result<Vec<Project>, ureq::Error> {
        #[derive(Deserialize)]
        struct Response {
            projects: Vec<Project>,
        }
        self.get::<Response>("/v1/projects", &[("type", "secret-manager")])
            .map(|r| r.projects)
    }

    /// Returns the shared secrets of `environment` in all folders, with unexpanded references.
    ///
    /// # Errors
    /// Returns an error when the request fails or the response can't be read.
    pub fn secrets(&self, project_id: &str, environment: &str) -> Result<Vec<Secret>, ureq::Error> {
        #[derive(Deserialize)]
        struct Response {
            secrets: Vec<RawSecret>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawSecret {
            id: String,
            secret_key: String,
            #[serde(default)]
            secret_value: String,
            secret_path: String,
            #[serde(rename = "type", default)]
            kind: String,
        }
        let query = [
            ("projectId", project_id),
            ("environment", environment),
            ("secretPath", "/"),
            ("recursive", "true"),
            ("expandSecretReferences", "false"),
            ("includeImports", "false"),
            ("includePersonalOverrides", "false"),
            ("viewSecretValue", "true"),
        ];
        let response = self.get::<Response>("/v4/secrets", &query)?;
        let mut secrets: Vec<Secret> = response
            .secrets
            .into_iter()
            .filter(|s| s.kind.is_empty() || s.kind == "shared")
            .map(|s| Secret {
                id: s.id,
                project_id: project_id.to_owned(),
                environment: environment.to_owned(),
                path: s.secret_path,
                key: s.secret_key,
                value: s.secret_value,
            })
            .collect();
        secrets.sort_by(|a, b| (&a.path, &a.key).cmp(&(&b.path, &b.key)));
        Ok(secrets)
    }

    /// Returns the paths of all folders in `environment`, for example `/backend/db`.
    ///
    /// # Errors
    /// Returns an error when the request fails or the response can't be read.
    pub fn folders(&self, project_id: &str, environment: &str) -> Result<Vec<String>, ureq::Error> {
        #[derive(Deserialize)]
        struct Response {
            folders: Vec<Folder>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Folder {
            // With `recursive=true`, `relativePath` is the full path of the folder from `/`.
            relative_path: String,
        }
        let query = [
            ("projectId", project_id),
            ("environment", environment),
            ("path", "/"),
            ("recursive", "true"),
        ];
        let response = self.get::<Response>("/v2/folders", &query)?;
        Ok(response
            .folders
            .into_iter()
            .map(|f| f.relative_path)
            .collect())
    }

    /// Creates the shared secret `key` in `path`.
    ///
    /// # Errors
    /// Returns the HTTP status and the server message when the request fails.
    pub fn create_secret(
        &self,
        project_id: &str,
        environment: &str,
        path: &str,
        key: &str,
        value: &str,
    ) -> Result<Outcome, String> {
        let body = json!({
            "projectId": project_id,
            "environment": environment,
            "secretPath": path,
            "secretValue": value,
            "type": "shared",
        });
        self.write(self.agent.post(self.secret_url(key)), &body)
    }

    /// Updates the shared secret `key` in `path`. A `new_key` renames the secret and keeps its
    /// version history.
    ///
    /// # Errors
    /// Returns the HTTP status and the server message when the request fails.
    pub fn update_secret(
        &self,
        project_id: &str,
        environment: &str,
        path: &str,
        key: &str,
        new_key: Option<&str>,
        value: Option<&str>,
    ) -> Result<Outcome, String> {
        let mut body = json!({
            "projectId": project_id,
            "environment": environment,
            "secretPath": path,
            "type": "shared",
        });
        if let Some(new_key) = new_key {
            body["newSecretName"] = new_key.into();
        }
        if let Some(value) = value {
            body["secretValue"] = value.into();
        }
        self.write(self.agent.patch(self.secret_url(key)), &body)
    }

    /// Moves the secret with ID `id` from `from` to `to` in the same environment.
    ///
    /// The server creates a new secret at `to`. The new secret starts its own version history.
    ///
    /// # Errors
    /// Returns the HTTP status and the server message when the request fails.
    pub fn move_secret(
        &self,
        project_id: &str,
        environment: &str,
        id: &str,
        from: &str,
        to: &str,
    ) -> Result<Outcome, String> {
        let body = json!({
            "projectId": project_id,
            "sourceEnvironment": environment,
            "sourceSecretPath": from,
            "destinationEnvironment": environment,
            "destinationSecretPath": to,
            "secretIds": [id],
            "shouldOverwrite": false,
        });
        let url = format!("{}/v4/secrets/move", self.api_url);
        self.write(self.agent.post(url), &body)
    }

    /// Deletes the shared secret `key` in `path`.
    ///
    /// # Errors
    /// Returns the HTTP status and the server message when the request fails.
    pub fn delete_secret(
        &self,
        project_id: &str,
        environment: &str,
        path: &str,
        key: &str,
    ) -> Result<Outcome, String> {
        let body = json!({
            "projectId": project_id,
            "environment": environment,
            "secretPath": path,
            "type": "shared",
        });
        let request = self.agent.delete(self.secret_url(key)).force_send_body();
        self.write(request, &body)
    }

    /// Creates the folder `name` in the folder `parent`.
    ///
    /// # Errors
    /// Returns the HTTP status and the server message when the request fails.
    pub fn create_folder(
        &self,
        project_id: &str,
        environment: &str,
        parent: &str,
        name: &str,
    ) -> Result<Outcome, String> {
        let body = json!({
            "projectId": project_id,
            "environment": environment,
            "name": name,
            "path": parent,
        });
        let url = format!("{}/v2/folders", self.api_url);
        self.write(self.agent.post(url), &body)
    }

    fn secret_url(&self, key: &str) -> String {
        // Every byte outside the unreserved characters of RFC 3986 is percent-encoded.
        let encoded: String = key
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(b).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect();
        format!("{}/v4/secrets/{encoded}", self.api_url)
    }

    fn write(&self, request: RequestBuilder<WithBody>, body: &Value) -> Result<Outcome, String> {
        let mut response = request
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", &self.authorization)
            .send_json(body)
            .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let reply: Value = response.body_mut().read_json().unwrap_or(Value::Null);
        if status >= 400 {
            return Err(match reply["message"].as_str() {
                Some(message) if !message.is_empty() => format!("HTTP {status}: {message}"),
                _ => format!("HTTP {status}"),
            });
        }
        Ok(if reply.get("approval").is_some() {
            Outcome::Approval
        } else {
            Outcome::Applied
        })
    }

    fn get<T: DeserializeOwned>(
        &self,
        route: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ureq::Error> {
        self.agent
            .get(format!("{}{route}", self.api_url))
            .header("Authorization", &self.authorization)
            .query_pairs(query.iter().copied())
            .call()?
            .body_mut()
            .read_json()
    }
}
