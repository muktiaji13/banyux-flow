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
    fn all_example_workflows_pass_strict_validation() {
        let reg = NodeRegistry::with_builtins();
        let templates = all_example_workflows();
        assert_eq!(templates.len(), 9);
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

    #[test]
    fn registry_contains_telegram_nodes_and_template() {
        let reg = NodeRegistry::with_builtins();
        let trig = reg
            .get("trigger.telegram_message")
            .expect("missing trigger.telegram_message");
        assert_eq!(trig.category, NodeCategory::Triggers);

        let send_msg = reg
            .get("telegram.send_message")
            .expect("missing telegram.send_message");
        assert_eq!(send_msg.category, NodeCategory::Telegram);

        let send_doc = reg
            .get("telegram.send_document")
            .expect("missing telegram.send_document");
        assert_eq!(send_doc.category, NodeCategory::Telegram);

        let tpl = crate::templates::build_telegram_bot_example(&reg);
        assert_eq!(tpl.id, "wf_example_telegram_bot");
        let report = validate_workflow(&tpl, &reg);
        assert!(report.is_valid(), "Issues: {:?}", report.issues);
        assert!(all_example_workflows().iter().any(|w| w.id == tpl.id));
    }

    #[test]
    fn missing_secrets_and_export_scrub_and_bot_url_redaction() {
        let reg = NodeRegistry::with_builtins();
        let mut tpl = crate::templates::build_telegram_bot_example(&reg);
        let empty_store = std::collections::BTreeMap::new();
        let missing = crate::schema::missing_required_secrets(&tpl, &empty_store);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].var_name, "telegram_bot_token");
        assert!(missing[0].is_telegram_token);

        let mut filled_store = std::collections::BTreeMap::new();
        filled_store.insert("telegram_bot_token".into(), "123:abc".into());
        assert!(crate::schema::missing_required_secrets(&tpl, &filled_store).is_empty());

        // Second workflow using custom variable reference synthesizes MissingSecretReq when empty
        let mut custom_wf = WorkflowDocument::new_empty("Custom Bot");
        let mut n = reg
            .instantiate("trigger.telegram_message", "n1".into())
            .unwrap();
        n.params.insert(
            "bot_token".into(),
            serde_json::json!("{{vars.custom_bot_tok}}"),
        );
        custom_wf.nodes.push(n);
        let missing_custom = crate::schema::missing_required_secrets(&custom_wf, &filled_store);
        assert_eq!(missing_custom.len(), 1);
        assert_eq!(missing_custom[0].var_name, "custom_bot_tok");
        assert!(missing_custom[0].is_telegram_token);

        // strip_export_secrets preserves {{vars.*}} while clearing secret var & inline raw token
        if let Some(v) = tpl.variables.get_mut("telegram_bot_token") {
            v.value = serde_json::json!("999:RAW_INLINE");
        }
        tpl.nodes[1]
            .params
            .insert("bot_token".into(), serde_json::json!("123456:SECRET_RAW"));
        let cleaned = crate::schema::strip_export_secrets(&tpl);
        assert_eq!(
            cleaned.variables["telegram_bot_token"].value,
            serde_json::json!("")
        );
        assert_eq!(
            cleaned.nodes[0]
                .params
                .get("bot_token")
                .and_then(|v| v.as_str()),
            Some("{{vars.telegram_bot_token}}")
        );
        assert_eq!(cleaned.nodes[1].params["bot_token"], serde_json::json!(""));

        // Redact bot<TOKEN> in error URL strings even without literal secret list,
        // handle trailing /bot, /bot/bot<TOKEN>, and bare bot<TOKEN> without panic.
        let masked = crate::schema::redact_secrets_in_text(
            "Failed POST https://api.telegram.org/bot998877:AAHxyz_token/sendMessage",
            &[],
        );
        assert!(!masked.contains("998877:AAHxyz_token"));
        assert!(masked.contains("[REDACTED]"));

        assert_eq!(
            crate::schema::redact_secrets_in_text("check /bot", &[]),
            "check /bot"
        );
        let double_prefix = crate::schema::redact_secrets_in_text(
            "GET /bot/bot12345:SECRET_ABC/getUpdates bot987:BAR robot123:keep",
            &[],
        );
        assert!(
            !double_prefix.contains("12345:SECRET_ABC"),
            "{double_prefix}"
        );
        assert!(!double_prefix.contains("987:BAR"), "{double_prefix}");
        assert!(double_prefix.contains("robot123:keep"), "{double_prefix}");

        // Empty param bot_token with inline variable should satisfy missing_required_secrets.
        let mut inline_wf = WorkflowDocument::new_empty("Inline Var Bot");
        let mut n_empty = reg
            .instantiate("trigger.telegram_message", "n1".into())
            .unwrap();
        n_empty
            .params
            .insert("bot_token".into(), serde_json::json!(""));
        inline_wf.nodes.push(n_empty);
        inline_wf.variables.insert(
            "telegram_bot_token".into(),
            crate::schema::WorkflowVariable {
                value: serde_json::json!("12345:INLINE"),
                secret: true,
                description: String::new(),
            },
        );
        assert!(crate::schema::missing_required_secrets(&inline_wf, &empty_store).is_empty());
    }
}
