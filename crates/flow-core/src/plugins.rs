use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::types::{NodeCategory, NodeTypeSpec, ParamSpec, PortDef};

pub const SUPPORTED_PLUGIN_API_VERSION: &str = "1.0";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginNodeDef {
    pub type_id: String,
    pub display_name: String,
    pub description: String,
    #[serde(default)]
    pub documentation: String,
    #[serde(default)]
    pub inputs: Vec<PortDef>,
    #[serde(default)]
    pub outputs: Vec<PortDef>,
    #[serde(default)]
    pub params: Vec<ParamSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    pub flow_api_version: String,
    pub description: String,
    pub executable: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    pub nodes: Vec<PluginNodeDef>,
    #[serde(skip)]
    pub resolved_executable_path: Option<PathBuf>,
}

impl PluginManifest {
    pub fn load_from_dir(plugin_dir: &Path) -> Result<Self, String> {
        let dir_meta = fs::symlink_metadata(plugin_dir).map_err(|e| {
            format!(
                "Failed to inspect plugin directory {}: {e}",
                plugin_dir.display()
            )
        })?;
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
            return Err(format!(
                "Refusing symlink or non-directory plugin root: {}",
                plugin_dir.display()
            ));
        }
        let manifest_file = plugin_dir.join("plugin.json");
        let manifest_meta = fs::symlink_metadata(&manifest_file).map_err(|e| {
            format!(
                "Failed to read plugin manifest {}: {e}",
                manifest_file.display()
            )
        })?;
        if manifest_meta.file_type().is_symlink() || !manifest_meta.is_file() {
            return Err(format!(
                "Refusing symlink or non-regular plugin manifest: {}",
                manifest_file.display()
            ));
        }
        let raw = fs::read_to_string(&manifest_file).map_err(|e| {
            format!(
                "Failed to read plugin manifest {}: {e}",
                manifest_file.display()
            )
        })?;
        let mut manifest: Self = serde_json::from_str(&raw).map_err(|e| {
            format!(
                "Invalid JSON in plugin manifest {}: {e}",
                manifest_file.display()
            )
        })?;
        manifest.validate_in_dir(plugin_dir)?;
        Ok(manifest)
    }

    pub fn validate_in_dir(&mut self, plugin_dir: &Path) -> Result<(), String> {
        let trimmed_name = self.name.trim();
        if trimmed_name.is_empty()
            || !trimmed_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("Invalid plugin name `{}`", self.name));
        }
        if self.flow_api_version.trim() != SUPPORTED_PLUGIN_API_VERSION {
            return Err(format!(
                "Plugin `{}` requires unsupported flow_api_version `{}` (expected `{SUPPORTED_PLUGIN_API_VERSION}`)",
                self.name, self.flow_api_version
            ));
        }
        if self.executable.contains("..") || self.executable.starts_with('/') {
            return Err(format!(
                "Plugin `{}` executable must be a relative path inside the plugin folder without `..`",
                self.name
            ));
        }
        let canon_dir = fs::canonicalize(plugin_dir)
            .map_err(|e| format!("Failed to canonicalize plugin dir: {e}"))?;
        let exe_candidate = canon_dir.join(&self.executable);
        let candidate_meta = fs::symlink_metadata(&exe_candidate).map_err(|e| {
            format!(
                "Plugin `{}` executable `{}` not found: {e}",
                self.name,
                exe_candidate.display()
            )
        })?;
        if candidate_meta.file_type().is_symlink() {
            return Err(format!(
                "Plugin `{}` executable cannot be a symbolic link",
                self.name
            ));
        }
        let canon_exe = fs::canonicalize(&exe_candidate).map_err(|e| {
            format!(
                "Plugin `{}` executable `{}` not found: {e}",
                self.name,
                exe_candidate.display()
            )
        })?;
        if !canon_exe.starts_with(&canon_dir) {
            return Err(format!(
                "Plugin `{}` executable escapes plugin directory boundary",
                self.name
            ));
        }
        let meta = fs::metadata(&canon_exe)
            .map_err(|e| format!("Failed to stat plugin executable: {e}"))?;
        if !meta.is_file() || (meta.permissions().mode() & 0o111 == 0) {
            return Err(format!(
                "Plugin `{}` executable `{}` is not an executable file",
                self.name,
                canon_exe.display()
            ));
        }
        if self.nodes.is_empty() {
            return Err(format!("Plugin `{}` declares zero nodes", self.name));
        }
        for n in &self.nodes {
            if !n.type_id.starts_with("plugin.") {
                return Err(format!(
                    "Plugin node `{}` in `{}` must use `plugin.<plugin>.<node>` namespace",
                    n.type_id, self.name
                ));
            }
        }
        self.resolved_executable_path = Some(canon_exe);
        Ok(())
    }

    pub fn to_node_specs(&self) -> Vec<NodeTypeSpec> {
        let exe_display = self
            .resolved_executable_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.executable.clone());

        self.nodes
            .iter()
            .map(|n| NodeTypeSpec {
                type_id: n.type_id.clone(),
                display_name: n.display_name.clone(),
                category: NodeCategory::Plugins,
                version: self.version.clone(),
                description: n.description.clone(),
                documentation: if n.documentation.is_empty() {
                    format!(
                        "Provided by plugin `{}` v{} (permissions: {}).",
                        self.name,
                        self.version,
                        if self.permissions.is_empty() {
                            "none".to_string()
                        } else {
                            self.permissions.join(", ")
                        }
                    )
                } else {
                    n.documentation.clone()
                },
                mkti_mapping: format!("External JSON-stdio plugin `{exe_display}`"),
                destructive: false,
                plugin_source: Some(exe_display.clone()),
                inputs: n.inputs.clone(),
                outputs: n.outputs.clone(),
                params: n.params.clone(),
            })
            .collect()
    }
}

pub fn discover_plugins_in_dir(root: &Path) -> (Vec<PluginManifest>, Vec<String>) {
    let mut loaded = Vec::new();
    let mut warnings = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return (loaded, warnings);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_symlink() && meta.is_dir() && path.join("plugin.json").is_file() {
            match PluginManifest::load_from_dir(&path) {
                Ok(m) => loaded.push(m),
                Err(err) => warnings.push(err),
            }
        }
    }
    loaded.sort_by(|a, b| a.name.cmp(&b.name));
    (loaded, warnings)
}
