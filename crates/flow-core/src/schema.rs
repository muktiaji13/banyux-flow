use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const FLOW_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeInstance {
    pub id: String,
    pub type_id: String,
    pub name: String,
    #[serde(default)]
    pub params: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub continue_on_error: bool,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub retry_count: u32,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    pub id: String,
    pub from_node: String,
    pub from_port: String,
    pub to_node: String,
    pub to_port: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowVariable {
    pub value: serde_json::Value,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutionSettings {
    pub timeout_secs: u64,
    pub per_node_timeout_secs: u64,
    pub max_loop_iterations: usize,
    pub max_concurrency: usize,
    pub allow_background_execution: bool,
    pub redact_secrets: bool,
}

impl Default for ExecutionSettings {
    fn default() -> Self {
        Self {
            timeout_secs: 120,
            per_node_timeout_secs: 60,
            max_loop_iterations: 1_000,
            max_concurrency: 2,
            allow_background_execution: false,
            redact_secrets: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NodePosition {
    pub x: f64,
    pub y: f64,
}

impl Default for NodePosition {
    fn default() -> Self {
        Self { x: 80.0, y: 100.0 }
    }
}

fn default_group_color() -> String {
    "#1E3A8A".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasGroup {
    pub id: String,
    #[serde(alias = "name")]
    pub title: String,
    pub x: f64,
    pub y: f64,
    #[serde(alias = "w")]
    pub width: f64,
    #[serde(alias = "h")]
    pub height: f64,
    #[serde(default = "default_group_color")]
    pub color_hex: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CanvasLayout {
    pub positions: BTreeMap<String, NodePosition>,
    pub groups: Vec<CanvasGroup>,
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
    pub snap_to_grid: bool,
}

impl Default for CanvasLayout {
    fn default() -> Self {
        Self {
            positions: BTreeMap::new(),
            groups: Vec::new(),
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            snap_to_grid: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDocument {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default = "default_wf_version")]
    pub workflow_version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_group_name")]
    pub category_group: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub nodes: Vec<NodeInstance>,
    pub connections: Vec<Connection>,
    #[serde(default)]
    pub variables: BTreeMap<String, WorkflowVariable>,
    #[serde(default)]
    pub settings: ExecutionSettings,
    /// Visual presentation & canvas geometry (strictly decoupled from execution semantics).
    #[serde(default)]
    pub layout: CanvasLayout,
}

fn default_wf_version() -> String {
    "0.1.0".to_string()
}

fn default_group_name() -> String {
    "General".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for WorkflowDocument {
    fn default() -> Self {
        Self::new_empty("Untitled Workflow")
    }
}

impl WorkflowDocument {
    pub fn new_empty(name: &str) -> Self {
        let slug: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        Self {
            schema_version: FLOW_SCHEMA_VERSION,
            id: format!("wf_{slug}"),
            name: name.to_string(),
            workflow_version: "0.1.0".to_string(),
            description: String::new(),
            category_group: "General".to_string(),
            enabled: true,
            nodes: Vec::new(),
            connections: Vec::new(),
            variables: BTreeMap::new(),
            settings: ExecutionSettings::default(),
            layout: CanvasLayout::default(),
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize .flow document: {e}"))
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let mut val: serde_json::Value =
            serde_json::from_str(raw).map_err(|e| format!("Invalid .flow JSON syntax: {e}"))?;
        migrate_flow_json(&mut val)?;
        let mut doc: Self = serde_json::from_value(val)
            .map_err(|e| format!("Failed to decode .flow schema: {e}"))?;
        doc.settings.zoom_and_limits_clamp(&mut doc.layout);
        Ok(doc)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create workflow directory: {e}"))?;
            }
        }
        let json = self.to_json_pretty()?;
        let tmp = path.with_extension("flow.tmp");
        let mut opts = fs::OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts
            .open(&tmp)
            .map_err(|e| format!("Failed to write temporary .flow file: {e}"))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("Failed to flush temporary .flow file: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("Failed to commit .flow file: {e}"))
    }

    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        Self::from_json_str(&raw)
    }

    pub fn node_by_id(&self, id: &str) -> Option<&NodeInstance> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_by_id_mut(&mut self, id: &str) -> Option<&mut NodeInstance> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn position_of(&self, node_id: &str) -> NodePosition {
        self.layout
            .positions
            .get(node_id)
            .copied()
            .unwrap_or_default()
    }

    pub fn set_position(&mut self, node_id: &str, mut x: f64, mut y: f64) {
        if self.layout.snap_to_grid {
            x = (x / 16.0).round() * 16.0;
            y = (y / 16.0).round() * 16.0;
        }
        self.layout
            .positions
            .insert(node_id.to_string(), NodePosition { x, y });
    }

    /// Computes a SHA-256 digest of execution semantics ONLY (ignoring `layout`).
    /// Moving nodes, panning, zooming, or adding visual groups leaves this digest identical.
    pub fn semantic_fingerprint(&self) -> String {
        let semantic_payload = serde_json::json!({
            "schema_version": self.schema_version,
            "id": self.id,
            "nodes": self.nodes,
            "connections": self.connections,
            "variables": self.variables,
            "settings": self.settings,
        });
        let bytes = serde_json::to_vec(&semantic_payload).unwrap_or_default();
        let digest = Sha256::digest(&bytes);
        format!("{digest:x}")
    }

    pub fn secret_values(&self) -> Vec<String> {
        let mut secrets = Vec::new();
        for (k, var) in &self.variables {
            if var.secret || is_likely_secret_key(k) {
                if let Some(s) = var.value.as_str() {
                    if s.len() >= 3 && !is_template_placeholder(s) {
                        secrets.push(s.to_string());
                    }
                }
            }
        }
        for node in &self.nodes {
            for (k, v) in &node.params {
                if is_likely_secret_key(k) {
                    if let Some(s) = v.as_str() {
                        if s.len() >= 3 && !is_template_placeholder(s) {
                            secrets.push(s.to_string());
                        }
                    }
                } else if k == "headers" {
                    if let Some(raw_hdrs) = v.as_str() {
                        if let Ok(serde_json::Value::Object(map)) =
                            serde_json::from_str::<serde_json::Value>(raw_hdrs)
                        {
                            for (hk, hv) in map {
                                let hu = hk.to_ascii_uppercase();
                                if (hu == "AUTHORIZATION"
                                    || hu == "PROXY-AUTHORIZATION"
                                    || hu == "COOKIE"
                                    || hu.contains("API-KEY")
                                    || hu.contains("TOKEN")
                                    || is_likely_secret_key(&hk))
                                    && hv.as_str().is_some_and(|s| s.len() >= 3)
                                {
                                    if let Some(s) = hv.as_str() {
                                        if !is_template_placeholder(s) {
                                            secrets.push(s.to_string());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        secrets
    }
}

impl ExecutionSettings {
    fn zoom_and_limits_clamp(&mut self, layout: &mut CanvasLayout) {
        self.timeout_secs = self.timeout_secs.clamp(1, 86_400);
        self.per_node_timeout_secs = self.per_node_timeout_secs.clamp(1, 3_600);
        self.max_loop_iterations = self.max_loop_iterations.clamp(1, 100_000);
        self.max_concurrency = self.max_concurrency.clamp(1, 16);
        if !layout.zoom.is_finite() || !(0.25..=3.0).contains(&layout.zoom) {
            layout.zoom = 1.0;
        }
    }
}

pub fn is_likely_secret_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    [
        "PASSWORD", "PASSWD", "SECRET", "TOKEN", "API_KEY", "APIKEY", "AUTH_KEY",
    ]
    .iter()
    .any(|needle| upper.contains(needle))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingSecretReq {
    pub var_name: String,
    pub description: String,
    pub is_telegram_token: bool,
    pub node_ids: Vec<String>,
}

fn value_is_non_empty_literal(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Null => false,
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            !trimmed.is_empty() && !trimmed.contains("{{vars.")
        }
        _ => true,
    }
}

fn is_template_placeholder(raw: &str) -> bool {
    let trimmed = raw.trim();
    (trimmed.starts_with("{{") && trimmed.ends_with("}}")) || trimmed.contains("{{vars.")
}

pub fn extract_vars_ref(raw: &str) -> Option<String> {
    let idx = raw.find("{{vars.")?;
    let after = &raw[idx + 7..];
    let end = after.find("}}")?;
    let key = after[..end].trim();
    if key.is_empty() {
        None
    } else {
        Some(key.to_string())
    }
}

pub fn missing_required_secrets(
    doc: &WorkflowDocument,
    stored_vars: &BTreeMap<String, String>,
) -> Vec<MissingSecretReq> {
    let mut map: BTreeMap<String, MissingSecretReq> = BTreeMap::new();

    for (name, var) in &doc.variables {
        if !(var.secret || is_likely_secret_key(name)) {
            continue;
        }
        let stored_ok = stored_vars.get(name).is_some_and(|s| !s.trim().is_empty());
        let inline_ok = value_is_non_empty_literal(&var.value);
        if !stored_ok && !inline_ok {
            let upper = name.to_ascii_uppercase();
            let is_tg = upper.contains("TELEGRAM") || upper == "BOT_TOKEN";
            map.insert(
                name.clone(),
                MissingSecretReq {
                    var_name: name.clone(),
                    description: if var.description.trim().is_empty() && is_tg {
                        "Telegram Bot Token dari @BotFather".to_string()
                    } else {
                        var.description.clone()
                    },
                    is_telegram_token: is_tg,
                    node_ids: Vec::new(),
                },
            );
        }
    }

    for node in &doc.nodes {
        let is_tg_node =
            node.type_id == "trigger.telegram_message" || node.type_id.starts_with("telegram.");
        if !is_tg_node {
            continue;
        }
        let connected = doc
            .connections
            .iter()
            .any(|c| c.to_node == node.id && c.to_port == "bot_token");
        if connected {
            continue;
        }
        let raw_tok = node
            .params
            .get("bot_token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if let Some(var_name) = extract_vars_ref(raw_tok) {
            let stored_ok = stored_vars
                .get(&var_name)
                .is_some_and(|s| !s.trim().is_empty());
            let inline_ok = doc
                .variables
                .get(&var_name)
                .is_some_and(|v| value_is_non_empty_literal(&v.value));
            if !stored_ok && !inline_ok {
                let entry = map
                    .entry(var_name.clone())
                    .or_insert_with(|| MissingSecretReq {
                        var_name,
                        description: "Telegram Bot Token dari @BotFather".to_string(),
                        is_telegram_token: true,
                        node_ids: Vec::new(),
                    });
                entry.is_telegram_token = true;
                if !entry.node_ids.contains(&node.id) {
                    entry.node_ids.push(node.id.clone());
                }
            }
        } else if raw_tok.is_empty() {
            let var_name = "telegram_bot_token".to_string();
            let stored_ok = stored_vars
                .get(&var_name)
                .is_some_and(|s| !s.trim().is_empty());
            let inline_ok = doc
                .variables
                .get(&var_name)
                .is_some_and(|v| value_is_non_empty_literal(&v.value));
            if !stored_ok && !inline_ok {
                let entry = map
                    .entry(var_name.clone())
                    .or_insert_with(|| MissingSecretReq {
                        var_name,
                        description: "Telegram Bot Token dari @BotFather".to_string(),
                        is_telegram_token: true,
                        node_ids: Vec::new(),
                    });
                entry.is_telegram_token = true;
                if !entry.node_ids.contains(&node.id) {
                    entry.node_ids.push(node.id.clone());
                }
            }
        }
    }

    map.into_values().collect()
}

pub fn strip_export_secrets(doc: &WorkflowDocument) -> WorkflowDocument {
    let mut cleaned = doc.clone();
    for (k, v) in &mut cleaned.variables {
        if v.secret || is_likely_secret_key(k) {
            v.value = serde_json::Value::String(String::new());
        }
    }
    for node in &mut cleaned.nodes {
        let is_set_var_secret = node.type_id == "data.set_var"
            && node
                .params
                .get("secret")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        if is_set_var_secret {
            node.params
                .insert("value".into(), serde_json::Value::String(String::new()));
        }
        for (k, v) in &mut node.params {
            if is_likely_secret_key(k) {
                let keep_placeholder = v.as_str().is_some_and(is_template_placeholder);
                if !keep_placeholder {
                    *v = serde_json::Value::String(String::new());
                }
            } else if k == "headers" {
                if let Some(raw_hdrs) = v.as_str() {
                    if let Ok(mut hdr_map) =
                        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(raw_hdrs)
                    {
                        let mut changed = false;
                        for (hk, hv) in hdr_map.iter_mut() {
                            if is_likely_secret_key(hk)
                                || hk.eq_ignore_ascii_case("authorization")
                                || hk.eq_ignore_ascii_case("cookie")
                            {
                                let keep = hv.as_str().is_some_and(is_template_placeholder);
                                if !keep {
                                    *hv = serde_json::Value::String(String::new());
                                    changed = true;
                                }
                            }
                        }
                        if changed {
                            if let Ok(serialized) = serde_json::to_string(&hdr_map) {
                                *v = serde_json::Value::String(serialized);
                            }
                        }
                    }
                }
            }
        }
    }
    cleaned
}

fn mask_telegram_bot_urls(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel_idx) = lower[cursor..].find("bot") {
        let bot_idx = cursor + rel_idx;
        let boundary_ok = bot_idx == 0
            || matches!(
                bytes[bot_idx - 1],
                b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b'(' | b'='
            );
        let after_bot = bot_idx + 3;
        if boundary_ok && after_bot < bytes.len() && bytes[after_bot].is_ascii_digit() {
            let mut digit_end = after_bot;
            while digit_end < bytes.len() && bytes[digit_end].is_ascii_digit() {
                digit_end += 1;
            }
            if digit_end + 1 < bytes.len() && bytes[digit_end] == b':' {
                let mut tok_end = digit_end + 1;
                while tok_end < bytes.len()
                    && (bytes[tok_end].is_ascii_alphanumeric()
                        || matches!(bytes[tok_end], b'_' | b'-'))
                {
                    tok_end += 1;
                }
                if tok_end > digit_end + 1 {
                    out.push_str(&input[cursor..bot_idx]);
                    out.push_str("bot[REDACTED]");
                    cursor = tok_end;
                    continue;
                }
            }
        }
        out.push_str(&input[cursor..after_bot]);
        cursor = after_bot;
    }

    if cursor < input.len() {
        out.push_str(&input[cursor..]);
    }
    out
}

pub fn redact_secrets_in_text(input: &str, secrets: &[String]) -> String {
    let mut out = input.to_string();
    for s in secrets {
        if !s.is_empty() && out.contains(s) {
            out = out.replace(s, "[REDACTED]");
        }
    }
    mask_telegram_bot_urls(&out)
}

pub fn migrate_flow_json(val: &mut serde_json::Value) -> Result<(), String> {
    let Some(obj) = val.as_object_mut() else {
        return Err("Root of .flow file must be a JSON object".into());
    };
    let ver = obj
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;

    match ver {
        0 => {
            // Migrate legacy v0 documents missing schema_version -> v1
            obj.insert(
                "schema_version".into(),
                serde_json::Value::Number(FLOW_SCHEMA_VERSION.into()),
            );
            Ok(())
        }
        1 => Ok(()),
        unsupported => Err(format!(
            "Unsupported .flow schema_version {unsupported} (this version of BANYUX Flow supports up to v{FLOW_SCHEMA_VERSION})"
        )),
    }
}
