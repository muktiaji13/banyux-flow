pub mod discovery;
pub mod runner;
pub mod store;
pub mod triggers;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::Duration;

    use flow_core::plugins::PluginManifest;
    use flow_core::registry::NodeRegistry;
    use flow_core::schema::{Connection, WorkflowDocument, WorkflowVariable};
    use flow_core::templates::{build_project_backup, build_system_check};
    use flow_core::types::NodeExecStatus;

    use crate::discovery::{
        discover_mukutistsh, install_user_local_mukutistsh, parse_mukutistsh_version, RuntimeStatus,
    };
    use crate::runner::{
        collect_run_to_completion, run_workflow_blocking, start_workflow_execution, ExecutionMode,
        FlowEvent,
    };
    use crate::store::FlowSqliteStore;
    use crate::triggers::TriggerManager;

    fn require_local_mukutistsh() -> crate::discovery::RuntimeInfo {
        match discover_mukutistsh(None) {
            RuntimeStatus::Ready(info) => info,
            other => panic!("Expected ready MukutistSh runtime in PATH or $HOME, got: {other:?}"),
        }
    }

    #[test]
    fn runtime_discovery_and_user_local_install_respect_safety_contracts() {
        assert_eq!(
            parse_mukutistsh_version("mukutistsh 0.1.0\n"),
            Some(("0.1.0".to_string(), (0, 1, 0)))
        );
        assert!(parse_mukutistsh_version("other-tool 0.1.0").is_none());

        let rt = require_local_mukutistsh();
        assert_eq!(rt.version, "0.1.0");
        assert!(!rt.sha256.is_empty());
        assert!(rt.detected_subruntimes.iter().any(|r| r.contains("Python")));

        let Ok(tmp) = tempfile::tempdir() else {
            panic!("tempdir failed");
        };
        let installed = install_user_local_mukutistsh(Some(&rt.path), tmp.path(), false);
        assert!(installed.is_ok());
        let inst_info = installed.unwrap_or_else(|_| unreachable!());
        assert_eq!(inst_info.sha256, rt.sha256);
        assert!(inst_info.path.starts_with(tmp.path()));

        // Calling again with allow_overwrite = false reuses healthy installed runtime without error
        let reused = install_user_local_mukutistsh(Some(&rt.path), tmp.path(), false);
        assert!(reused.is_ok());
    }

    #[test]
    fn executes_system_check_and_project_backup_and_polyglot_via_mukutistsh() {
        let rt = require_local_mukutistsh();
        let reg = NodeRegistry::with_builtins();
        let Ok(tmp) = tempfile::tempdir() else {
            panic!("tempdir failed");
        };
        let artifacts = tmp.path().join("artifacts");

        // 1. Run System Check template end-to-end
        let sys_wf = build_system_check(&reg);
        let sys_rec = run_workflow_blocking(&sys_wf, &reg, &rt, &artifacts, ExecutionMode::Manual);
        assert!(sys_rec.is_ok(), "System check failed: {:?}", sys_rec.err());
        let sys_done = sys_rec.unwrap_or_else(|_| unreachable!());
        assert_eq!(sys_done.status, "success");
        assert_eq!(
            sys_done.node_summaries.get("n_disk").map(|n| n.status),
            Some(NodeExecStatus::Success)
        );

        // 2. Run Project Backup template against real temporary directory using mukutistsh compress + hash!
        let proj_src = tmp.path().join("sample_project");
        let backup_dst = tmp.path().join("backups");
        assert!(fs::create_dir_all(&proj_src).is_ok());
        assert!(fs::write(proj_src.join("main.rs"), "fn main() {}\n").is_ok());

        let mut backup_wf = build_project_backup(&reg);
        let archive_file = tmp.path().join("project_snapshot.zip");
        let final_backup_file = backup_dst.join("project_snapshot.zip");
        if let Some(n) = backup_wf.node_by_id_mut("n_mkdir") {
            n.params.insert(
                "path".into(),
                serde_json::Value::String(backup_dst.to_string_lossy().into_owned()),
            );
        }
        if let Some(n) = backup_wf.node_by_id_mut("n_arch") {
            n.params.insert(
                "source".into(),
                serde_json::Value::String(proj_src.to_string_lossy().into_owned()),
            );
            n.params.insert(
                "output".into(),
                serde_json::Value::String(archive_file.to_string_lossy().into_owned()),
            );
        }
        if let Some(n) = backup_wf.node_by_id_mut("n_copy") {
            n.params.insert(
                "destination".into(),
                serde_json::Value::String(final_backup_file.to_string_lossy().into_owned()),
            );
        }

        let b_rec = run_workflow_blocking(&backup_wf, &reg, &rt, &artifacts, ExecutionMode::Manual)
            .unwrap_or_else(|e| panic!("Backup workflow failed: {e}"));
        assert_eq!(
            b_rec.status, "success",
            "Backup status != success, logs: {:?}",
            b_rec.logs
        );
        assert!(final_backup_file.is_file());

        // 3. Polyglot @sh -> @node -> @python + Secret Redaction + SQLite Store
        let mut poly = WorkflowDocument::new_empty("Polyglot & Redaction");
        poly.variables.insert(
            "API_SECRET".into(),
            WorkflowVariable {
                value: serde_json::json!("TOP_SECRET_KEY_999"),
                secret: true,
                description: String::new(),
            },
        );
        let n_t = reg
            .instantiate("trigger.manual", "t1".into())
            .unwrap_or_else(|| unreachable!());
        let mut n_sh = reg
            .instantiate("script.bash", "sh1".into())
            .unwrap_or_else(|| unreachable!());
        n_sh.params.insert(
            "code".into(),
            serde_json::json!("flow_emit_json '{\"num\": 19}'"),
        );
        let mut n_js = reg
            .instantiate("script.node", "js1".into())
            .unwrap_or_else(|| unreachable!());
        n_js.params.insert(
            "code".into(),
            serde_json::json!(
                "flowEmit({ computed: flowIn.num + 23, leaked: 'TOP_SECRET_KEY_999' });"
            ),
        );
        let n_log = reg
            .instantiate("notify.log", "log1".into())
            .unwrap_or_else(|| unreachable!());
        poly.nodes = vec![n_t, n_sh, n_js, n_log];
        poly.connections = vec![
            Connection {
                id: "c1".into(),
                from_node: "t1".into(),
                from_port: "trigger".into(),
                to_node: "sh1".into(),
                to_port: "in".into(),
            },
            Connection {
                id: "c2".into(),
                from_node: "sh1".into(),
                from_port: "out".into(),
                to_node: "js1".into(),
                to_port: "in".into(),
            },
            Connection {
                id: "c3".into(),
                from_node: "js1".into(),
                from_port: "out".into(),
                to_node: "log1".into(),
                to_port: "data".into(),
            },
        ];

        let poly_rec = run_workflow_blocking(&poly, &reg, &rt, &artifacts, ExecutionMode::Manual)
            .unwrap_or_else(|e| panic!("Polyglot workflow failed: {e}"));
        assert_eq!(poly_rec.status, "success");
        let js_out = &poly_rec.node_summaries["js1"].output_json;
        assert!(js_out.contains("42"));
        assert!(!js_out.contains("TOP_SECRET_KEY_999"));
        assert!(js_out.contains("[REDACTED]"));

        // Store in SQLite and verify persistence & secret redaction
        let store = FlowSqliteStore::open_at(&tmp.path().join("flow.db"))
            .unwrap_or_else(|e| panic!("SQLite failed: {e}"));
        assert!(store
            .record_execution_run(&poly_rec, &poly.secret_values(), 50)
            .is_ok());
        let recent = store.recent_runs(10).unwrap_or_default();
        assert_eq!(recent.len(), 1);
        assert!(!recent[0].node_summaries["js1"]
            .output_json
            .contains("TOP_SECRET_KEY_999"));
    }

    #[test]
    fn supports_debug_breakpoints_step_cancellation_plugins_and_inotify_triggers() {
        let rt = require_local_mukutistsh();
        let mut reg = NodeRegistry::with_builtins();

        // Load real sample external plugin from repository plugins/text_stats
        let repo_plugin_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."))
            .join("plugins")
            .join("text_stats");
        let manifest = PluginManifest::load_from_dir(&repo_plugin_dir)
            .unwrap_or_else(|e| panic!("Plugin load failed: {e}"));
        assert!(reg.register_plugin(manifest).is_ok());

        let Ok(tmp) = tempfile::tempdir() else {
            panic!("tempdir failed");
        };
        let artifacts = tmp.path().join("artifacts");

        // 1. Build workflow using external plugin + debug breakpoint on `p1`
        let mut wf = WorkflowDocument::new_empty("Plugin Debug Flow");
        let n_t = reg
            .instantiate("trigger.manual", "t1".into())
            .unwrap_or_else(|| unreachable!());
        let mut n_p = reg
            .instantiate("plugin.text_stats.analyze", "p1".into())
            .unwrap_or_else(|| unreachable!());
        n_p.params.insert(
            "fallback_text".into(),
            serde_json::json!("one two three four"),
        );
        let n_log = reg
            .instantiate("notify.log", "l1".into())
            .unwrap_or_else(|| unreachable!());
        wf.nodes = vec![n_t, n_p, n_log];
        wf.connections = vec![
            Connection {
                id: "c1".into(),
                from_node: "t1".into(),
                from_port: "trigger".into(),
                to_node: "p1".into(),
                to_port: "trigger".into(),
            },
            Connection {
                id: "c2".into(),
                from_node: "p1".into(),
                from_port: "words".into(),
                to_node: "l1".into(),
                to_port: "data".into(),
            },
        ];

        let mut bps = BTreeSet::new();
        bps.insert("p1".to_string());
        let handle = start_workflow_execution(
            &wf,
            &reg,
            &rt,
            &artifacts,
            ExecutionMode::Debug {
                breakpoints: bps,
                start_paused: false,
            },
            None,
        )
        .unwrap_or_else(|e| panic!("Debug start failed: {e}"));

        // Wait until `p1` hits breakpoint -> step to `l1` -> resume!
        let mut saw_p1_pause = false;
        let mut saw_l1_pause = false;
        for _ in 0..80 {
            if let Some(ev) = handle.recv_timeout(Duration::from_millis(100)) {
                match ev {
                    FlowEvent::NodePaused { node_id, seq, .. } if node_id == "p1" => {
                        saw_p1_pause = true;
                        assert!(handle.debug_step_next(seq).is_ok());
                    }
                    FlowEvent::NodePaused { node_id, seq, .. } if node_id == "l1" => {
                        saw_l1_pause = true;
                        assert!(handle.debug_resume(seq).is_ok());
                    }
                    FlowEvent::ProcessFinished { .. } => break,
                    _ => {}
                }
            }
        }
        assert!(saw_p1_pause, "Did not pause on p1 breakpoint");
        assert!(saw_l1_pause, "Did not step-pause on l1");

        // 2. Test process-group cancellation on a long delay workflow
        let mut slow = WorkflowDocument::new_empty("Cancellable Flow");
        let st = reg
            .instantiate("trigger.manual", "t1".into())
            .unwrap_or_else(|| unreachable!());
        let mut sd = reg
            .instantiate("logic.delay", "d1".into())
            .unwrap_or_else(|| unreachable!());
        sd.params.insert("seconds".into(), serde_json::json!(15.0));
        slow.nodes = vec![st, sd];
        slow.connections = vec![Connection {
            id: "c1".into(),
            from_node: "t1".into(),
            from_port: "trigger".into(),
            to_node: "d1".into(),
            to_port: "in".into(),
        }];

        let slow_handle =
            start_workflow_execution(&slow, &reg, &rt, &artifacts, ExecutionMode::Manual, None)
                .unwrap_or_else(|e| panic!("Slow workflow start failed: {e}"));
        std::thread::sleep(Duration::from_millis(250));
        slow_handle.cancel();
        let slow_rec = collect_run_to_completion(&slow, slow_handle)
            .unwrap_or_else(|e| panic!("Cancel collection failed: {e}"));
        assert_eq!(slow_rec.status, "cancelled");

        // 3. Test zero-polling inotify TriggerManager firing a real MukutistSh workflow on file creation!
        let watch_dir = tmp.path().join("watched_inbox");
        let out_marker = tmp.path().join("triggered_marker.txt");
        assert!(fs::create_dir_all(&watch_dir).is_ok());

        let mut trig_wf = WorkflowDocument::new_empty("Inotify Auto Flow");
        let mut t_fc = reg
            .instantiate("trigger.file_created", "tf1".into())
            .unwrap_or_else(|| unreachable!());
        t_fc.params.insert(
            "watch_dir".into(),
            serde_json::Value::String(watch_dir.to_string_lossy().into_owned()),
        );
        t_fc.params
            .insert("pattern".into(), serde_json::Value::String("*.txt".into()));
        let f_read = reg
            .instantiate("file.read", "fr1".into())
            .unwrap_or_else(|| unreachable!());
        let mut w_node = reg
            .instantiate("file.write", "fw1".into())
            .unwrap_or_else(|| unreachable!());
        w_node.params.insert(
            "path".into(),
            serde_json::Value::String(out_marker.to_string_lossy().into_owned()),
        );
        trig_wf.nodes = vec![t_fc, f_read, w_node];
        trig_wf.connections = vec![
            Connection {
                id: "c1".into(),
                from_node: "tf1".into(),
                from_port: "file".into(),
                to_node: "fr1".into(),
                to_port: "path".into(),
            },
            Connection {
                id: "c2".into(),
                from_node: "fr1".into(),
                from_port: "content".into(),
                to_node: "fw1".into(),
                to_port: "content".into(),
            },
        ];

        let (ev_tx, ev_rx) = mpsc::channel();
        let mut mgr = TriggerManager::start(
            reg.clone(),
            Some(rt),
            artifacts,
            2,
            Arc::new(move |ev| {
                let _ = ev_tx.send(ev);
            }),
        )
        .unwrap_or_else(|e| panic!("TriggerManager start failed: {e}"));

        mgr.sync_workflows(&[trig_wf]);
        std::thread::sleep(Duration::from_millis(80));
        assert!(fs::write(watch_dir.join("hello.txt"), "payload-from-inotify").is_ok());

        let fired = ev_rx.recv_timeout(Duration::from_secs(5));
        assert!(fired.is_ok(), "Inotify trigger did not fire within 5s");
        let fire_ev = fired.unwrap_or_else(|_| unreachable!());
        assert_eq!(fire_ev.trigger_type, "trigger.file_created");
        assert!(fire_ev.run_result.is_some_and(|r| r.is_ok()));
        assert_eq!(
            fs::read_to_string(&out_marker).unwrap_or_default(),
            "payload-from-inotify"
        );
        mgr.shutdown();
    }

    #[test]
    fn image_organizer_skips_non_images_and_script_python_redacts_stdout_secrets() {
        use flow_core::templates::build_image_organizer;

        let rt = require_local_mukutistsh();
        let reg = NodeRegistry::with_builtins();
        let tmp = tempfile::tempdir().expect("tempdir");
        let artifacts = tmp.path().join("artifacts");

        // 1. Image Organizer with a .txt input MUST skip file.image_resize and file.move
        let mut org_wf = build_image_organizer(&reg);
        let note_file = tmp.path().join("readme.txt");
        fs::write(&note_file, "not an image").unwrap();
        let dest_dir = tmp.path().join("pics");
        if let Some(n) = org_wf.node_by_id_mut("n_ext") {
            n.params.insert(
                "file_fallback".into(),
                serde_json::json!(note_file.to_string_lossy().into_owned()),
            );
        }
        if let Some(n) = org_wf.node_by_id_mut("n_mkdir") {
            n.params.insert(
                "path".into(),
                serde_json::json!(dest_dir.to_string_lossy().into_owned()),
            );
        }
        if let Some(n) = org_wf.node_by_id_mut("n_move") {
            n.params.insert(
                "destination".into(),
                serde_json::json!(dest_dir.to_string_lossy().into_owned()),
            );
        }
        let rec_org = run_workflow_blocking(
            &org_wf,
            &reg,
            &rt,
            &artifacts,
            ExecutionMode::Triggered {
                trigger_type: "trigger.file_created".into(),
                payload: serde_json::json!({ "file": note_file.to_string_lossy() }),
            },
        )
        .expect("image organizer run");
        assert_eq!(rec_org.status, "success");
        assert_eq!(
            rec_org.node_summaries.get("n_resize").map(|s| s.status),
            Some(NodeExecStatus::Skipped)
        );
        assert_eq!(
            rec_org.node_summaries.get("n_move").map(|s| s.status),
            Some(NodeExecStatus::Skipped)
        );

        // 2. script.python print() stdout is captured & secret containing quotes is safely redacted
        let mut py_wf = WorkflowDocument::new_empty("Py Stdout & Secret Quote Test");
        py_wf.variables.insert(
            "API_TOKEN".into(),
            WorkflowVariable {
                value: serde_json::json!("sec\"with'quotes"),
                secret: true,
                description: String::new(),
            },
        );
        let t_m = reg.instantiate("trigger.manual", "t1".into()).unwrap();
        let mut n_py = reg.instantiate("script.python", "p1".into()).unwrap();
        n_py.params.insert(
            "code".into(),
            serde_json::json!("print('leaked:', flow_vars['API_TOKEN'])\nflow_out = {'ok': True, 'raw': flow_vars['API_TOKEN']}"),
        );
        py_wf.nodes = vec![t_m, n_py];
        py_wf.connections = vec![Connection {
            id: "c1".into(),
            from_node: "t1".into(),
            from_port: "trigger".into(),
            to_node: "p1".into(),
            to_port: "in".into(),
        }];
        let py_rec = run_workflow_blocking(&py_wf, &reg, &rt, &artifacts, ExecutionMode::Manual)
            .expect("py run");
        assert_eq!(py_rec.status, "success");
        let out_json = &py_rec.node_summaries["p1"].output_json;
        assert!(out_json.contains("leaked:"));
        assert!(!out_json.contains("with'quotes"));
        assert!(out_json.contains("[REDACTED]"));
    }
}
