//! Reads projects, environments and secrets from the Infisical HTTP API.
//!
//! Every request is a `GET` with the session's Bearer token. The client is blocking. Callers on
//! the UI thread run it in a worker thread.

use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;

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
