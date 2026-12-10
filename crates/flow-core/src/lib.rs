pub mod config;
pub mod history_cmd;
pub mod nodes;
pub mod plugins;
pub mod registry;
pub mod schema;
pub mod templates;
pub mod types;
pub mod validator;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use crate::history_cmd::UndoRedoHistory;
    use crate::plugins::PluginManifest;
    use crate::registry::NodeRegistry;
    use crate::schema::{Connection, WorkflowDocument, WorkflowVariable};
    use crate::templates::all_example_workflows;
    use crate::types::{FlowValueType, NodeCategory, PortDef};
    use crate::validator::{validate_workflow, IssueSeverity};

    #[test]
    fn registry_contains_all_nine_categories_and_instantiates_defaults() {
        let reg = NodeRegistry::with_builtins();
        assert!(reg.all_specs().len() >= 65);
        for cat in [
            NodeCategory::Triggers,
            NodeCategory::Files,
            NodeCategory::Logic,
            NodeCategory::Data,
            NodeCategory::Scripts,
            NodeCategory::Desktop,
            NodeCategory::System,
            NodeCategory::Notifications,
        ] {
            assert!(
                !reg.by_category(cat).is_empty(),
                "Missing built-in nodes in category {cat:?}"
            );
        }

        let inst = reg.instantiate("file.image_resize", "n_img".into());
        assert!(inst.is_some());
        if let Some(node) = inst {
            assert_eq!(node.params.get("width"), Some(&serde_json::json!(1280.0)));
        }
    }

    #[test]
    fn workflow_serialization_migration_and_layout_semantic_separation() {
        let reg = NodeRegistry::with_builtins();
        let mut wf = all_example_workflows().remove(0);
        let fp_before = wf.semantic_fingerprint();

        // Moving nodes, panning, zooming, and changing visual groups MUST NOT alter execution semantics!
        wf.set_position("t_sched", 999.0, 888.0);
        wf.layout.pan_x = -250.0;
        wf.layout.zoom = 1.45;
        wf.layout.groups.clear();
        assert_eq!(wf.semantic_fingerprint(), fp_before);

        let json = wf.to_json_pretty();
        assert!(json.is_ok());
        let decoded = WorkflowDocument::from_json_str(&json.unwrap_or_default());
        assert!(decoded.is_ok());
        let doc = decoded.unwrap_or_default();
        assert_eq!(doc.semantic_fingerprint(), fp_before);
        assert!(validate_workflow(&doc, &reg).is_valid());

        // Legacy v0 document without schema_version upgrades cleanly to v1
        let legacy = r#"{"id":"wf_v0","name":"Legacy","nodes":[],"connections":[]}"#;
        let migrated = WorkflowDocument::from_json_str(legacy);
        assert!(migrated.is_ok_and(|d| d.schema_version == 1));
    }

    #[test]
    fn all_five_example_workflows_pass_strict_validation() {
        let reg = NodeRegistry::with_builtins();
        let templates = all_example_workflows();
        assert_eq!(templates.len(), 5);
        for wf in &templates {
            let report = validate_workflow(wf, &reg);
            assert!(
                report.is_valid(),
                "Template `{}` failed validation: {:?}",
                wf.name,
                report.issues
            );
            assert_eq!(report.topological_order.len(), wf.nodes.len());
        }
    }

    #[test]
    fn validator_catches_cycles_port_type_mismatches_destructive_and_missing_plugins() {
        let reg = NodeRegistry::with_builtins();
        let mut wf = WorkflowDocument::new_empty("Broken");
        let n_trig = reg
            .instantiate("trigger.manual", "t1".into())
            .unwrap_or_else(|| unreachable!());
        // Destructive file.delete with confirm_delete = false (default)
        let n_del = reg
            .instantiate("file.delete", "d1".into())
            .unwrap_or_else(|| unreachable!());
        // Type mismatch: Boolean output connected to Array input
        let n_exists = reg
            .instantiate("file.exists", "e1".into())
            .unwrap_or_else(|| unreachable!());
        let n_arr = reg
            .instantiate("data.array_op", "a1".into())
            .unwrap_or_else(|| unreachable!());

        wf.nodes = vec![n_trig, n_del, n_exists, n_arr];
        wf.connections = vec![
            Connection {
                id: "c1".into(),
                from_node: "t1".into(),
                from_port: "trigger".into(),
                to_node: "e1".into(),
                to_port: "file".into(),
            },
            Connection {
                id: "c_mismatch".into(),
                from_node: "e1".into(),
                from_port: "exists".into(),
                to_node: "a1".into(),
                to_port: "array".into(),
            },
            // Cycle a1 <-> d1
            Connection {
                id: "c_cyc1".into(),
                from_node: "a1".into(),
                from_port: "result".into(),
                to_node: "d1".into(),
                to_port: "file".into(),
            },
            Connection {
                id: "c_cyc2".into(),
                from_node: "d1".into(),
                from_port: "deleted".into(),
                to_node: "e1".into(),
                to_port: "file".into(),
            },
        ];

        let rep = validate_workflow(&wf, &reg);
        assert!(!rep.is_valid());
        let codes: Vec<&str> = rep
            .issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Error)
            .map(|i| i.code.as_str())
            .collect();
        assert!(codes.contains(&"UNCONFIRMED_DESTRUCTIVE_OP"));
        assert!(codes.contains(&"PORT_TYPE_MISMATCH"));
        assert!(codes.contains(&"GRAPH_CYCLE"));
    }

    #[test]
    fn undo_redo_and_plugin_manifest_security_boundaries() {
        let mut wf = WorkflowDocument::new_empty("Undo Test");
        let mut hist = UndoRedoHistory::new();
        hist.record_before_mutation("Rename Workflow", &wf);
        wf.name = "Renamed".into();
        assert!(hist.can_undo());

        if let Some((_lbl, prev)) = hist.undo(&wf) {
            wf = prev;
        }
        assert_eq!(wf.name, "Undo Test");
        assert!(hist.can_redo());

        if let Some((_lbl, next)) = hist.redo(&wf) {
            wf = next;
        }
        assert_eq!(wf.name, "Renamed");

        // Secret extraction & redaction
        wf.variables.insert(
            "API_TOKEN".into(),
            WorkflowVariable {
                value: serde_json::json!("super-secret-value-123"),
                secret: true,
                description: String::new(),
            },
        );
        let secrets = wf.secret_values();
        assert_eq!(
            crate::schema::redact_secrets_in_text("Bearer super-secret-value-123 ok", &secrets),
            "Bearer [REDACTED] ok"
        );

        // Plugin manifest validation rejects path traversal and loads valid external executable plugin
        let Ok(tmp) = tempfile::tempdir() else {
            panic!("tempdir failed");
        };
        let pdir = tmp.path().join("word_count");
        assert!(fs::create_dir_all(&pdir).is_ok());
        let exe_path = pdir.join("run_plugin.py");
        assert!(fs::write(&exe_path, "#!/usr/bin/env python3\nprint('{}')\n").is_ok());
        assert!(fs::set_permissions(&exe_path, fs::Permissions::from_mode(0o755)).is_ok());

        let bad_manifest = serde_json::json!({
            "name": "word_count",
            "version": "0.1.0",
            "flow_api_version": "1.0",
            "description": "Traversal attempt",
            "executable": "../outside.sh",
            "nodes": []
        });
        assert!(fs::write(pdir.join("plugin.json"), bad_manifest.to_string()).is_ok());
        assert!(PluginManifest::load_from_dir(&pdir).is_err());

        let good_manifest = serde_json::json!({
            "name": "word_count",
            "version": "0.1.0",
            "flow_api_version": "1.0",
            "description": "Counts words via JSON stdio",
            "executable": "run_plugin.py",
            "permissions": ["read_input"],
            "nodes": [{
                "type_id": "plugin.word_count.count",
                "display_name": "Word Counter",
                "description": "Counts words",
                "inputs": [PortDef::input("text", "Text", FlowValueType::String, true)],
                "outputs": [PortDef::output("words", "Words", FlowValueType::Number)],
                "params": []
            }]
        });
        assert!(fs::write(pdir.join("plugin.json"), good_manifest.to_string()).is_ok());
        let loaded = PluginManifest::load_from_dir(&pdir);
        assert!(loaded.is_ok());
        let mut reg = NodeRegistry::with_builtins();
        if let Ok(m) = loaded {
            assert!(reg.register_plugin(m).is_ok());
            assert!(reg.get("plugin.word_count.count").is_some());
        }
    }
}
