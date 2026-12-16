pub mod discovery;
pub mod runner;
pub mod secrets;
pub mod store;
pub mod triggers;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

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

    static TG_ENV_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

    #[test]
    fn secret_store_isolates_workflows_and_sets_0600_mode() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("tempdir");
        let store_path = tmp.path().join("secrets.json");
        let store = crate::secrets::FlowSecretStore::open_at(&store_path);

        store
            .set_workflow_secret("wf_a", "telegram_bot_token", "111:TOKEN_A")
            .expect("save wf_a");
        store
            .set_workflow_secret("wf_b", "telegram_bot_token", "222:TOKEN_B")
            .expect("save wf_b");

        let mode = fs::metadata(&store_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        assert_eq!(
            store
                .secrets_for_workflow("wf_a")
                .get("telegram_bot_token")
                .map(String::as_str),
            Some("111:TOKEN_A")
        );
        assert_eq!(
            store
                .secrets_for_workflow("wf_b")
                .get("telegram_bot_token")
                .map(String::as_str),
            Some("222:TOKEN_B")
        );

        let reg = NodeRegistry::with_builtins();
        let mut wf_a = flow_core::templates::build_telegram_bot_example(&reg);
        wf_a.id = "wf_a".into();
        let (injected, secrets_list) = crate::secrets::inject_secrets_into_doc(&wf_a, &store);
        // Original wf_a remains clean/unmutated
        assert_eq!(
            wf_a.variables["telegram_bot_token"].value,
            serde_json::json!("")
        );
        assert_eq!(
            injected.variables["telegram_bot_token"].value,
            serde_json::json!("111:TOKEN_A")
        );
        assert!(secrets_list.contains(&"111:TOKEN_A".to_string()));
    }

    #[test]
    fn telegram_poller_skips_initial_backlog_tracks_offset_and_triggers_filtered_flow() {
        let _env_guard = TG_ENV_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use std::io::{Read, Write};
        let rt = require_local_mukutistsh();
        let reg = NodeRegistry::with_builtins();
        let tmp = tempfile::tempdir().expect("tempdir");
        let artifacts = tmp.path().join("artifacts");
        let secret_path = tmp.path().join("secrets.json");
        let offset_path = tmp.path().join("telegram_offsets.json");
        let marker_path = tmp.path().join("bot_handled.txt");

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");
        let prev_env = std::env::var("BANYUX_FLOW_TELEGRAM_API_BASE").ok();
        std::env::set_var("BANYUX_FLOW_TELEGRAM_API_BASE", &base_url);

        let seen_requests = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_cl = Arc::clone(&seen_requests);
        let stop_srv = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_cl = Arc::clone(&stop_srv);

        let srv_handle = std::thread::spawn(move || {
            let mut poll_step = 0usize;
            let deadline = Instant::now() + Duration::from_secs(12);
            while !stop_cl.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < deadline {
                let mut stream = match listener.accept() {
                    Ok((s, _)) => s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(15));
                        continue;
                    }
                    Err(_) => break,
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut buf = Vec::new();
                let mut tmp_b = [0u8; 4096];
                while let Ok(n) = stream.read(&mut tmp_b) {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp_b[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&buf).to_string();
                let first_line = req.lines().next().unwrap_or("").to_string();
                seen_cl.lock().unwrap().push(first_line.clone());

                let (status, body) = if first_line.contains("/getUpdates")
                    && first_line.contains("offset=-1")
                {
                    // Historical pre-startup message 100 MUST be skipped
                    ("200 OK", r#"{"ok":true,"result":[{"update_id":100,"message":{"message_id":1,"chat":{"id":777},"from":{"id":777,"username":"u"},"text":"/old"}}]}"#.to_string())
                } else if first_line.contains("/getUpdates") {
                    poll_step += 1;
                    match poll_step {
                        1 => {
                            // 101: wrong chat; 102: edited_message ignored; 103: matches allowed chat & /Status@bot
                            ("200 OK", r#"{"ok":true,"result":[
                                {"update_id":101,"message":{"message_id":2,"chat":{"id":999},"from":{"id":999},"text":"/status"}},
                                {"update_id":102,"edited_message":{"message_id":3,"chat":{"id":777},"from":{"id":777},"text":"/status edited"}},
                                {"update_id":103,"message":{"message_id":4,"chat":{"id":777,"type":"private"},"from":{"id":777,"username":"mukti_tg","first_name":"Mukti"},"text":"/Status@testbot  ok"}}
                            ]}"#.to_string())
                        }
                        2 => ("200 OK", r#"{"ok":true,"result":[]}"#.to_string()),
                        3 => (
                            "500 Internal Server Error",
                            r#"{"ok":false,"description":"upstream glitch"}"#.to_string(),
                        ),
                        _ => {
                            std::thread::sleep(Duration::from_millis(80));
                            ("200 OK", r#"{"ok":true,"result":[]}"#.to_string())
                        }
                    }
                } else if first_line.contains("/sendMessage") {
                    (
                        "200 OK",
                        r#"{"ok":true,"result":{"message_id":500}}"#.to_string(),
                    )
                } else {
                    ("404 Not Found", r#"{"ok":false}"#.to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let secret_store = crate::secrets::FlowSecretStore::open_at(&secret_path);
        secret_store
            .set_workflow_secret(
                "wf_tg_poll_test",
                "telegram_bot_token",
                "321321:POLL_TOK_XYZ",
            )
            .unwrap();

        let mut wf = WorkflowDocument::new_empty("Telegram Poll Test");
        wf.id = "wf_tg_poll_test".into();
        wf.variables.insert(
            "telegram_bot_token".into(),
            WorkflowVariable {
                value: serde_json::json!(""),
                secret: true,
                description: "bot".into(),
            },
        );
        let mut n1 = reg
            .instantiate("trigger.telegram_message", "n1".into())
            .unwrap();
        n1.params.insert(
            "bot_token".into(),
            serde_json::json!("{{vars.telegram_bot_token}}"),
        );
        n1.params
            .insert("command_filter".into(), serde_json::json!("/status,/ping"));
        n1.params
            .insert("allowed_chat_ids".into(), serde_json::json!("777"));

        let mut n2 = reg.instantiate("file.write", "n2".into()).unwrap();
        n2.params.insert(
            "path".into(),
            serde_json::json!(marker_path.to_string_lossy().to_string()),
        );
        n2.params.insert("content".into(), serde_json::json!(""));

        let mut n3 = reg
            .instantiate("telegram.send_message", "n3".into())
            .unwrap();
        n3.params.insert(
            "bot_token".into(),
            serde_json::json!("{{vars.telegram_bot_token}}"),
        );
        n3.params
            .insert("chat_id".into(), serde_json::json!("{{n1.chat_id}}"));
        n3.params.insert(
            "text".into(),
            serde_json::json!("cmd={{n1.command}} args={{n1.args}}"),
        );

        wf.nodes = vec![n1, n2, n3];
        wf.connections = vec![
            Connection {
                id: "c1".into(),
                from_node: "n1".into(),
                from_port: "args".into(),
                to_node: "n2".into(),
                to_port: "content".into(),
            },
            Connection {
                id: "c2".into(),
                from_node: "n1".into(),
                from_port: "trigger".into(),
                to_node: "n3".into(),
                to_port: "in".into(),
            },
        ];

        let (ev_tx, ev_rx) = mpsc::channel();
        let mut mgr = TriggerManager::start_with_stores(
            reg,
            Some(rt),
            artifacts,
            2,
            secret_path,
            offset_path.clone(),
            Arc::new(move |ev| {
                let _ = ev_tx.send(ev);
            }),
        )
        .expect("start trigger manager");

        mgr.set_telegram_enabled(true);
        mgr.sync_workflows(&[wf]);

        let fired = ev_rx.recv_timeout(Duration::from_secs(8));
        assert!(fired.is_ok(), "Telegram trigger did not fire within 8s");
        let fire_ev = fired.unwrap();
        assert_eq!(fire_ev.trigger_type, "trigger.telegram_message");
        assert!(
            fire_ev.run_result.as_ref().is_some_and(|r| r.is_ok()),
            "run_result={:?}",
            fire_ev.run_result
        );
        assert_eq!(fs::read_to_string(&marker_path).unwrap_or_default(), "ok");

        std::thread::sleep(Duration::from_millis(350));
        let st = mgr.telegram_status();
        assert!(st.enabled);
        assert_eq!(st.active_pollers, 1);

        stop_srv.store(true, std::sync::atomic::Ordering::SeqCst);
        mgr.shutdown();
        let _ = srv_handle.join();

        let off_store = crate::secrets::TelegramOffsetStore::open_at(&offset_path);
        let token_hash = crate::secrets::hash_token("321321:POLL_TOK_XYZ");
        assert_eq!(off_store.get(&token_hash), Some(104));

        let reqs = seen_requests.lock().unwrap().clone();
        assert!(
            reqs.iter().any(|r| r.contains("offset=104")),
            "expected offset=104 poll, got {reqs:?}"
        );
        assert!(
            reqs.iter().any(|r| r.contains("/sendMessage")),
            "expected sendMessage, got {reqs:?}"
        );

        if let Some(prev) = prev_env {
            std::env::set_var("BANYUX_FLOW_TELEGRAM_API_BASE", prev);
        } else {
            std::env::remove_var("BANYUX_FLOW_TELEGRAM_API_BASE");
        }
    }

    #[test]
    fn telegram_poller_queues_burst_without_dropping_when_concurrency_capped() {
        let _env_guard = TG_ENV_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use std::io::{Read, Write};
        let rt = require_local_mukutistsh();
        let reg = NodeRegistry::with_builtins();
        let tmp = tempfile::tempdir().expect("tempdir");
        let artifacts = tmp.path().join("artifacts");
        let secret_path = tmp.path().join("secrets.json");
        let offset_path = tmp.path().join("telegram_offsets.json");
        let marker_path = tmp.path().join("burst_log.txt");

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");
        let prev_env = std::env::var("BANYUX_FLOW_TELEGRAM_API_BASE").ok();
        std::env::set_var("BANYUX_FLOW_TELEGRAM_API_BASE", &base_url);

        let stop_srv = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_cl = Arc::clone(&stop_srv);

        let srv_handle = std::thread::spawn(move || {
            let mut poll_step = 0usize;
            let deadline = Instant::now() + Duration::from_secs(12);
            while !stop_cl.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < deadline {
                let mut stream = match listener.accept() {
                    Ok((s, _)) => s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    }
                    Err(_) => break,
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
                let body = if req_str.contains("offset=-1") {
                    r#"{"ok":true,"result":[]}"#.to_string()
                } else if req_str.contains("/getUpdates") && poll_step == 0 {
                    poll_step += 1;
                    r#"{"ok":true,"result":[
                        {"update_id":201,"message":{"message_id":1,"chat":{"id":777},"text":"/ping m1"}},
                        {"update_id":202,"message":{"message_id":2,"chat":{"id":777},"text":"/ping m2"}},
                        {"update_id":203,"message":{"message_id":3,"chat":{"id":777},"text":"/ping m3"}}
                    ]}"#
                    .to_string()
                } else {
                    std::thread::sleep(Duration::from_millis(120));
                    r#"{"ok":true,"result":[]}"#.to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let secret_store = crate::secrets::FlowSecretStore::open_at(&secret_path);
        secret_store
            .set_workflow_secret("wf_burst", "telegram_bot_token", "445566:BURST_TOK")
            .unwrap();

        let mut wf = WorkflowDocument::new_empty("Burst Test");
        wf.id = "wf_burst".into();
        wf.variables.insert(
            "telegram_bot_token".into(),
            WorkflowVariable {
                value: serde_json::json!(""),
                secret: true,
                description: String::new(),
            },
        );
        let mut n1 = reg
            .instantiate("trigger.telegram_message", "n1".into())
            .unwrap();
        n1.params.insert(
            "bot_token".into(),
            serde_json::json!("{{vars.telegram_bot_token}}"),
        );
        let mut n2 = reg.instantiate("file.write", "n2".into()).unwrap();
        n2.params.insert(
            "path".into(),
            serde_json::json!(marker_path.to_string_lossy().to_string()),
        );
        n2.params
            .insert("content".into(), serde_json::json!("{{n1.args}}\n"));
        n2.params.insert("append".into(), serde_json::json!(true));
        wf.nodes = vec![n1, n2];
        wf.connections = vec![Connection {
            id: "c1".into(),
            from_node: "n1".into(),
            from_port: "trigger".into(),
            to_node: "n2".into(),
            to_port: "in".into(),
        }];

        let (ev_tx, ev_rx) = mpsc::channel();
        let mut mgr = TriggerManager::start_with_stores(
            reg,
            Some(rt),
            artifacts,
            1, // concurrency_cap = 1 must queue, NOT drop 2 of the 3 burst updates!
            secret_path,
            offset_path,
            Arc::new(move |ev| {
                let _ = ev_tx.send(ev);
            }),
        )
        .expect("start trigger manager");

        mgr.set_telegram_enabled(true);
        mgr.sync_workflows(&[wf]);

        let mut count = 0usize;
        let wait_until = Instant::now() + Duration::from_secs(12);
        while count < 3 && Instant::now() < wait_until {
            if ev_rx.recv_timeout(Duration::from_millis(500)).is_ok() {
                count += 1;
            }
        }
        stop_srv.store(true, std::sync::atomic::Ordering::SeqCst);
        mgr.shutdown();
        let _ = srv_handle.join();

        if let Some(prev) = prev_env {
            std::env::set_var("BANYUX_FLOW_TELEGRAM_API_BASE", prev);
        } else {
            std::env::remove_var("BANYUX_FLOW_TELEGRAM_API_BASE");
        }

        assert_eq!(
            count, 3,
            "Expected all 3 burst updates to fire without drop"
        );
    }
}
