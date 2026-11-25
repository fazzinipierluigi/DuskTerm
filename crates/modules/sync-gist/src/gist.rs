//! GitHub Gist transport. The sealed payload is one base64 file in a private Gist; the Gist's
//! newest history version is the revision.

use crate::engine::{BackendError, Remote, SyncBackend};
use base64::Engine as _;
use serde_json::{Value, json};

/// The file holding the sealed payload.
pub const FILE_NAME: &str = "duskterm-sync.txt";
/// GitHub's API.
pub const API: &str = "https://api.github.com";

/// Largest Gist answer accepted.
const MAX_ANSWER: u64 = 16 * 1024 * 1024;

/// A private Gist reached with a token that has the `gist` scope.
pub struct GistBackend {
    client: dt_http::Client,
    api: String,
    token: String,
    /// Empty until the first push creates the Gist.
    gist_id: String,
}

fn transport(error: impl std::fmt::Display) -> BackendError {
    BackendError::Transport(error.to_string())
}

impl GistBackend {
    /// `gist_id` empty creates a new private Gist on the first push. `api` is GitHub's API in
    /// production and a local server in tests.
    #[must_use]
    pub fn new(api: &str, token: &str, gist_id: &str) -> Self {
        Self {
            client: dt_http::Client::new(),
            api: api.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            gist_id: gist_id.trim().to_owned(),
        }
    }

    /// The Gist in use, created by the first push when it was empty.
    #[must_use]
    pub fn gist_id(&self) -> &str {
        &self.gist_id
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        vec![
            ("authorization", format!("Bearer {}", self.token)),
            ("accept", "application/vnd.github+json".to_owned()),
            ("x-github-api-version", "2022-11-28".to_owned()),
        ]
    }

    fn get(&self) -> Result<Value, BackendError> {
        let headers = self.headers();
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let text = self
            .client
            .get_text(
                &format!("{}/gists/{}", self.api, self.gist_id),
                &headers,
                MAX_ANSWER,
            )
            .map_err(transport)?;
        serde_json::from_str(&text).map_err(transport)
    }

    fn send(&self, method_post: bool, url: &str, body: &Value) -> Result<Value, BackendError> {
        let headers = self.headers();
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let text = self
            .client
            .send_json(
                if method_post { "POST" } else { "PATCH" },
                url,
                &headers,
                &body.to_string(),
                MAX_ANSWER,
            )
            .map_err(transport)?;
        serde_json::from_str(&text).map_err(transport)
    }
}

/// The newest revision of a Gist answer.
fn revision(gist: &Value) -> Result<String, BackendError> {
    gist["history"][0]["version"]
        .as_str()
        .or_else(|| gist["updated_at"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| transport("the Gist answer has no revision"))
}

impl SyncBackend for GistBackend {
    fn fetch(&mut self) -> Result<Option<Remote>, BackendError> {
        if self.gist_id.is_empty() {
            return Ok(None);
        }
        let gist = self.get()?;
        let Some(content) = gist["files"][FILE_NAME]["content"].as_str() else {
            return Ok(None);
        };
        let payload = base64::engine::general_purpose::STANDARD
            .decode(content.trim())
            .map_err(transport)?;
        Ok(Some(Remote {
            revision: revision(&gist)?,
            payload,
        }))
    }

    fn push(&mut self, payload: &[u8], expected: Option<&str>) -> Result<String, BackendError> {
        let content = base64::engine::general_purpose::STANDARD.encode(payload);
        let files = json!({ FILE_NAME: { "content": content } });
        if self.gist_id.is_empty() {
            let created = self.send(
                true,
                &format!("{}/gists", self.api),
                &json!({"description": "DuskTerm settings (end-to-end encrypted)", "public": false, "files": files}),
            )?;
            created["id"]
                .as_str()
                .ok_or_else(|| transport("the new Gist has no id"))?
                .clone_into(&mut self.gist_id);
            return revision(&created);
        }
        // GitHub has no conditional update for Gists: check the revision right before writing.
        let current = revision(&self.get()?)?;
        if expected.is_some_and(|expected| expected != current)
            || (expected.is_none() && !current.is_empty() && self.fetch()?.is_some())
        {
            return Err(BackendError::RevisionChanged);
        }
        let updated = self.send(
            false,
            &format!("{}/gists/{}", self.api, self.gist_id),
            &json!({"files": files}),
        )?;
        revision(&updated)
    }
}
