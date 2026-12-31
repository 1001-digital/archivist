//! Only connection metadata and an opaque credential reference go into SQLite.
//! A new keychain entry is staged before the library switches to it.
use crate::kubo::{Node, endpoint};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};

const SERVICE: &str = "art.1001.archivist.kubo";
const KEYCHAIN_ERROR: &str =
    "Cannot access the system keychain. Check that it is available and unlocked.";

/// One session per enabled remote, shared across every snapshot. Nodes hold
/// only weak references so the UI can revoke all clones at once.
#[derive(Clone, Default)]
pub struct Sessions(Arc<Mutex<HashMap<String, Arc<()>>>>);

impl Sessions {
    pub fn acquire(&self, id: &str, current: impl FnOnce() -> bool) -> Option<Weak<()>> {
        let mut active = self.0.lock().unwrap();
        current().then(|| Arc::downgrade(active.entry(id.into()).or_default()))
    }

    pub fn update(&self, previous: &[Connection], nodes: &[Connection], advance: impl FnOnce()) {
        let mut active = self.0.lock().unwrap();
        for old in previous {
            if !nodes
                .iter()
                .any(|n| n.enabled && n.same_destination(old) && n.credential == old.credential)
            {
                active.remove(&old.id);
            }
        }
        // Advance the worker revision before releasing the lock so a stale
        // sync can never recreate a session that was just revoked.
        advance();
    }

    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Auth {
    #[default]
    None,
    Bearer,
    Basic,
    ApiKey,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub auth: Auth,
    pub username: String,
    pub header: String,
    pub credential: Option<String>,
}

impl Default for Connection {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            url: String::new(),
            enabled: true,
            auth: Auth::None,
            username: String::new(),
            header: "X-API-Key".into(),
            credential: None,
        }
    }
}

fn random_id() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("No system randomness"))?;
    Ok(hex::encode(bytes))
}

impl Connection {
    pub fn legacy(url: String) -> Self {
        Self {
            id: "legacy".into(),
            name: "Local node".into(),
            url,
            ..Default::default()
        }
    }

    fn validate_auth(&self) -> Result<()> {
        if self.auth == Auth::Basic {
            ensure!(
                !self.username.is_empty()
                    && !self.username.contains(':')
                    && !self.username.chars().any(char::is_control),
                "Enter a username without a colon or control characters."
            );
        }
        if self.auth == Auth::ApiKey {
            let name = self.header.to_ascii_lowercase();
            ensure!(
                (3..=128).contains(&name.len())
                    && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                    && (name.starts_with("x-")
                        || matches!(name.as_str(), "api-key" | "apikey" | "admin-key")),
                "Use a header such as X-API-Key, X-Admin-Key or Api-Key."
            );
        }
        Ok(())
    }

    /// The reference is random. Bind the keychain lookup to the whole destination
    /// so even an edited or restored database cannot forward a key to another host.
    fn account(&self) -> Result<String> {
        let reference = self
            .credential
            .as_deref()
            .context("Enter a credential for this node.")?;
        let fields = (
            &self.id,
            &self.url,
            self.auth,
            &self.username,
            &self.header,
            reference,
        );
        Ok(hex::encode(Sha3_256::digest(serde_json::to_vec(&fields)?)))
    }

    fn entry(&self) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, &self.account()?).map_err(|_| anyhow::anyhow!(KEYCHAIN_ERROR))
    }

    fn same_destination(&self, other: &Self) -> bool {
        self.id == other.id
            && self.url == other.url
            && self.auth == other.auth
            && self.username == other.username
            && self.header == other.header
    }

    pub fn prepare(mut self, previous: &[Self], secret: &str, test: bool) -> Result<Self> {
        if self.id.is_empty() {
            self.id = random_id()?;
        } else {
            ensure!(
                previous.iter().any(|n| n.id == self.id),
                "This node was removed."
            );
        }
        self.url = endpoint(&self.url)?;
        self.name = self.name.trim().to_owned();
        ensure!(test || !self.name.is_empty(), "Enter a name for this node.");
        ensure!(
            self.name.chars().count() <= 80 && !self.name.chars().any(char::is_control),
            "Use a node name of up to 80 characters on one line."
        );
        for node in previous.iter().filter(|n| n.id != self.id) {
            ensure!(
                node.url != self.url,
                "This Kubo endpoint is already configured."
            );
            ensure!(
                test || !node.name.eq_ignore_ascii_case(&self.name),
                "Choose a unique node name."
            );
        }
        self.username = if self.auth == Auth::Basic {
            self.username.trim().to_owned()
        } else {
            String::new()
        };
        self.header = if self.auth == Auth::ApiKey {
            self.header.trim().to_owned()
        } else {
            String::new()
        };
        self.validate_auth()?;
        self.credential = if self.auth == Auth::None {
            None
        } else if secret.is_empty() {
            let saved = previous
                .iter()
                .find(|n| self.same_destination(n))
                .and_then(|n| n.credential.clone())
                .context("Enter a credential for this endpoint and authentication method.")?;
            Some(saved)
        } else {
            self.auth_header(secret)?;
            Some(random_id()?)
        };
        Ok(self)
    }

    fn auth_header(&self, secret: &str) -> Result<(String, String)> {
        ensure!(
            !secret.is_empty() && secret.len() <= 8192 && !secret.chars().any(char::is_control),
            "Enter a credential without line breaks or control characters."
        );
        ensure!(
            self.auth == Auth::Basic || secret.bytes().all(|c| c.is_ascii_graphic()),
            "Use a token without whitespace or non-ASCII characters."
        );
        Ok(match self.auth {
            Auth::None => bail!("Choose an authentication method."),
            Auth::Bearer => ("Authorization".into(), format!("Bearer {secret}")),
            Auth::Basic => (
                "Authorization".into(),
                format!(
                    "Basic {}",
                    STANDARD.encode(format!("{}:{secret}", self.username))
                ),
            ),
            Auth::ApiKey => (self.header.clone(), secret.to_owned()),
        })
    }

    fn connect_with(&self, supplied: &str) -> Result<Node> {
        self.validate_auth()?;
        let auth = if self.auth == Auth::None {
            None
        } else if !supplied.is_empty() {
            Some(self.auth_header(supplied)?)
        } else {
            let key = self.entry()?.get_password().map_err(|e| match e {
                keyring::Error::NoEntry => {
                    anyhow::anyhow!("Credential missing. Edit the node and enter it again.")
                }
                _ => anyhow::anyhow!(KEYCHAIN_ERROR),
            })?;
            Some(self.auth_header(&key)?)
        };
        Node::connect(self.url.clone(), auth)
    }

    pub fn connect(&self) -> Result<Node> {
        self.connect_with("")
    }

    pub fn test(&self, secret: &str) -> Result<String> {
        let node = self.connect_with(secret)?;
        ensure!(!node.id()?.is_empty(), "Kubo did not return a node ID.");
        let count = node.pins()?.len();
        Ok(format!(
            "Connected · {count} {}",
            if count == 1 { "pin" } else { "pins" }
        ))
    }

    pub fn store_secret(&self, secret: &str) -> Result<()> {
        self.entry()?
            .set_password(secret)
            .map_err(|_| anyhow::anyhow!(KEYCHAIN_ERROR))
    }

    pub fn forget_secret(&self) -> Result<()> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => bail!(KEYCHAIN_ERROR),
        }
    }
}

#[cfg(test)]
mod tests;
