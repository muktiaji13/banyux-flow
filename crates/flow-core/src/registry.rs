use std::collections::BTreeMap;

use crate::nodes::all_builtin_node_specs;
use crate::plugins::PluginManifest;
use crate::schema::NodeInstance;
use crate::types::{NodeCategory, NodeTypeSpec};

#[derive(Debug, Clone)]
pub struct NodeRegistry {
    specs: BTreeMap<String, NodeTypeSpec>,
    ordered_ids: Vec<String>,
    plugins: Vec<PluginManifest>,
}

impl Default for NodeRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl NodeRegistry {
    pub fn with_builtins() -> Self {
        let mut specs = BTreeMap::new();
        let mut ordered_ids = Vec::new();
        for spec in all_builtin_node_specs() {
            ordered_ids.push(spec.type_id.clone());
            specs.insert(spec.type_id.clone(), spec);
        }
        Self {
            specs,
            ordered_ids,
            plugins: Vec::new(),
        }
    }

    pub fn register_plugin(&mut self, manifest: PluginManifest) -> Result<(), String> {
        let node_specs = manifest.to_node_specs();
        for spec in node_specs {
            if self
                .specs
                .get(&spec.type_id)
                .is_some_and(|existing| existing.plugin_source.is_none())
            {
                return Err(format!(
                    "Plugin `{}` attempted to override built-in node `{}`",
                    manifest.name, spec.type_id
                ));
            }
            if !self.specs.contains_key(&spec.type_id) {
                self.ordered_ids.push(spec.type_id.clone());
            }
            self.specs.insert(spec.type_id.clone(), spec);
        }
        self.plugins.retain(|p| p.name != manifest.name);
        self.plugins.push(manifest);
        Ok(())
    }

    pub fn get(&self, type_id: &str) -> Option<&NodeTypeSpec> {
        self.specs.get(type_id)
    }

    pub fn all_specs(&self) -> Vec<&NodeTypeSpec> {
        self.ordered_ids
            .iter()
            .filter_map(|id| self.specs.get(id))
            .collect()
    }

    pub fn by_category(&self, category: NodeCategory) -> Vec<&NodeTypeSpec> {
        self.all_specs()
            .into_iter()
            .filter(|s| s.category == category)
            .collect()
    }

    pub fn search(&self, query: &str) -> Vec<&NodeTypeSpec> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.all_specs();
        }
        self.all_specs()
            .into_iter()
            .filter(|s| {
                s.display_name.to_ascii_lowercase().contains(&q)
                    || s.type_id.to_ascii_lowercase().contains(&q)
                    || s.description.to_ascii_lowercase().contains(&q)
                    || s.category.label().to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn plugins(&self) -> &[PluginManifest] {
        &self.plugins
    }

    pub fn instantiate(&self, type_id: &str, instance_id: String) -> Option<NodeInstance> {
        let spec = self.get(type_id)?;
        let mut params = BTreeMap::new();
        for p in &spec.params {
            params.insert(p.key.clone(), p.default_value.clone());
        }
        Some(NodeInstance {
            id: instance_id,
            type_id: spec.type_id.clone(),
            name: spec.display_name.clone(),
            params,
            continue_on_error: false,
            timeout_secs: None,
            retry_count: 0,
            notes: String::new(),
        })
    }
}
