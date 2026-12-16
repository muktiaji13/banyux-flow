use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use flow_compiler::{compile_workflow, CompiledWorkflow};
use flow_core::registry::NodeRegistry;
use flow_core::schema::{redact_secrets_in_text, WorkflowDocument};
use flow_core::types::NodeExecStatus;

use crate::discovery::RuntimeInfo;
use crate::secrets::{inject_secrets_into_doc, FlowSecretStore};
use crate::store::{ExecutionHistoryRecord, NodeRunSummary};

pub const FLOW_EVENT_PREFIX: &str = "__BANYUX_FLOW_EVENT__:";
static RUN_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ExecutionMode {
    Manual,
    Debug {
        breakpoints: BTreeSet<String>,
        start_paused: bool,
    },
    Triggered {
        trigger_type: String,
        payload: serde_json::Value,
    },
    Scheduled {
        schedule_label: String,
    },
}

impl ExecutionMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Debug { .. } => "debug",
            Self::Triggered { .. } => "triggered",
            Self::Scheduled { .. } => "scheduled",
        }
    }

    pub fn trigger_payload_json(&self) -> serde_json::Value {
        match self {
            Self::Manual => serde_json::json!({ "source": "manual" }),
            Self::Debug { .. } => serde_json::json!({ "source": "debug" }),
            Self::Triggered {
                trigger_type,
                payload,
            } => {
                let file_val = payload
                    .get("file")
                    .or_else(|| payload.get("path"))
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                serde_json::json!({
                    "source": "trigger",
                    "trigger_type": trigger_type,
                    "file": file_val,
                    "payload": payload,
                })
            }
            Self::Scheduled { schedule_label } => serde_json::json!({
                "source": "schedule",
                "schedule": schedule_label,
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FlowEvent {
    RunStart {
        workflow_id: String,
        ts_ms: u64,
    },
    NodeStart {
        node_id: String,
        input: serde_json::Value,
        ts_ms: u64,
    },
    NodeLog {
        node_id: String,
        level: String,
        message: String,
        ts_ms: u64,
    },
    NodePaused {
        node_id: String,
        seq: u64,
        input: serde_json::Value,
        vars: serde_json::Value,
        ts_ms: u64,
    },
    NodeDone {
        node_id: String,
        duration_ms: u64,
        output: serde_json::Value,
        vars: serde_json::Value,
        ts_ms: u64,
    },
    NodeSkip {
        node_id: String,
        reason: String,
        ts_ms: u64,
    },
    NodeError {
        node_id: String,
        duration_ms: u64,
        error: String,
        routed_to_error_port: bool,
        ts_ms: u64,
    },
    UiDialog {
        node_id: String,
        title: String,
        body: String,
        ts_ms: u64,
    },
    RunDone {
        workflow_id: String,
        status: String,
        duration_ms: u64,
        vars: serde_json::Value,
        ts_ms: u64,
    },
    StdoutLine(String),
    StderrLine(String),
    ProcessFinished {
        exit_code: Option<i32>,
        cancelled: bool,
        timed_out: bool,
        total_duration_ms: u64,
    },
}

pub type EventWakeCallback = Arc<dyn Fn() + Send + Sync>;

pub struct ActiveRunHandle {
    pub run_id: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub mode: ExecutionMode,
    pub started_at_epoch_ms: u64,
    pub compiled: CompiledWorkflow,
    pub mkti_path: PathBuf,
    pgid: i32,
    rx: Receiver<FlowEvent>,
    cancelled: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    debug_dir: Option<PathBuf>,
    breakpoints: Arc<Mutex<BTreeSet<String>>>,
    secrets: Vec<String>,
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn write_compiled_mkti_artifact(
    compiled: &CompiledWorkflow,
    artifacts_dir: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(artifacts_dir)
        .map_err(|e| format!("Failed to create generated-mkti directory: {e}"))?;
    let safe_id: String = compiled
        .workflow_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    fs::create_dir_all(artifacts_dir).map_err(|e| format!("Failed creating artifacts dir: {e}"))?;
    let _ = fs::set_permissions(artifacts_dir, fs::Permissions::from_mode(0o700));
    let target = artifacts_dir.join(format!("{safe_id}.mkti"));
    let tmp = artifacts_dir.join(format!("{safe_id}.mkti.tmp"));
    fs::write(&tmp, compiled.mkti_source.as_bytes())
        .map_err(|e| format!("Failed to write .mkti artifact: {e}"))?;
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    fs::rename(&tmp, &target).map_err(|e| format!("Failed to finalize .mkti artifact: {e}"))?;
    Ok(target)
}

pub fn verify_mkti_with_runtime(runtime: &RuntimeInfo, mkti_path: &Path) -> Result<(), String> {
    let out = Command::new(&runtime.path)
        .arg("check")
        .arg(mkti_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run `mukutistsh check`: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        Err(format!(
            "MukutistSh pre-flight check failed: {} {}",
            stdout.trim(),
            stderr.trim()
        ))
    }
}

pub fn start_workflow_execution(
    doc: &WorkflowDocument,
    registry: &NodeRegistry,
    runtime: &RuntimeInfo,
    artifacts_dir: &Path,
    mode: ExecutionMode,
    wake_cb: Option<EventWakeCallback>,
) -> Result<ActiveRunHandle, String> {
    let store = FlowSecretStore::open_default();
    start_workflow_execution_with_secrets(
        doc,
        registry,
        runtime,
        artifacts_dir,
        mode,
        wake_cb,
        Some(&store),
    )
}

pub fn start_workflow_execution_with_secrets(
    doc: &WorkflowDocument,
    registry: &NodeRegistry,
    runtime: &RuntimeInfo,
    artifacts_dir: &Path,
    mode: ExecutionMode,
    wake_cb: Option<EventWakeCallback>,
    secret_store: Option<&FlowSecretStore>,
) -> Result<ActiveRunHandle, String> {
    let (runtime_doc, injected_secrets) = match secret_store {
        Some(st) => inject_secrets_into_doc(doc, st),
        None => {
            let s = if doc.settings.redact_secrets {
                doc.secret_values()
            } else {
                Vec::new()
            };
            (doc.clone(), s)
        }
    };
    let doc = &runtime_doc;
    let compiled = compile_workflow(doc, registry)?;
    let mkti_path = write_compiled_mkti_artifact(&compiled, artifacts_dir)?;
    verify_mkti_with_runtime(runtime, &mkti_path)?;

    let seq_num = RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let started_at_epoch_ms = now_epoch_ms();
    let run_id = format!("run_{started_at_epoch_ms}_{seq_num}");

    let session_dir = artifacts_dir.join(".runs").join(&run_id);
    fs::create_dir_all(&session_dir)
        .map_err(|e| format!("Failed to create private run directory: {e}"))?;
    let _ = fs::set_permissions(&session_dir, fs::Permissions::from_mode(0o700));

    let stash_path = session_dir.join("state_stash.json");
    let mut debug_dir_opt: Option<PathBuf> = None;
    let mut initial_bps = BTreeSet::new();

    if let ExecutionMode::Debug {
        ref breakpoints,
        start_paused,
    } = mode
    {
        let dbg_dir = session_dir.join("debug");
        fs::create_dir_all(&dbg_dir)
            .map_err(|e| format!("Failed to create debug directory: {e}"))?;
        let _ = fs::set_permissions(&dbg_dir, fs::Permissions::from_mode(0o700));
        initial_bps = breakpoints.clone();
        let ctrl = serde_json::json!({
            "mode": if start_paused { "step" } else { "run" },
            "breakpoints": initial_bps,
        });
        fs::write(dbg_dir.join("control.json"), ctrl.to_string())
            .map_err(|e| format!("Failed to write debug control file: {e}"))?;
        debug_dir_opt = Some(dbg_dir);
    }

    let timeout_secs = doc.settings.timeout_secs.clamp(1, 86_400);
    let per_block_timeout = doc
        .settings
        .per_node_timeout_secs
        .max(timeout_secs)
        .clamp(1, 86_400);
    let trigger_arg = mode.trigger_payload_json().to_string();

    let mut cmd = Command::new(&runtime.path);
    cmd.arg("run")
        .arg("--quiet")
        .arg("--timeout")
        .arg(per_block_timeout.to_string())
        .arg("--max-output")
        .arg("4194304")
        .arg(&mkti_path)
        .arg("--")
        .arg(&trigger_arg)
        .env("BANYUX_FLOW_MUKUTISTSH_BIN", &runtime.path)
        .env("BANYUX_FLOW_STATE_STASH", &stash_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    if let Some(ref dbg) = debug_dir_opt {
        cmd.env("BANYUX_FLOW_DEBUG_DIR", dbg);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn MukutistSh process: {e}"))?;
    let pgid = child.id() as i32;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let (tx, rx) = mpsc::channel::<FlowEvent>();
    let secrets = if doc.settings.redact_secrets {
        injected_secrets
    } else {
        Vec::new()
    };

    let out_join = stdout_pipe.map(|out| {
        let tx_out = tx.clone();
        let wake_out = wake_cb.clone();
        let secrets_out = secrets.clone();
        thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                let ev = parse_stdout_line(&line, &secrets_out);
                let _ = tx_out.send(ev);
                if let Some(ref cb) = wake_out {
                    cb();
                }
            }
        })
    });

    let err_join = stderr_pipe.map(|err| {
        let tx_err = tx.clone();
        let wake_err = wake_cb.clone();
        let secrets_err = secrets.clone();
        thread::spawn(move || {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                let clean = redact_secrets_in_text(&line, &secrets_err);
                let _ = tx_err.send(FlowEvent::StderrLine(clean));
                if let Some(ref cb) = wake_err {
                    cb();
                }
            }
        })
    });

    let cancelled = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let cancelled_wait = Arc::clone(&cancelled);
    let finished_wait = Arc::clone(&finished);
    let session_cleanup = session_dir.clone();
    let is_debug_mode = matches!(mode, ExecutionMode::Debug { .. });

    thread::spawn(move || {
        let start_inst = Instant::now();
        // Debug sessions allow interactive inspection up to 1 hour unless explicitly stopped
        let wall_limit = if is_debug_mode {
            Duration::from_secs(timeout_secs.max(3600))
        } else {
            Duration::from_secs(timeout_secs)
        };
        let mut timed_out = false;

        let exit_code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => {
                    if !cancelled_wait.load(Ordering::Relaxed) && start_inst.elapsed() >= wall_limit
                    {
                        timed_out = true;
                        terminate_process_group(pgid);
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break None,
            }
        };

        if let Some(h) = out_join {
            let _ = h.join();
        }
        if let Some(h) = err_join {
            let _ = h.join();
        }

        finished_wait.store(true, Ordering::SeqCst);
        let _ = fs::remove_dir_all(&session_cleanup);
        send_finished(
            &tx,
            &wake_cb,
            exit_code,
            cancelled_wait.load(Ordering::Relaxed),
            timed_out,
            start_inst.elapsed().as_millis() as u64,
        );
    });

    Ok(ActiveRunHandle {
        run_id,
        workflow_id: doc.id.clone(),
        workflow_name: doc.name.clone(),
        mode,
        started_at_epoch_ms,
        compiled,
        mkti_path,
        pgid,
        rx,
        cancelled,
        finished,
        debug_dir: debug_dir_opt,
        breakpoints: Arc::new(Mutex::new(initial_bps)),
        secrets,
    })
}

fn send_finished(
    tx: &Sender<FlowEvent>,
    wake_cb: &Option<EventWakeCallback>,
    exit_code: Option<i32>,
    cancelled: bool,
    timed_out: bool,
    total_duration_ms: u64,
) {
    let _ = tx.send(FlowEvent::ProcessFinished {
        exit_code,
        cancelled,
        timed_out,
        total_duration_ms,
    });
    if let Some(ref cb) = wake_cb {
        cb();
    }
}

fn terminate_process_group(pgid: i32) {
    if pgid <= 1 {
        return;
    }
    // SAFETY: Sending SIGTERM/SIGKILL to negative pgid created via setpgid(0, 0)
    // terminates only the spawned MukutistSh run process group.
    unsafe {
        let _ = libc::kill(-pgid, libc::SIGTERM);
    }
    thread::sleep(Duration::from_millis(200));
    unsafe {
        if libc::kill(-pgid, 0) == 0 {
            let _ = libc::kill(-pgid, libc::SIGKILL);
        }
    }
}

fn parse_stdout_line(line: &str, secrets: &[String]) -> FlowEvent {
    if let Some(idx) = line.find(FLOW_EVENT_PREFIX) {
        let json_part = &line[idx + FLOW_EVENT_PREFIX.len()..];
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_part) {
            let ts_ms = val
                .get("ts_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or_else(now_epoch_ms);
            let ev_kind = val.get("event").and_then(|v| v.as_str()).unwrap_or("");
            match ev_kind {
                "run_start" => {
                    return FlowEvent::RunStart {
                        workflow_id: str_field(&val, "workflow_id"),
                        ts_ms,
                    };
                }
                "node_start" => {
                    return FlowEvent::NodeStart {
                        node_id: str_field(&val, "node_id"),
                        input: val.get("input").cloned().unwrap_or(serde_json::Value::Null),
                        ts_ms,
                    };
                }
                "node_log" => {
                    return FlowEvent::NodeLog {
                        node_id: str_field(&val, "node_id"),
                        level: str_field(&val, "level"),
                        message: redact_secrets_in_text(&str_field(&val, "message"), secrets),
                        ts_ms,
                    };
                }
                "node_paused" => {
                    return FlowEvent::NodePaused {
                        node_id: str_field(&val, "node_id"),
                        seq: val.get("seq").and_then(|v| v.as_u64()).unwrap_or(1),
                        input: val.get("input").cloned().unwrap_or(serde_json::Value::Null),
                        vars: val.get("vars").cloned().unwrap_or(serde_json::Value::Null),
                        ts_ms,
                    };
                }
                "node_done" => {
                    return FlowEvent::NodeDone {
                        node_id: str_field(&val, "node_id"),
                        duration_ms: val.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                        output: val
                            .get("output")
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                        vars: val.get("vars").cloned().unwrap_or(serde_json::Value::Null),
                        ts_ms,
                    };
                }
                "node_skip" => {
                    return FlowEvent::NodeSkip {
                        node_id: str_field(&val, "node_id"),
                        reason: str_field(&val, "reason"),
                        ts_ms,
                    };
                }
                "node_error" => {
                    return FlowEvent::NodeError {
                        node_id: str_field(&val, "node_id"),
                        duration_ms: val.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                        error: redact_secrets_in_text(&str_field(&val, "error"), secrets),
                        routed_to_error_port: val
                            .get("routed_to_error_port")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        ts_ms,
                    };
                }
                "ui_dialog" => {
                    return FlowEvent::UiDialog {
                        node_id: str_field(&val, "node_id"),
                        title: str_field(&val, "title"),
                        body: redact_secrets_in_text(&str_field(&val, "body"), secrets),
                        ts_ms,
                    };
                }
                "run_done" => {
                    return FlowEvent::RunDone {
                        workflow_id: str_field(&val, "workflow_id"),
                        status: str_field(&val, "status"),
                        duration_ms: val.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                        vars: val.get("vars").cloned().unwrap_or(serde_json::Value::Null),
                        ts_ms,
                    };
                }
                _ => {}
            }
        }
    }
    FlowEvent::StdoutLine(redact_secrets_in_text(line, secrets))
}

fn str_field(val: &serde_json::Value, key: &str) -> String {
    val.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

impl ActiveRunHandle {
    pub fn try_recv_events(&self) -> Vec<FlowEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<FlowEvent> {
        self.rx.recv_timeout(timeout).ok()
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    pub fn secrets(&self) -> &[String] {
        &self.secrets
    }

    pub fn cancel(&self) {
        if !self.finished.load(Ordering::SeqCst) {
            self.cancelled.store(true, Ordering::SeqCst);
            let pgid = self.pgid;
            thread::spawn(move || {
                terminate_process_group(pgid);
            });
        }
    }

    pub fn update_breakpoints(
        &self,
        new_bps: BTreeSet<String>,
        mode_str: &str,
    ) -> Result<(), String> {
        let Some(ref dbg_dir) = self.debug_dir else {
            return Err("Current run was not started in Debug mode".into());
        };
        if let Ok(mut guard) = self.breakpoints.lock() {
            *guard = new_bps.clone();
        }
        let ctrl = serde_json::json!({
            "mode": mode_str,
            "breakpoints": new_bps,
        });
        let tmp = dbg_dir.join("control.json.tmp");
        let dst = dbg_dir.join("control.json");
        fs::write(&tmp, ctrl.to_string()).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &dst).map_err(|e| e.to_string())
    }

    pub fn debug_request_pause(&self) -> Result<(), String> {
        let bps = self
            .breakpoints
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        self.update_breakpoints(bps, "step")
    }

    pub fn debug_resume(&self, paused_seq: u64) -> Result<(), String> {
        self.write_resume_action(paused_seq, "resume")
    }

    pub fn debug_step_next(&self, paused_seq: u64) -> Result<(), String> {
        self.write_resume_action(paused_seq, "step")
    }

    pub fn debug_stop(&self, paused_seq: u64) -> Result<(), String> {
        let _ = self.write_resume_action(paused_seq, "stop");
        self.cancel();
        Ok(())
    }

    fn write_resume_action(&self, seq: u64, action: &str) -> Result<(), String> {
        let Some(ref dbg_dir) = self.debug_dir else {
            return Err("Run is not in Debug mode".into());
        };
        let payload = serde_json::json!({ "action": action });
        let tmp = dbg_dir.join(format!("resume_{seq}.json.tmp"));
        let dst = dbg_dir.join(format!("resume_{seq}.json"));
        fs::write(&tmp, payload.to_string()).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &dst).map_err(|e| e.to_string())
    }
}

/// Runs a workflow synchronously on the calling worker thread (never call on GTK main thread!)
/// and aggregates all telemetry events into an `ExecutionHistoryRecord`.
pub fn run_workflow_blocking(
    doc: &WorkflowDocument,
    registry: &NodeRegistry,
    runtime: &RuntimeInfo,
    artifacts_dir: &Path,
    mode: ExecutionMode,
) -> Result<ExecutionHistoryRecord, String> {
    let store = FlowSecretStore::open_default();
    run_workflow_blocking_with_secrets(doc, registry, runtime, artifacts_dir, mode, Some(&store))
}

pub fn run_workflow_blocking_with_secrets(
    doc: &WorkflowDocument,
    registry: &NodeRegistry,
    runtime: &RuntimeInfo,
    artifacts_dir: &Path,
    mode: ExecutionMode,
    secret_store: Option<&FlowSecretStore>,
) -> Result<ExecutionHistoryRecord, String> {
    let handle = start_workflow_execution_with_secrets(
        doc,
        registry,
        runtime,
        artifacts_dir,
        mode,
        None,
        secret_store,
    )?;
    collect_run_to_completion(doc, handle)
}

pub fn collect_run_to_completion(
    doc: &WorkflowDocument,
    handle: ActiveRunHandle,
) -> Result<ExecutionHistoryRecord, String> {
    let mut tracker = LiveRunAggregator::new(
        &handle.run_id,
        doc,
        handle.mode.label(),
        handle.started_at_epoch_ms,
    );

    loop {
        if let Some(ev) = handle.recv_timeout(Duration::from_millis(100)) {
            let done = matches!(ev, FlowEvent::ProcessFinished { .. });
            tracker.apply_event(&ev);
            if done {
                break;
            }
        } else if handle.is_finished() {
            for ev in handle.try_recv_events() {
                tracker.apply_event(&ev);
            }
            break;
        }
    }

    Ok(tracker.into_record())
}

pub struct LiveRunAggregator {
    record: ExecutionHistoryRecord,
    last_vars: serde_json::Value,
    paused_node: Option<(String, u64)>,
    max_logs: usize,
}

impl LiveRunAggregator {
    pub fn new(
        run_id: &str,
        doc: &WorkflowDocument,
        mode_label: &str,
        started_at_epoch_ms: u64,
    ) -> Self {
        let mut node_summaries = BTreeMap::new();
        for n in &doc.nodes {
            node_summaries.insert(
                n.id.clone(),
                NodeRunSummary {
                    node_id: n.id.clone(),
                    status: NodeExecStatus::Ready,
                    duration_ms: 0,
                    input_json: String::new(),
                    output_json: String::new(),
                    error: None,
                },
            );
        }
        Self {
            record: ExecutionHistoryRecord {
                run_id: run_id.to_string(),
                workflow_id: doc.id.clone(),
                workflow_name: doc.name.clone(),
                mode: mode_label.to_string(),
                status: "running".to_string(),
                started_at_epoch_ms,
                duration_ms: 0,
                node_summaries,
                logs: Vec::new(),
                error_summary: None,
            },
            last_vars: serde_json::json!({}),
            paused_node: None,
            max_logs: 2_000,
        }
    }

    pub fn set_max_logs(&mut self, cap: usize) {
        self.max_logs = cap.clamp(100, 20_000);
    }

    pub fn push_log(&mut self, msg: String) {
        if self.record.logs.len() >= self.max_logs {
            let drain_count = self.max_logs / 10;
            self.record.logs.drain(0..drain_count.max(1));
        }
        self.record.logs.push(msg);
    }

    pub fn apply_event(&mut self, ev: &FlowEvent) {
        match ev {
            FlowEvent::RunStart { workflow_id, .. } => {
                self.push_log(format!(
                    "[RUN] Started workflow `{workflow_id}` via MukutistSh"
                ));
            }
            FlowEvent::NodeStart { node_id, input, .. } => {
                self.paused_node = None;
                if let Some(s) = self.record.node_summaries.get_mut(node_id) {
                    s.status = NodeExecStatus::Running;
                    s.input_json = serde_json::to_string_pretty(input).unwrap_or_default();
                }
                self.push_log(format!("[NODE:{node_id}] Running"));
            }
            FlowEvent::NodePaused {
                node_id,
                seq,
                input,
                vars,
                ..
            } => {
                self.paused_node = Some((node_id.clone(), *seq));
                self.last_vars = vars.clone();
                if let Some(s) = self.record.node_summaries.get_mut(node_id) {
                    s.status = NodeExecStatus::Paused;
                    s.input_json = serde_json::to_string_pretty(input).unwrap_or_default();
                }
                self.push_log(format!(
                    "[DEBUG:{node_id}] Paused at breakpoint/step (#{seq})"
                ));
            }
            FlowEvent::NodeLog {
                node_id,
                level,
                message,
                ..
            } => {
                self.push_log(format!(
                    "[{}][{node_id}] {message}",
                    level.to_ascii_uppercase()
                ));
            }
            FlowEvent::NodeDone {
                node_id,
                duration_ms,
                output,
                vars,
                ..
            } => {
                self.paused_node = None;
                self.last_vars = vars.clone();
                if let Some(s) = self.record.node_summaries.get_mut(node_id) {
                    s.status = NodeExecStatus::Success;
                    s.duration_ms = *duration_ms;
                    s.output_json = serde_json::to_string_pretty(output).unwrap_or_default();
                }
                self.push_log(format!("[NODE:{node_id}] Success ({duration_ms} ms)"));
            }
            FlowEvent::NodeSkip {
                node_id, reason, ..
            } => {
                if let Some(s) = self.record.node_summaries.get_mut(node_id) {
                    s.status = NodeExecStatus::Skipped;
                }
                self.push_log(format!("[NODE:{node_id}] Skipped ({reason})"));
            }
            FlowEvent::NodeError {
                node_id,
                duration_ms,
                error,
                routed_to_error_port,
                ..
            } => {
                if let Some(s) = self.record.node_summaries.get_mut(node_id) {
                    s.status = NodeExecStatus::Failed;
                    s.duration_ms = *duration_ms;
                    s.error = Some(error.clone());
                }
                if *routed_to_error_port {
                    self.push_log(format!(
                        "[WARN:{node_id}] Handled error routed to error port: {error}"
                    ));
                } else {
                    self.record.error_summary = Some(format!("Node `{node_id}` failed: {error}"));
                    self.push_log(format!("[ERROR:{node_id}] {error}"));
                }
            }
            FlowEvent::UiDialog {
                node_id,
                title,
                body,
                ..
            } => {
                self.push_log(format!("[DIALOG:{node_id}] {title}: {body}"));
            }
            FlowEvent::RunDone {
                status,
                duration_ms,
                vars,
                ..
            } => {
                self.record.status = status.clone();
                self.record.duration_ms = *duration_ms;
                self.last_vars = vars.clone();
                self.push_log(format!(
                    "[RUN] Completed with status `{status}` in {duration_ms} ms"
                ));
            }
            FlowEvent::StdoutLine(line) => {
                if !line.trim().is_empty() {
                    self.push_log(format!("[STDOUT] {line}"));
                }
            }
            FlowEvent::StderrLine(line) => {
                if !line.trim().is_empty() {
                    self.push_log(format!("[STDERR] {line}"));
                }
            }
            FlowEvent::ProcessFinished {
                exit_code,
                cancelled,
                timed_out,
                total_duration_ms,
            } => {
                if self.record.duration_ms == 0 {
                    self.record.duration_ms = *total_duration_ms;
                }
                if *cancelled {
                    self.record.status = "cancelled".to_string();
                    for s in self.record.node_summaries.values_mut() {
                        if matches!(
                            s.status,
                            NodeExecStatus::Ready
                                | NodeExecStatus::Running
                                | NodeExecStatus::Paused
                        ) {
                            s.status = NodeExecStatus::Cancelled;
                        }
                    }
                    self.push_log("[RUN] Execution cancelled by user".to_string());
                } else if *timed_out {
                    self.record.status = "timed_out".to_string();
                    self.record.error_summary = Some("Execution exceeded workflow timeout".into());
                    for s in self.record.node_summaries.values_mut() {
                        if matches!(
                            s.status,
                            NodeExecStatus::Ready
                                | NodeExecStatus::Running
                                | NodeExecStatus::Paused
                        ) {
                            s.status = NodeExecStatus::Cancelled;
                        }
                    }
                    self.push_log("[ERROR] Execution timed out and was terminated".to_string());
                } else if exit_code.unwrap_or(1) != 0 && self.record.status == "running" {
                    self.record.status = "failed".to_string();
                    if self.record.error_summary.is_none() {
                        self.record.error_summary =
                            Some(format!("MukutistSh exited with code {exit_code:?}"));
                    }
                    for s in self.record.node_summaries.values_mut() {
                        if s.status == NodeExecStatus::Running {
                            s.status = NodeExecStatus::Failed;
                        } else if s.status == NodeExecStatus::Ready {
                            s.status = NodeExecStatus::Skipped;
                        }
                    }
                } else if self.record.status == "running" {
                    self.record.status = "success".to_string();
                }
            }
        }
    }

    pub fn record(&self) -> &ExecutionHistoryRecord {
        &self.record
    }

    pub fn last_vars(&self) -> &serde_json::Value {
        &self.last_vars
    }

    pub fn paused_node(&self) -> Option<&(String, u64)> {
        self.paused_node.as_ref()
    }

    pub fn into_record(self) -> ExecutionHistoryRecord {
        self.record
    }
}
