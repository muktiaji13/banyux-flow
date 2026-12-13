use std::collections::{BTreeMap, BTreeSet, VecDeque};

use regex::RegexBuilder;
use serde::{Deserialize, Serialize};

use crate::registry::NodeRegistry;
use crate::schema::WorkflowDocument;
use crate::types::{NodeCategory, ParamKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub severity: IssueSeverity,
    pub code: String,
    pub node_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValidationReport {
    pub issues: Vec<ValidationIssue>,
    pub topological_order: Vec<String>,
}

impl ValidationReport {
    pub fn is_valid(&self) -> bool {
        !self
            .issues
            .iter()
            .any(|i| i.severity == IssueSeverity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Warning)
            .count()
    }

    pub fn errors_for_node(&self, node_id: &str) -> Vec<&ValidationIssue> {
        self.issues
            .iter()
            .filter(|i| i.node_id.as_deref() == Some(node_id))
            .collect()
    }
}

pub fn validate_workflow(doc: &WorkflowDocument, registry: &NodeRegistry) -> ValidationReport {
    let mut issues = Vec::new();

    if doc.nodes.is_empty() {
        issues.push(ValidationIssue {
            severity: IssueSeverity::Error,
            code: "EMPTY_WORKFLOW".into(),
            node_id: None,
            message: "Workflow contains no nodes. Add a Trigger and at least one action node."
                .into(),
        });
        return ValidationReport {
            issues,
            topological_order: Vec::new(),
        };
    }

    let mut node_map = BTreeMap::new();
    for node in &doc.nodes {
        if node_map.insert(node.id.as_str(), node).is_some() {
            issues.push(ValidationIssue {
                severity: IssueSeverity::Error,
                code: "DUPLICATE_NODE_ID".into(),
                node_id: Some(node.id.clone()),
                message: format!("Duplicate node ID `{}`", node.id),
            });
        }
    }

    let mut trigger_ids = Vec::new();

    // 1. Validate each node's type, plugin presence, required parameters, and parameter expressions
    for node in &doc.nodes {
        let Some(spec) = registry.get(&node.type_id) else {
            let code = if node.type_id.starts_with("plugin.") {
                "MISSING_PLUGIN"
            } else {
                "UNKNOWN_NODE_TYPE"
            };
            issues.push(ValidationIssue {
                severity: IssueSeverity::Error,
                code: code.into(),
                node_id: Some(node.id.clone()),
                message: format!(
                    "Node `{}` references unregistered type `{}` (missing plugin or unsupported version)",
                    node.name, node.type_id
                ),
            });
            continue;
        };

        if spec.category == NodeCategory::Triggers {
            trigger_ids.push(node.id.clone());
        }

        // Check required parameters (unless fed by an incoming connection to a matching port name)
        for p_spec in &spec.params {
            let val_opt = node.params.get(&p_spec.key);
            if p_spec.required {
                let connected = doc
                    .connections
                    .iter()
                    .any(|c| c.to_node == node.id && c.to_port == p_spec.key);
                let missing = match val_opt {
                    None => true,
                    Some(serde_json::Value::Null) => true,
                    Some(serde_json::Value::String(s)) => s.trim().is_empty(),
                    _ => false,
                };
                if missing && !connected {
                    issues.push(ValidationIssue {
                        severity: IssueSeverity::Error,
                        code: "MISSING_REQUIRED_PARAM".into(),
                        node_id: Some(node.id.clone()),
                        message: format!(
                            "Node `{}` is missing required parameter `{}`",
                            node.name, p_spec.label
                        ),
                    });
                }
            }

            if let Some(val) = val_opt {
                if matches!(p_spec.kind, ParamKind::Number) && !val.is_number() {
                    issues.push(ValidationIssue {
                        severity: IssueSeverity::Error,
                        code: "INVALID_PARAM_TYPE".into(),
                        node_id: Some(node.id.clone()),
                        message: format!(
                            "Parameter `{}` on `{}` must be a number",
                            p_spec.label, node.name
                        ),
                    });
                }
            }
        }

        // Expression & safety checks for specific node families
        if node.type_id == "data.regex" {
            if let Some(pat) = node.params.get("pattern").and_then(|v| v.as_str()) {
                if let Err(err) = RegexBuilder::new(pat).size_limit(1 << 20).build() {
                    issues.push(ValidationIssue {
                        severity: IssueSeverity::Error,
                        code: "INVALID_REGEX".into(),
                        node_id: Some(node.id.clone()),
                        message: format!("Invalid regex pattern in `{}`: {err}", node.name),
                    });
                }
            }
        }

        for json_key in [
            "payload_json",
            "fallback_json",
            "args_json",
            "headers",
            "extra_json",
        ] {
            if let Some(raw_json) = node.params.get(json_key).and_then(|v| v.as_str()) {
                if !raw_json.trim().is_empty() {
                    if let Err(err) = serde_json::from_str::<serde_json::Value>(raw_json) {
                        issues.push(ValidationIssue {
                            severity: IssueSeverity::Error,
                            code: "INVALID_JSON_PARAM".into(),
                            node_id: Some(node.id.clone()),
                            message: format!(
                                "Parameter `{json_key}` on `{}` is not valid JSON: {err}",
                                node.name
                            ),
                        });
                    } else if json_key == "args_json"
                        && !serde_json::from_str::<serde_json::Value>(raw_json)
                            .map(|v| v.is_array())
                            .unwrap_or(false)
                    {
                        issues.push(ValidationIssue {
                            severity: IssueSeverity::Error,
                            code: "ARGS_MUST_BE_ARRAY".into(),
                            node_id: Some(node.id.clone()),
                            message: format!(
                                "`args_json` on `{}` must be a JSON array of strings",
                                node.name
                            ),
                        });
                    } else if matches!(json_key, "headers" | "extra_json")
                        && !serde_json::from_str::<serde_json::Value>(raw_json)
                            .map(|v| v.is_object())
                            .unwrap_or(false)
                    {
                        issues.push(ValidationIssue {
                            severity: IssueSeverity::Error,
                            code: "JSON_MUST_BE_OBJECT".into(),
                            node_id: Some(node.id.clone()),
                            message: format!(
                                "`{json_key}` on `{}` must be a JSON object",
                                node.name
                            ),
                        });
                    }
                }
            }
        }

        if matches!(
            node.type_id.as_str(),
            "system.http_request" | "notify.webhook"
        ) {
            if let Some(url) = node.params.get("url").and_then(|v| v.as_str()) {
                let u = url.trim();
                let lower = u.to_ascii_lowercase();
                if !u.is_empty()
                    && !u.contains('{')
                    && !(lower.starts_with("https://") || lower.starts_with("http://"))
                {
                    issues.push(ValidationIssue {
                        severity: IssueSeverity::Error,
                        code: "UNSAFE_HTTP_SCHEME".into(),
                        node_id: Some(node.id.clone()),
                        message: format!(
                            "URL on `{}` must start with http:// or https://",
                            node.name
                        ),
                    });
                }
            }
        }

        if node.type_id == "desktop.dbus_call" {
            let obj_path = node
                .params
                .get("object_path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !obj_path.starts_with('/') || obj_path.chars().any(char::is_whitespace) {
                issues.push(ValidationIssue {
                    severity: IssueSeverity::Error,
                    code: "INVALID_DBUS_OBJECT_PATH".into(),
                    node_id: Some(node.id.clone()),
                    message: format!(
                        "`object_path` on `{}` must start with `/` without whitespace",
                        node.name
                    ),
                });
            }
            let method = node
                .params
                .get("method")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !method.contains('.') || method.chars().any(char::is_whitespace) {
                issues.push(ValidationIssue {
                    severity: IssueSeverity::Error,
                    code: "INVALID_DBUS_METHOD".into(),
                    node_id: Some(node.id.clone()),
                    message: format!(
                        "`method` on `{}` must be a valid Interface.Method name",
                        node.name
                    ),
                });
            }
        }

        if spec.destructive {
            let confirmed = node
                .params
                .get("confirm_delete")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !confirmed {
                issues.push(ValidationIssue {
                    severity: IssueSeverity::Error,
                    code: "UNCONFIRMED_DESTRUCTIVE_OP".into(),
                    node_id: Some(node.id.clone()),
                    message: format!(
                        "Destructive node `{}` requires explicit `Confirm` toggle before execution",
                        node.name
                    ),
                });
            }
        }
    }

    if trigger_ids.is_empty() {
        issues.push(ValidationIssue {
            severity: IssueSeverity::Error,
            code: "MISSING_TRIGGER".into(),
            node_id: None,
            message: "Workflow requires at least one Trigger node (for example `Manual Run` or `Schedule`).".into(),
        });
    }

    // 2. Validate connections, ports, and type compatibility
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut indegree: BTreeMap<&str, usize> = BTreeMap::new();
    for node in &doc.nodes {
        adj.insert(node.id.as_str(), Vec::new());
        indegree.insert(node.id.as_str(), 0);
    }

    for conn in &doc.connections {
        if conn.from_node == conn.to_node {
            issues.push(ValidationIssue {
                severity: IssueSeverity::Error,
                code: "SELF_LOOP".into(),
                node_id: Some(conn.from_node.clone()),
                message: format!(
                    "Node `{}` cannot connect directly to itself",
                    conn.from_node
                ),
            });
            continue;
        }
        let Some(src_node) = node_map.get(conn.from_node.as_str()) else {
            issues.push(ValidationIssue {
                severity: IssueSeverity::Error,
                code: "MISSING_SOURCE_NODE".into(),
                node_id: None,
                message: format!(
                    "Connection `{}` references missing source node `{}`",
                    conn.id, conn.from_node
                ),
            });
            continue;
        };
        let Some(dst_node) = node_map.get(conn.to_node.as_str()) else {
            issues.push(ValidationIssue {
                severity: IssueSeverity::Error,
                code: "MISSING_TARGET_NODE".into(),
                node_id: None,
                message: format!(
                    "Connection `{}` references missing target node `{}`",
                    conn.id, conn.to_node
                ),
            });
            continue;
        };

        if let (Some(src_spec), Some(dst_spec)) = (
            registry.get(&src_node.type_id),
            registry.get(&dst_node.type_id),
        ) {
            let src_port = src_spec.outputs.iter().find(|p| p.name == conn.from_port);
            let dst_port = dst_spec.inputs.iter().find(|p| p.name == conn.to_port);

            match (src_port, dst_port) {
                (None, _) => {
                    issues.push(ValidationIssue {
                        severity: IssueSeverity::Error,
                        code: "INVALID_OUTPUT_PORT".into(),
                        node_id: Some(src_node.id.clone()),
                        message: format!(
                            "Node `{}` has no output port `{}`",
                            src_node.name, conn.from_port
                        ),
                    });
                }
                (_, None) => {
                    issues.push(ValidationIssue {
                        severity: IssueSeverity::Error,
                        code: "INVALID_INPUT_PORT".into(),
                        node_id: Some(dst_node.id.clone()),
                        message: format!(
                            "Node `{}` has no input port `{}`",
                            dst_node.name, conn.to_port
                        ),
                    });
                }
                (Some(sp), Some(dp)) => {
                    if !sp.data_type.can_connect_to(dp.data_type) {
                        issues.push(ValidationIssue {
                            severity: IssueSeverity::Error,
                            code: "PORT_TYPE_MISMATCH".into(),
                            node_id: Some(dst_node.id.clone()),
                            message: format!(
                                "Port type mismatch: `{}`.{}` ({}) cannot connect to `{}`.`{}` ({})",
                                src_node.name,
                                sp.label,
                                sp.data_type.label(),
                                dst_node.name,
                                dp.label,
                                dp.data_type.label()
                            ),
                        });
                    }
                }
            }
        }

        if let Some(neighbors) = adj.get_mut(conn.from_node.as_str()) {
            if !neighbors.contains(&conn.to_node.as_str()) {
                neighbors.push(conn.to_node.as_str());
                if let Some(deg) = indegree.get_mut(conn.to_node.as_str()) {
                    *deg += 1;
                }
            }
        }
    }

    // 3. Check required input ports on nodes
    for node in &doc.nodes {
        if let Some(spec) = registry.get(&node.type_id) {
            for in_port in &spec.inputs {
                if in_port.required {
                    let has_wire = doc
                        .connections
                        .iter()
                        .any(|c| c.to_node == node.id && c.to_port == in_port.name);
                    if !has_wire {
                        issues.push(ValidationIssue {
                            severity: IssueSeverity::Error,
                            code: "UNCONNECTED_REQUIRED_INPUT".into(),
                            node_id: Some(node.id.clone()),
                            message: format!(
                                "Node `{}` requires an incoming connection on port `{}`",
                                node.name, in_port.label
                            ),
                        });
                    }
                }
            }
        }
    }

    // 4. Deterministic Kahn topological sort (detects illegal cycles)
    let mut queue = VecDeque::new();
    for node in &doc.nodes {
        if indegree.get(node.id.as_str()).copied().unwrap_or(0) == 0 {
            queue.push_back(node.id.as_str());
        }
    }

    let mut topo = Vec::with_capacity(doc.nodes.len());
    while let Some(cur) = queue.pop_front() {
        topo.push(cur.to_string());
        if let Some(neighbors) = adj.get(cur) {
            for &next in neighbors {
                if let Some(deg) = indegree.get_mut(next) {
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push_back(next);
                    }
                }
            }
        }
    }

    if topo.len() < doc.nodes.len() {
        let in_topo: BTreeSet<&str> = topo.iter().map(String::as_str).collect();
        for node in &doc.nodes {
            if !in_topo.contains(node.id.as_str()) {
                issues.push(ValidationIssue {
                    severity: IssueSeverity::Error,
                    code: "GRAPH_CYCLE".into(),
                    node_id: Some(node.id.clone()),
                    message: format!(
                        "Cycle detected involving `{}`. Use structured `Loop`, `For Each`, or `While` nodes instead of cyclic wires.",
                        node.name
                    ),
                });
                break;
            }
        }
    }

    // 5. Reachability from Triggers
    if !trigger_ids.is_empty() {
        let mut reachable = BTreeSet::new();
        let mut bfs = VecDeque::new();
        for tid in &trigger_ids {
            reachable.insert(tid.as_str());
            bfs.push_back(tid.as_str());
        }
        while let Some(cur) = bfs.pop_front() {
            if let Some(neighbors) = adj.get(cur) {
                for &nxt in neighbors {
                    if reachable.insert(nxt) {
                        bfs.push_back(nxt);
                    }
                }
            }
        }
        for node in &doc.nodes {
            if !reachable.contains(node.id.as_str()) {
                issues.push(ValidationIssue {
                    severity: IssueSeverity::Warning,
                    code: "UNREACHABLE_NODE".into(),
                    node_id: Some(node.id.clone()),
                    message: format!(
                        "Node `{}` is not reachable from any Trigger node and will be skipped",
                        node.name
                    ),
                });
            }
        }
    }

    ValidationReport {
        issues,
        topological_order: topo,
    }
}
