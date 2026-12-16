use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::Application;

use flow_compiler::compile_workflow;
use flow_core::config::{default_config_path, default_data_dir, FlowAppConfig};
use flow_core::plugins::discover_plugins_in_dir;
use flow_core::registry::NodeRegistry;
use flow_core::schema::{missing_required_secrets, WorkflowDocument};
use flow_core::templates::all_example_workflows;
use flow_core::validator::{validate_workflow, IssueSeverity};
use flow_runtime::discovery::{discover_mukutistsh, install_mukutistsh_via_cargo, RuntimeStatus};
use flow_runtime::runner::{
    run_workflow_blocking_with_secrets, write_compiled_mkti_artifact, ExecutionMode,
};
use flow_runtime::secrets::{inject_secrets_into_doc, FlowSecretStore};
use flow_runtime::store::FlowSqliteStore;
use flow_runtime::triggers::TriggerManager;
use flow_ui::window::FlowMainWindow;

pub const APP_ID: &str = "org.banyux.Flow";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    // Hard security boundary: never run BANYUX Flow as root.
    let euid = unsafe { libc::geteuid() };
    if euid == 0 {
        eprintln!(
            "Error: BANYUX Flow refuses to run as root (UID 0). Run as a regular desktop user."
        );
        return ExitCode::from(1);
    }

    let args: Vec<String> = env::args().skip(1).collect();
    if let Some(first) = args.first().map(String::as_str) {
        match first {
            "-h" | "--help" | "help" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" | "version" => {
                println!("banyux-flow {APP_VERSION}");
                return ExitCode::SUCCESS;
            }
            "--doctor" | "doctor" => {
                return cmd_doctor();
            }
            "validate" => {
                return cmd_validate(&args[1..]);
            }
            "compile" => {
                return cmd_compile(&args[1..]);
            }
            "run" => {
                return cmd_run(&args[1..]);
            }
            "watch-triggers" => {
                return cmd_watch_triggers(&args[1..]);
            }
            "export-examples" => {
                return cmd_export_examples(&args[1..]);
            }
            "setup-runtime" => {
                return cmd_setup_runtime(&args[1..]);
            }
            _ => {}
        }
    }

    let autorun = args.iter().any(|a| a == "--autorun");
    let initial_file = args.iter().find(|a| !a.starts_with('-')).map(PathBuf::from);

    if std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "cairo");
    }
    let app = Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    app.connect_activate(move |gtk_app| {
        let win_state = FlowMainWindow::build(gtk_app, initial_file.as_deref());
        win_state.window.maximize();
        win_state.window.present();
        if autorun {
            let ws = std::rc::Rc::clone(&win_state);
            glib::timeout_add_local_once(Duration::from_millis(200), move || {
                let _ = ws.start_run(false);
            });
        }
    });

    // Pass only program name to GTK so file path arguments are handled cleanly above
    let prog = env::args()
        .next()
        .unwrap_or_else(|| "banyux-flow".to_string());
    let code = app.run_with_args(&[prog]);
    ExitCode::from(code.value() as u8)
}

fn print_help() {
    println!(
        "BANYUX Flow v{APP_VERSION} - Native Linux Visual Workflow Automation Platform
Primary Execution Runtime: MukutistSh (.mkti)

USAGE:
  banyux-flow [WORKFLOW.flow]              Launch native GTK4 visual workflow editor
  banyux-flow validate <WORKFLOW.flow>     Validate a .flow graph and port connections
  banyux-flow compile <WORKFLOW.flow> [-o OUT.mkti]
                                           Compile a .flow graph into a MukutistSh .mkti script
  banyux-flow run <WORKFLOW.flow>          Validate, compile, and execute via MukutistSh
  banyux-flow watch-triggers [DIR]         Run user-level inotify & schedule trigger watcher
                                           (only executes workflows with allow_background_execution=true)
  banyux-flow export-examples <OUT_DIR>    Write all built-in example .flow files to OUT_DIR
  banyux-flow setup-runtime [--update]     Check MukutistSh or install/update via Cargo (crates.io)
  banyux-flow --doctor                     Inspect MukutistSh runtime, plugins, and config health
  banyux-flow --version                    Print version
  banyux-flow --help                       Print this help message"
    );
}

fn load_configured_registry(cfg: &FlowAppConfig) -> (NodeRegistry, Vec<String>) {
    let mut reg = NodeRegistry::with_builtins();
    let mut warnings = Vec::new();
    let p_dir = PathBuf::from(&cfg.plugin_dir);
    let (mut manifests, w1) = discover_plugins_in_dir(&p_dir);
    warnings.extend(w1);
    let sys_plugs = PathBuf::from("/usr/share/banyux-flow/plugins");
    if sys_plugs.is_dir() && sys_plugs != p_dir {
        let (m2, w2) = discover_plugins_in_dir(&sys_plugs);
        manifests.extend(m2);
        warnings.extend(w2);
    }
    for m in manifests {
        if let Err(e) = reg.register_plugin(m) {
            warnings.push(e);
        }
    }
    (reg, warnings)
}

fn cmd_doctor() -> ExitCode {
    let (cfg, cfg_warn) = FlowAppConfig::load_default();
    let (reg, plug_warn) = load_configured_registry(&cfg);
    let rt_opt = if cfg.mukutistsh_path.trim().is_empty() {
        None
    } else {
        Some(cfg.mukutistsh_path.as_str())
    };
    let rt = discover_mukutistsh(rt_opt);

    println!("BANYUX Flow v{APP_VERSION} Diagnostics");
    println!("Config File:   {}", default_config_path().display());
    println!("Library Dir:   {}", cfg.library_dir);
    println!("Plugins Dir:   {}", cfg.plugin_dir);
    println!("Artifacts Dir: {}", cfg.artifacts_dir);
    println!(
        "Built-in + Plugin Nodes: {} ({} external plugins)",
        reg.all_specs().len(),
        reg.plugins().len()
    );
    println!("Runtime:       {}", rt.summary_line());
    if let RuntimeStatus::Ready(ref info) = rt {
        println!("SHA-256:       {}", info.sha256);
        println!("Sub-Runtimes:  {}", info.detected_subruntimes.join(", "));
    }
    for w in cfg_warn.into_iter().chain(plug_warn) {
        eprintln!("Warning: {w}");
    }
    if rt.is_ready() || cfg.editor_only_mode {
        println!("Result: HEALTHY");
        ExitCode::SUCCESS
    } else {
        println!("Result: EDITOR_ONLY (MukutistSh not found)");
        ExitCode::SUCCESS
    }
}

fn cmd_validate(args: &[String]) -> ExitCode {
    let Some(path_str) = args.first() else {
        eprintln!("Usage: banyux-flow validate <WORKFLOW.flow>");
        return ExitCode::from(2);
    };
    let (cfg, _) = FlowAppConfig::load_default();
    let (reg, _) = load_configured_registry(&cfg);
    let doc = match WorkflowDocument::load_from_path(Path::new(path_str)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::from(1);
        }
    };
    let rep = validate_workflow(&doc, &reg);
    for issue in &rep.issues {
        let tag = if issue.severity == IssueSeverity::Error {
            "ERROR"
        } else {
            "WARN"
        };
        println!("[{tag} {}] {}", issue.code, issue.message);
    }
    if rep.is_valid() {
        println!(
            "VALID: `{}` ({} nodes, {} connections)",
            doc.name,
            doc.nodes.len(),
            doc.connections.len()
        );
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_compile(args: &[String]) -> ExitCode {
    let Some(path_str) = args.first() else {
        eprintln!("Usage: banyux-flow compile <WORKFLOW.flow> [-o OUT.mkti]");
        return ExitCode::from(2);
    };
    let mut out_path: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            out_path = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            i += 1;
        }
    }

    let (cfg, _) = FlowAppConfig::load_default();
    let (reg, _) = load_configured_registry(&cfg);
    let doc = match WorkflowDocument::load_from_path(Path::new(path_str)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::from(1);
        }
    };
    let compiled = match compile_workflow(&doc, &reg) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    if let Some(dst) = out_path {
        if let Err(e) = fs::write(&dst, compiled.mkti_source.as_bytes()) {
            eprintln!("Failed to write {}: {e}", dst.display());
            return ExitCode::from(1);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o600));
        }
        println!(
            "Compiled `{}` -> {} ({} MukutistSh blocks)",
            compiled.workflow_name,
            dst.display(),
            compiled.block_count
        );
    } else {
        let dst = match write_compiled_mkti_artifact(&compiled, Path::new(&cfg.artifacts_dir)) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(1);
            }
        };
        println!(
            "Compiled `{}` -> {} ({} MukutistSh blocks)",
            compiled.workflow_name,
            dst.display(),
            compiled.block_count
        );
    }
    ExitCode::SUCCESS
}

fn cmd_run(args: &[String]) -> ExitCode {
    let Some(path_str) = args.first() else {
        eprintln!("Usage: banyux-flow run <WORKFLOW.flow>");
        return ExitCode::from(2);
    };
    let (cfg, _) = FlowAppConfig::load_default();
    let (reg, _) = load_configured_registry(&cfg);
    let rt_opt = if cfg.mukutistsh_path.trim().is_empty() {
        None
    } else {
        Some(cfg.mukutistsh_path.as_str())
    };
    let RuntimeStatus::Ready(rt_info) = discover_mukutistsh(rt_opt) else {
        eprintln!("Error: Compatible MukutistSh runtime not found. Run `banyux-flow --doctor`.");
        return ExitCode::from(1);
    };

    let doc = match WorkflowDocument::load_from_path(Path::new(path_str)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::from(1);
        }
    };

    let secret_store = FlowSecretStore::open_default();
    let stored_vars = secret_store.secrets_for_workflow(&doc.id);
    let missing = missing_required_secrets(&doc, &stored_vars);
    if !missing.is_empty() {
        for req in &missing {
            eprintln!(
                "Error: Workflow `{}` is missing required secret token `{}` ({}). Open BANYUX Flow GUI to configure tokens before running.",
                doc.name, req.var_name, req.description
            );
        }
        return ExitCode::from(1);
    }

    let (_, secrets_for_log) = inject_secrets_into_doc(&doc, &secret_store);
    let rec = match run_workflow_blocking_with_secrets(
        &doc,
        &reg,
        &rt_info,
        Path::new(&cfg.artifacts_dir),
        ExecutionMode::Manual,
        Some(&secret_store),
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Execution failed to start: {e}");
            return ExitCode::from(1);
        }
    };

    for line in &rec.logs {
        println!("{line}");
    }
    if let Ok(store) = FlowSqliteStore::open_default() {
        let _ = store.record_execution_run(&rec, &secrets_for_log, 200);
    }
    println!(
        "Result: {} ({} ms)",
        rec.status.to_ascii_uppercase(),
        rec.duration_ms
    );
    if rec.status == "success" {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_watch_triggers(args: &[String]) -> ExitCode {
    let (cfg, _) = FlowAppConfig::load_default();
    let (reg, _) = load_configured_registry(&cfg);
    let rt_opt = if cfg.mukutistsh_path.trim().is_empty() {
        None
    } else {
        Some(cfg.mukutistsh_path.as_str())
    };
    let RuntimeStatus::Ready(rt_info) = discover_mukutistsh(rt_opt) else {
        eprintln!("Error: Compatible MukutistSh runtime not found.");
        return ExitCode::from(1);
    };

    let scan_dir = args
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&cfg.library_dir));

    let secret_store = FlowSecretStore::open_default();
    let mut active_wfs = Vec::new();
    if let Ok(rd) = fs::read_dir(&scan_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) == Some("flow") {
                if let Ok(doc) = WorkflowDocument::load_from_path(&p) {
                    if !doc.enabled {
                        continue;
                    }
                    if !doc.settings.allow_background_execution {
                        println!(
                            "[SKIP] {} ({}) skipped in watch-triggers: settings.allow_background_execution is false (enable it in Tokens / Workflow Settings)",
                            doc.name,
                            p.display()
                        );
                        continue;
                    }
                    let stored = secret_store.secrets_for_workflow(&doc.id);
                    let missing = missing_required_secrets(&doc, &stored);
                    for req in &missing {
                        eprintln!(
                            "[WARN] Workflow `{}` missing secret `{}` ({}) - configure token in BANYUX Flow UI",
                            doc.name, req.var_name, req.description
                        );
                    }
                    active_wfs.push(doc);
                }
            }
        }
    }

    println!(
        "BANYUX Flow Headless Trigger Runner watching {} background-enabled workflow(s) in {} (Ctrl+C to stop)",
        active_wfs.len(),
        scan_dir.display()
    );

    let stop = Arc::new(AtomicBool::new(false));
    let mut mgr = match TriggerManager::start(
        reg,
        Some(rt_info),
        PathBuf::from(&cfg.artifacts_dir),
        2,
        Arc::new(|ev| {
            let st = match &ev.run_result {
                Some(Ok(rec)) => format!("{} ({} ms)", rec.status, rec.duration_ms),
                Some(Err(err)) => format!("error: {err}"),
                None => "no-runtime".to_string(),
            };
            println!(
                "[TRIGGER] {} ({}) -> {}",
                ev.workflow_name, ev.trigger_type, st
            );
        }),
    ) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("Failed to initialize TriggerManager: {e}");
            return ExitCode::from(1);
        }
    };
    mgr.set_telegram_enabled(true);
    mgr.sync_workflows(&active_wfs);

    let mut last_tg_err: Option<String> = None;
    while !stop.load(Ordering::Relaxed) {
        let cur_err = mgr.telegram_status().last_error;
        if cur_err != last_tg_err {
            if let Some(ref e) = cur_err {
                eprintln!("[TELEGRAM ERROR] {e}");
            } else if last_tg_err.is_some() {
                println!("[TELEGRAM] Polling recovered.");
            }
            last_tg_err = cur_err;
        }
        thread::sleep(Duration::from_secs(1));
    }
    mgr.shutdown();
    ExitCode::SUCCESS
}

fn cmd_export_examples(args: &[String]) -> ExitCode {
    let out_dir = args
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("examples"));
    if let Err(e) = fs::create_dir_all(&out_dir) {
        eprintln!("Failed to create {}: {e}", out_dir.display());
        return ExitCode::from(1);
    }
    for wf in all_example_workflows() {
        let filename = format!(
            "{}.flow",
            wf.id.trim_start_matches("wf_example_").replace('_', "-")
        );
        let dst = out_dir.join(filename);
        if let Err(e) = wf.save_to_path(&dst) {
            eprintln!("Failed to save {}: {e}", dst.display());
            return ExitCode::from(1);
        }
        println!("Exported {}", dst.display());
    }
    ExitCode::SUCCESS
}

fn cmd_setup_runtime(args: &[String]) -> ExitCode {
    let force_update = args.iter().any(|a| a == "--update" || a == "--force");
    let (mut cfg, _) = FlowAppConfig::load_default();
    let rt_opt = if cfg.mukutistsh_path.trim().is_empty() {
        None
    } else {
        Some(cfg.mukutistsh_path.as_str())
    };

    if !force_update {
        if let RuntimeStatus::Ready(info) = discover_mukutistsh(rt_opt) {
            println!(
                "MukutistSh is already installed and ready: v{} ({})",
                info.version,
                info.path.display()
            );
            println!("No download required. Pass `--update` to upgrade from crates.io via Cargo.");
            return ExitCode::SUCCESS;
        }
    }

    println!("Installing `mukutistsh` from crates.io via Cargo into user-local runtime...");
    match install_mukutistsh_via_cargo(&default_data_dir(), force_update) {
        Ok(info) => {
            cfg.mukutistsh_path = info.path.to_string_lossy().into_owned();
            cfg.editor_only_mode = false;
            let _ = cfg.save_to_path(&default_config_path());
            println!(
                "Installed MukutistSh v{} at {} (SHA-256: {})",
                info.version,
                info.path.display(),
                info.sha256
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::from(1)
        }
    }
}
