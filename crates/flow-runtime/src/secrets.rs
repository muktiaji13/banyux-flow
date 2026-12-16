use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use flow_core::config::default_data_dir;
use flow_core::schema::{is_likely_secret_key, WorkflowDocument, WorkflowVariable};

pub fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.trim().as_bytes());
    format!("{:x}", hasher.finalize())
}

fn write_atomic_0600(path: &Path, body: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating store directory: {e}"))?;
            #[cfg(unix)]
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let tmp = path.with_extension("json.tmp");
    let mut opts = fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut f = opts
        .open(&tmp)
        .map_err(|e| format!("Failed writing store temp file: {e}"))?;
    f.write_all(body.as_bytes())
        .map_err(|e| format!("Failed flushing store file: {e}"))?;
    #[cfg(unix)]
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    fs::rename(&tmp, path).map_err(|e| format!("Failed committing store file: {e}"))
}

#[derive(Debug, Clone)]
pub struct FlowSecretStore {
    path: PathBuf,
}

impl FlowSecretStore {
    pub fn default_path() -> PathBuf {
        default_data_dir().join("secrets.json")
    }

    pub fn open_default() -> Self {
        Self {
            path: Self::default_path(),
        }
    }

    pub fn open_at(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn load_all(&self) -> BTreeMap<String, BTreeMap<String, String>> {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return BTreeMap::new();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn secrets_for_workflow(&self, workflow_id: &str) -> BTreeMap<String, String> {
        self.load_all()
            .remove(workflow_id)
            .unwrap_or_default()
    }

    pub fn set_workflow_secret(
        &self,
        workflow_id: &str,
        key: &str,
        value: &str,
    ) -> Result<(), String> {
        let mut all = self.load_all();
        let wf_map = all.entry(workflow_id.to_string()).or_default();
        if value.trim().is_empty() {
            wf_map.remove(key);
        } else {
            wf_map.insert(key.to_string(), value.trim().to_string());
        }
        if wf_map.is_empty() {
            all.remove(workflow_id);
        }
        let body = serde_json::to_string_pretty(&all)
            .map_err(|e| format!("Failed serializing secrets: {e}"))?;
        write_atomic_0600(&self.path, &body)
    }

    pub fn set_workflow_secrets(
        &self,
        workflow_id: &str,
        vars: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let mut all = self.load_all();
        let wf_map = all.entry(workflow_id.to_string()).or_default();
        for (k, v) in vars {
            if v.trim().is_empty() {
                wf_map.remove(k);
            } else {
                wf_map.insert(k.clone(), v.trim().to_string());
            }
        }
        if wf_map.is_empty() {
            all.remove(workflow_id);
        }
        let body = serde_json::to_string_pretty(&all)
            .map_err(|e| format!("Failed serializing secrets: {e}"))?;
        write_atomic_0600(&self.path, &body)
    }

    pub fn delete_workflow_secrets(&self, workflow_id: &str) -> Result<(), String> {
        let mut all = self.load_all();
        if all.remove(workflow_id).is_some() {
            let body = serde_json::to_string_pretty(&all)
                .map_err(|e| format!("Failed serializing secrets: {e}"))?;
            write_atomic_0600(&self.path, &body)?;
        }
        Ok(())
    }
}

pub fn inject_secrets_into_doc(
    doc: &WorkflowDocument,
    store: &FlowSecretStore,
) -> (WorkflowDocument, Vec<String>) {
    let mut injected = doc.clone();
    let stored = store.secrets_for_workflow(&doc.id);
    for (k, v) in stored {
        if v.trim().is_empty() {
            continue;
        }
        match injected.variables.get_mut(&k) {
            Some(existing) => {
                existing.value = serde_json::Value::String(v);
                existing.secret = existing.secret || is_likely_secret_key(&k);
            }
            None => {
                injected.variables.insert(
                    k,
                    WorkflowVariable {
                        value: serde_json::Value::String(v),
                        secret: true,
                        description: String::new(),
                    },
                );
            }
        }
    }
    let secrets = if injected.settings.redact_secrets {
        injected.secret_values()
    } else {
        Vec::new()
    };
    (injected, secrets)
}

#[derive(Debug, Clone)]
pub struct TelegramOffsetStore {
    path: PathBuf,
}

impl TelegramOffsetStore {
    pub fn default_path() -> PathBuf {
        default_data_dir().join("telegram_offsets.json")
    }

    pub fn open_default() -> Self {
        Self {
            path: Self::default_path(),
        }
    }

    pub fn open_at(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    fn load_all(&self) -> BTreeMap<String, i64> {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return BTreeMap::new();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn get(&self, token_hash: &str) -> Option<i64> {
        self.load_all().get(token_hash).copied()
    }

    pub fn set(&self, token_hash: &str, offset: i64) -> Result<(), String> {
        let mut all = self.load_all();
        all.insert(token_hash.to_string(), offset);
        let body = serde_json::to_string_pretty(&all)
            .map_err(|e| format!("Failed serializing Telegram offsets: {e}"))?;
        write_atomic_0600(&self.path, &body)
    }
}
