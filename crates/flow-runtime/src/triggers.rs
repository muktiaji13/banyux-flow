use std::collections::{BTreeMap, HashMap};
use std::ffi::CString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use flow_core::registry::NodeRegistry;
use flow_core::schema::{
    extract_vars_ref, missing_required_secrets, redact_secrets_in_text, WorkflowDocument,
};

use crate::discovery::RuntimeInfo;
use crate::runner::{run_workflow_blocking_with_secrets, ExecutionMode};
use crate::secrets::{hash_token, inject_secrets_into_doc, FlowSecretStore, TelegramOffsetStore};
use crate::store::ExecutionHistoryRecord;

const MAX_WATCHED_DIRS_PER_TRIGGER: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TelegramListenStatus {
    pub enabled: bool,
    pub active_pollers: usize,
    pub missing_token_workflows: Vec<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TriggerFireEvent {
    pub workflow_id: String,
    pub workflow_name: String,
    pub trigger_node_id: String,
    pub trigger_type: String,
    pub payload: serde_json::Value,
    pub secret_values: Vec<String>,
    pub run_result: Option<Result<ExecutionHistoryRecord, String>>,
}

pub type TriggerEventCallback = Arc<dyn Fn(TriggerFireEvent) + Send + Sync>;

#[derive(Clone)]
struct RegisteredFileWatch {
    workflow: WorkflowDocument,
    node_id: String,
    type_id: String,
    base_dir: PathBuf,
    target_filename: Option<String>,
    pattern_ext: String,
    mask: u32,
    recursive: bool,
}

#[derive(Clone)]
struct RegisteredTimer {
    workflow: WorkflowDocument,
    node_id: String,
    type_id: String,
    interval: Duration,
    next_fire: Instant,
    daily_hhmm: Option<(u8, u8)>,
    last_fired_ymd: Option<(i32, i32)>,
    repeat: bool,
    fired_count: u64,
}

pub struct TriggerManager {
    stop_flag: Arc<AtomicBool>,
    wake_efd: i32,
    state: Arc<(Mutex<Vec<WorkflowDocument>>, Condvar)>,
    config_epoch: Arc<AtomicUsize>,
    telegram_enabled: Arc<AtomicBool>,
    telegram_status: Arc<Mutex<TelegramListenStatus>>,
    active_poll_pid: Arc<AtomicU32>,
    intentional_restart: Arc<AtomicBool>,
    fs_thread: Option<JoinHandle<()>>,
    timer_thread: Option<JoinHandle<()>>,
    telegram_thread: Option<JoinHandle<()>>,
}

impl TriggerManager {
    pub fn start(
        registry: NodeRegistry,
        runtime: Option<RuntimeInfo>,
        artifacts_dir: PathBuf,
        max_concurrent_runs: usize,
        callback: TriggerEventCallback,
    ) -> Result<Self, String> {
        Self::start_with_stores(
            registry,
            runtime,
            artifacts_dir,
            max_concurrent_runs,
            FlowSecretStore::default_path(),
            TelegramOffsetStore::default_path(),
            callback,
        )
    }

    pub fn start_with_stores(
        registry: NodeRegistry,
        runtime: Option<RuntimeInfo>,
        artifacts_dir: PathBuf,
        max_concurrent_runs: usize,
        secret_store_path: PathBuf,
        offset_store_path: PathBuf,
        callback: TriggerEventCallback,
    ) -> Result<Self, String> {
        // SAFETY: eventfd creates a kernel notification descriptor with CLOEXEC & NONBLOCK.
        let wake_efd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if wake_efd < 0 {
            return Err("Failed to create eventfd for TriggerManager".into());
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let state = Arc::new((Mutex::new(Vec::<WorkflowDocument>::new()), Condvar::new()));
        let config_epoch = Arc::new(AtomicUsize::new(0));
        let active_runs = Arc::new(AtomicUsize::new(0));
        let concurrency_cap = max_concurrent_runs.clamp(1, 8);
        let telegram_enabled = Arc::new(AtomicBool::new(false));
        let telegram_status = Arc::new(Mutex::new(TelegramListenStatus::default()));
        let active_poll_pid = Arc::new(AtomicU32::new(0));
        let intentional_restart = Arc::new(AtomicBool::new(false));
        let secret_store = FlowSecretStore::open_at(&secret_store_path);
        let offset_store = TelegramOffsetStore::open_at(&offset_store_path);

        let fs_stop = Arc::clone(&stop_flag);
        let fs_state = Arc::clone(&state);
        let fs_epoch = Arc::clone(&config_epoch);
        let fs_reg = registry.clone();
        let fs_rt = runtime.clone();
        let fs_art = artifacts_dir.clone();
        let fs_cb = Arc::clone(&callback);
        let fs_active = Arc::clone(&active_runs);
        let fs_sec = secret_store.clone();

        let fs_thread = thread::spawn(move || {
            inotify_worker_loop(
                wake_efd,
                fs_stop,
                fs_state,
                fs_epoch,
                fs_reg,
                fs_rt,
                fs_art,
                concurrency_cap,
                fs_active,
                fs_sec,
                fs_cb,
            );
        });

        let tm_stop = Arc::clone(&stop_flag);
        let tm_state = Arc::clone(&state);
        let tm_epoch = Arc::clone(&config_epoch);
        let tm_reg = registry.clone();
        let tm_rt = runtime.clone();
        let tm_art = artifacts_dir.clone();
        let tm_cb = Arc::clone(&callback);
        let tm_active = Arc::clone(&active_runs);
        let tm_sec = secret_store.clone();

        let timer_thread = thread::spawn(move || {
            timer_worker_loop(
                tm_stop,
                tm_state,
                tm_epoch,
                tm_reg,
                tm_rt,
                tm_art,
                concurrency_cap,
                tm_active,
                tm_sec,
                tm_cb,
            );
        });

        let tg_stop = Arc::clone(&stop_flag);
        let tg_state = Arc::clone(&state);
        let tg_epoch = Arc::clone(&config_epoch);
        let tg_enabled = Arc::clone(&telegram_enabled);
        let tg_status = Arc::clone(&telegram_status);
        let tg_pid = Arc::clone(&active_poll_pid);
        let tg_restart = Arc::clone(&intentional_restart);
        let telegram_thread = thread::spawn(move || {
            telegram_worker_loop(
                tg_stop,
                tg_enabled,
                tg_state,
                tg_epoch,
                tg_status,
                tg_pid,
                tg_restart,
                registry,
                runtime,
                artifacts_dir,
                concurrency_cap,
                active_runs,
                secret_store,
                offset_store,
                callback,
            );
        });

        Ok(Self {
            stop_flag,
            wake_efd,
            state,
            config_epoch,
            telegram_enabled,
            telegram_status,
            active_poll_pid,
            intentional_restart,
            fs_thread: Some(fs_thread),
            timer_thread: Some(timer_thread),
            telegram_thread: Some(telegram_thread),
        })
    }

    pub fn set_telegram_enabled(&self, enabled: bool) {
        let prev = self.telegram_enabled.swap(enabled, Ordering::SeqCst);
        if prev != enabled {
            if !enabled {
                self.intentional_restart.store(true, Ordering::SeqCst);
                kill_poll_pid(&self.active_poll_pid);
            }
            if let Ok(mut st) = self.telegram_status.lock() {
                st.enabled = enabled;
                if !enabled {
                    st.active_pollers = 0;
                    st.last_error = None;
                }
            }
            self.config_epoch.fetch_add(1, Ordering::SeqCst);
            let (_lock, cvar) = &*self.state;
            cvar.notify_all();
        }
    }

    pub fn telegram_status(&self) -> TelegramListenStatus {
        self.telegram_status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Replaces the active enabled workflows set atomically without duplicate registration.
    pub fn sync_workflows(&self, workflows: &[WorkflowDocument]) {
        let mut dedup: HashMap<String, WorkflowDocument> = HashMap::new();
        for wf in workflows {
            if wf.enabled {
                dedup.insert(wf.id.clone(), wf.clone());
            }
        }
        let next_list: Vec<WorkflowDocument> = dedup.into_values().collect();
        let (lock, cvar) = &*self.state;
        if let Ok(mut guard) = lock.lock() {
            *guard = next_list;
            self.config_epoch.fetch_add(1, Ordering::SeqCst);
            cvar.notify_all();
        }
        if self.telegram_enabled.load(Ordering::SeqCst) {
            self.intentional_restart.store(true, Ordering::SeqCst);
            kill_poll_pid(&self.active_poll_pid);
        }
        signal_eventfd(self.wake_efd);
    }

    pub fn shutdown(&mut self) {
        if !self.stop_flag.swap(true, Ordering::SeqCst) {
            self.intentional_restart.store(true, Ordering::SeqCst);
            kill_poll_pid(&self.active_poll_pid);
            let (_lock, cvar) = &*self.state;
            cvar.notify_all();
            signal_eventfd(self.wake_efd);
        }
        if let Some(h) = self.fs_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.timer_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.telegram_thread.take() {
            let _ = h.join();
        }
        if self.wake_efd >= 0 {
            // SAFETY: wake_efd is owned by TriggerManager and closed after worker threads join.
            unsafe {
                let _ = libc::close(self.wake_efd);
            }
            self.wake_efd = -1;
        }
    }
}

impl Drop for TriggerManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn signal_eventfd(efd: i32) {
    if efd < 0 {
        return;
    }
    let one: u64 = 1;
    // SAFETY: Writing an 8-byte u64 wakes any poll() waiting on eventfd.
    unsafe {
        let _ = libc::write(
            efd,
            (&one as *const u64).cast::<libc::c_void>(),
            std::mem::size_of::<u64>(),
        );
    }
}

fn drain_eventfd(efd: i32) {
    let mut val: u64 = 0;
    unsafe {
        while libc::read(
            efd,
            (&mut val as *mut u64).cast::<libc::c_void>(),
            std::mem::size_of::<u64>(),
        ) > 0
        {}
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_triggered_run(
    workflow: WorkflowDocument,
    trigger_node_id: String,
    trigger_type: String,
    payload: serde_json::Value,
    registry: NodeRegistry,
    runtime: Option<RuntimeInfo>,
    artifacts_dir: PathBuf,
    concurrency_cap: usize,
    active_runs: Arc<AtomicUsize>,
    secret_store: FlowSecretStore,
    callback: TriggerEventCallback,
) {
    loop {
        let current = active_runs.load(Ordering::SeqCst);
        if current >= concurrency_cap {
            return;
        }
        if active_runs
            .compare_exchange_weak(current, current + 1, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            break;
        }
    }
    spawn_with_acquired_slot(
        workflow,
        trigger_node_id,
        trigger_type,
        payload,
        registry,
        runtime,
        artifacts_dir,
        active_runs,
        secret_store,
        callback,
    );
}

#[allow(clippy::too_many_arguments)]
fn dispatch_telegram_queued(
    workflow: WorkflowDocument,
    trigger_node_id: String,
    trigger_type: String,
    payload: serde_json::Value,
    registry: NodeRegistry,
    runtime: Option<RuntimeInfo>,
    artifacts_dir: PathBuf,
    concurrency_cap: usize,
    active_runs: Arc<AtomicUsize>,
    stop_flag: &Arc<AtomicBool>,
    secret_store: FlowSecretStore,
    callback: TriggerEventCallback,
) -> bool {
    loop {
        if stop_flag.load(Ordering::SeqCst) {
            return false;
        }
        let current = active_runs.load(Ordering::SeqCst);
        if current < concurrency_cap {
            if active_runs
                .compare_exchange_weak(current, current + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                break;
            }
            continue;
        }
        thread::sleep(Duration::from_millis(20));
    }
    spawn_with_acquired_slot(
        workflow,
        trigger_node_id,
        trigger_type,
        payload,
        registry,
        runtime,
        artifacts_dir,
        active_runs,
        secret_store,
        callback,
    );
    true
}

#[allow(clippy::too_many_arguments)]
fn spawn_with_acquired_slot(
    workflow: WorkflowDocument,
    trigger_node_id: String,
    trigger_type: String,
    payload: serde_json::Value,
    registry: NodeRegistry,
    runtime: Option<RuntimeInfo>,
    artifacts_dir: PathBuf,
    active_runs: Arc<AtomicUsize>,
    secret_store: FlowSecretStore,
    callback: TriggerEventCallback,
) {
    thread::spawn(move || {
        let (_rt_doc, secret_values) = inject_secrets_into_doc(&workflow, &secret_store);
        let run_result = runtime.as_ref().map(|rt| {
            run_workflow_blocking_with_secrets(
                &workflow,
                &registry,
                rt,
                &artifacts_dir,
                ExecutionMode::Triggered {
                    trigger_type: trigger_type.clone(),
                    payload: payload.clone(),
                },
                Some(&secret_store),
            )
        });
        active_runs.fetch_sub(1, Ordering::SeqCst);
        callback(TriggerFireEvent {
            workflow_id: workflow.id,
            workflow_name: workflow.name,
            trigger_node_id,
            trigger_type,
            payload,
            secret_values,
            run_result,
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn inotify_worker_loop(
    wake_efd: i32,
    stop_flag: Arc<AtomicBool>,
    state: Arc<(Mutex<Vec<WorkflowDocument>>, Condvar)>,
    config_epoch: Arc<AtomicUsize>,
    registry: NodeRegistry,
    runtime: Option<RuntimeInfo>,
    artifacts_dir: PathBuf,
    concurrency_cap: usize,
    active_runs: Arc<AtomicUsize>,
    secret_store: FlowSecretStore,
    callback: TriggerEventCallback,
) {
    // SAFETY: Creates non-blocking inotify descriptor for zero-polling kernel fs notifications.
    let mut inotify_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if inotify_fd < 0 {
        return;
    }

    let mut applied_epoch = usize::MAX;
    let mut wd_map: HashMap<i32, Vec<(PathBuf, RegisteredFileWatch)>> = HashMap::new();
    let mut buf = [0u8; 8192];

    while !stop_flag.load(Ordering::SeqCst) {
        let cur_epoch = config_epoch.load(Ordering::SeqCst);
        if cur_epoch != applied_epoch {
            applied_epoch = cur_epoch;
            unsafe {
                let _ = libc::close(inotify_fd);
                inotify_fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            }
            if inotify_fd < 0 {
                break;
            }
            wd_map.clear();
            let snapshot = state.0.lock().map(|g| g.clone()).unwrap_or_default();
            register_all_inotify_watches(inotify_fd, &snapshot, &mut wd_map);
        }

        let mut pfds = [
            libc::pollfd {
                fd: wake_efd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: inotify_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];

        // Block cleanly in kernel poll() with zero CPU spin until eventfd or inotify fires!
        let rc = unsafe { libc::poll(pfds.as_mut_ptr(), 2, -1) };
        if rc <= 0 {
            continue;
        }
        if pfds[0].revents & libc::POLLIN != 0 {
            drain_eventfd(wake_efd);
        }
        if stop_flag.load(Ordering::SeqCst) {
            break;
        }
        if pfds[1].revents & libc::POLLIN != 0 {
            loop {
                let n = unsafe {
                    libc::read(
                        inotify_fd,
                        buf.as_mut_ptr().cast::<libc::c_void>(),
                        buf.len(),
                    )
                };
                if n <= 0 {
                    break;
                }
                let total = n as usize;
                let mut offset = 0usize;
                let hdr_size = std::mem::size_of::<libc::inotify_event>();
                while offset + hdr_size <= total {
                    // SAFETY: Buffer contains kernel-formatted inotify_event structs.
                    let ev_hdr = unsafe {
                        std::ptr::read_unaligned(
                            buf.as_ptr().add(offset).cast::<libc::inotify_event>(),
                        )
                    };
                    let name_len = ev_hdr.len as usize;
                    let name_start = offset + hdr_size;
                    let name_end = (name_start + name_len).min(total);
                    let file_name = if name_len > 0 && name_start < name_end {
                        let slice = &buf[name_start..name_end];
                        let nul_pos = slice.iter().position(|b| *b == 0).unwrap_or(slice.len());
                        String::from_utf8_lossy(&slice[..nul_pos]).into_owned()
                    } else {
                        String::new()
                    };
                    offset += hdr_size + name_len;

                    if file_name.is_empty() || file_name.ends_with(".tmp") {
                        continue;
                    }

                    if let Some(bindings) = wd_map.get(&ev_hdr.wd) {
                        for (watched_dir, reg_watch) in bindings {
                            if ev_hdr.mask & reg_watch.mask == 0 {
                                continue;
                            }
                            if let Some(ref exact_name) = reg_watch.target_filename {
                                if exact_name != &file_name {
                                    continue;
                                }
                            }
                            if !matches_simple_pattern(&file_name, &reg_watch.pattern_ext) {
                                continue;
                            }
                            let full_path = watched_dir.join(&file_name);
                            let payload = serde_json::json!({
                                "path": full_path.to_string_lossy(),
                                "filename": file_name,
                                "mask": ev_hdr.mask,
                            });
                            dispatch_triggered_run(
                                reg_watch.workflow.clone(),
                                reg_watch.node_id.clone(),
                                reg_watch.type_id.clone(),
                                payload,
                                registry.clone(),
                                runtime.clone(),
                                artifacts_dir.clone(),
                                concurrency_cap,
                                Arc::clone(&active_runs),
                                secret_store.clone(),
                                Arc::clone(&callback),
                            );
                        }
                    }
                }
            }
        }
    }

    if inotify_fd >= 0 {
        unsafe {
            let _ = libc::close(inotify_fd);
        }
    }
}

fn register_all_inotify_watches(
    inotify_fd: i32,
    workflows: &[WorkflowDocument],
    wd_map: &mut HashMap<i32, Vec<(PathBuf, RegisteredFileWatch)>>,
) {
    for wf in workflows {
        for node in &wf.nodes {
            let (mask, is_single_file) = match node.type_id.as_str() {
                "trigger.file_created" => (libc::IN_CREATE | libc::IN_MOVED_TO, false),
                "trigger.file_modified" => (libc::IN_CLOSE_WRITE, true),
                "trigger.file_deleted" => (libc::IN_DELETE | libc::IN_MOVED_FROM, false),
                "trigger.directory_watch" => (
                    libc::IN_CREATE | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_DELETE,
                    false,
                ),
                _ => continue,
            };

            let raw_path = node
                .params
                .get("watch_dir")
                .or_else(|| node.params.get("directory"))
                .or_else(|| node.params.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if raw_path.is_empty() {
                continue;
            }
            let expanded = expand_path(raw_path);
            let (base_dir, target_filename) = if is_single_file && expanded.is_file() {
                let fname = expanded
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned());
                let parent = expanded
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| expanded.clone());
                (parent, fname)
            } else {
                (expanded, None)
            };

            if !base_dir.is_dir() {
                continue;
            }

            let pattern_ext = node
                .params
                .get("pattern")
                .and_then(|v| v.as_str())
                .unwrap_or("*")
                .trim()
                .to_string();
            let recursive = node
                .params
                .get("recursive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let reg = RegisteredFileWatch {
                workflow: wf.clone(),
                node_id: node.id.clone(),
                type_id: node.type_id.clone(),
                base_dir: base_dir.clone(),
                target_filename,
                pattern_ext,
                mask,
                recursive,
            };

            let dirs = collect_watch_dirs(&reg.base_dir, reg.recursive);
            for dir in dirs {
                if let Ok(c_path) = CString::new(dir.as_os_str().as_bytes()) {
                    // SAFETY: c_path is a valid NUL-terminated path passed to inotify_add_watch.
                    let wd = unsafe { libc::inotify_add_watch(inotify_fd, c_path.as_ptr(), mask) };
                    if wd >= 0 {
                        wd_map.entry(wd).or_default().push((dir, reg.clone()));
                    }
                }
            }
        }
    }
}

fn collect_watch_dirs(root: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut dirs = vec![root.to_path_buf()];
    if !recursive {
        return dirs;
    }
    let mut idx = 0;
    while idx < dirs.len() && dirs.len() < MAX_WATCHED_DIRS_PER_TRIGGER {
        let cur = dirs[idx].clone();
        idx += 1;
        if let Ok(entries) = fs::read_dir(&cur) {
            for ent in entries.flatten() {
                if dirs.len() >= MAX_WATCHED_DIRS_PER_TRIGGER {
                    break;
                }
                if ent.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
                    dirs.push(ent.path());
                }
            }
        }
    }
    dirs
}

fn matches_simple_pattern(filename: &str, pattern: &str) -> bool {
    if pattern.is_empty() || pattern == "*" || pattern == "*.*" {
        return true;
    }
    for part in pattern.split(',').map(str::trim) {
        if part == "*" {
            return true;
        }
        if let Some(ext) = part.strip_prefix("*.") {
            if filename
                .to_ascii_lowercase()
                .ends_with(&format!(".{}", ext.to_ascii_lowercase()))
            {
                return true;
            }
        } else if filename == part {
            return true;
        }
    }
    false
}

fn expand_path(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

fn parse_daily_hhmm(raw: &str) -> Option<(u8, u8)> {
    let trimmed = raw.trim();
    let (h_str, m_str) = trimmed.split_once(':')?;
    let hh = h_str.parse::<u8>().ok()?;
    let mm = m_str.parse::<u8>().ok()?;
    if hh < 24 && mm < 60 {
        Some((hh, mm))
    } else {
        None
    }
}

fn current_local_ymd_hm() -> Option<((i32, i32), (u8, u8))> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let res = unsafe { libc::localtime_r(&secs, &mut tm) };
    if res.is_null() {
        return None;
    }
    Some((
        (tm.tm_year, tm.tm_yday),
        (tm.tm_hour.clamp(0, 23) as u8, tm.tm_min.clamp(0, 59) as u8),
    ))
}

#[allow(clippy::too_many_arguments)]
fn timer_worker_loop(
    stop_flag: Arc<AtomicBool>,
    state: Arc<(Mutex<Vec<WorkflowDocument>>, Condvar)>,
    config_epoch: Arc<AtomicUsize>,
    registry: NodeRegistry,
    runtime: Option<RuntimeInfo>,
    artifacts_dir: PathBuf,
    concurrency_cap: usize,
    active_runs: Arc<AtomicUsize>,
    secret_store: FlowSecretStore,
    callback: TriggerEventCallback,
) {
    let mut applied_epoch = usize::MAX;
    let mut timers: Vec<RegisteredTimer> = Vec::new();

    while !stop_flag.load(Ordering::SeqCst) {
        let cur_epoch = config_epoch.load(Ordering::SeqCst);
        if cur_epoch != applied_epoch {
            applied_epoch = cur_epoch;
            timers.clear();
            let snapshot = state.0.lock().map(|g| g.clone()).unwrap_or_default();
            let now = Instant::now();
            for wf in snapshot {
                for node in &wf.nodes {
                    match node.type_id.as_str() {
                        "trigger.timer" => {
                            if let Some(secs) = node
                                .params
                                .get("seconds")
                                .or_else(|| node.params.get("interval_secs"))
                                .and_then(|v| v.as_f64())
                                .map(|s| s.max(1.0) as u64)
                            {
                                let repeat = node
                                    .params
                                    .get("repeat")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(true);
                                let interval = Duration::from_secs(secs);
                                timers.push(RegisteredTimer {
                                    workflow: wf.clone(),
                                    node_id: node.id.clone(),
                                    type_id: node.type_id.clone(),
                                    interval,
                                    next_fire: now + interval,
                                    daily_hhmm: None,
                                    last_fired_ymd: None,
                                    repeat,
                                    fired_count: 0,
                                });
                            }
                        }
                        "trigger.schedule" => {
                            let daily = node
                                .params
                                .get("daily_hhmm")
                                .and_then(|v| v.as_str())
                                .and_then(parse_daily_hhmm);
                            if let Some((hh, mm)) = daily {
                                let interval = Duration::from_secs(15);
                                timers.push(RegisteredTimer {
                                    workflow: wf.clone(),
                                    node_id: node.id.clone(),
                                    type_id: node.type_id.clone(),
                                    interval,
                                    next_fire: now + Duration::from_secs(1),
                                    daily_hhmm: Some((hh, mm)),
                                    last_fired_ymd: None,
                                    repeat: true,
                                    fired_count: 0,
                                });
                            } else if let Some(secs) = node
                                .params
                                .get("interval_secs")
                                .and_then(|v| v.as_f64())
                                .map(|s| s.max(1.0) as u64)
                                .or_else(|| {
                                    node.params
                                        .get("interval_minutes")
                                        .and_then(|v| v.as_f64())
                                        .map(|m| (m.max(1.0) * 60.0) as u64)
                                })
                            {
                                let interval = Duration::from_secs(secs);
                                timers.push(RegisteredTimer {
                                    workflow: wf.clone(),
                                    node_id: node.id.clone(),
                                    type_id: node.type_id.clone(),
                                    interval,
                                    next_fire: now + interval,
                                    daily_hhmm: None,
                                    last_fired_ymd: None,
                                    repeat: true,
                                    fired_count: 0,
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        let (lock, cvar) = &*state;
        let Ok(guard) = lock.lock() else {
            break;
        };

        if stop_flag.load(Ordering::SeqCst) {
            break;
        }

        let has_active_timers = timers.iter().any(|t| t.repeat || t.fired_count == 0);
        if !has_active_timers {
            drop(cvar.wait(guard));
            continue;
        }

        let now = Instant::now();
        let mut earliest = now + Duration::from_secs(3600);
        for t in &timers {
            if (t.repeat || t.fired_count == 0) && t.next_fire < earliest {
                earliest = t.next_fire;
            }
        }

        if earliest > now {
            let wait_dur = earliest.duration_since(now);
            drop(cvar.wait_timeout(guard, wait_dur));
            continue;
        }
        drop(guard);

        let fire_now = Instant::now();
        let local_clock = current_local_ymd_hm();
        for t in &mut timers {
            if (!t.repeat && t.fired_count > 0) || fire_now < t.next_fire {
                continue;
            }
            t.next_fire = fire_now + t.interval;

            if let Some((target_hh, target_mm)) = t.daily_hhmm {
                let Some((today_ymd, (cur_h, cur_m))) = local_clock else {
                    continue;
                };
                if t.last_fired_ymd == Some(today_ymd) || (cur_h, cur_m) < (target_hh, target_mm) {
                    continue;
                }
                t.last_fired_ymd = Some(today_ymd);
            }

            t.fired_count += 1;
            let payload = serde_json::json!({
                "interval_secs": t.interval.as_secs(),
                "fired_count": t.fired_count,
            });
            dispatch_triggered_run(
                t.workflow.clone(),
                t.node_id.clone(),
                t.type_id.clone(),
                payload,
                registry.clone(),
                runtime.clone(),
                artifacts_dir.clone(),
                concurrency_cap,
                Arc::clone(&active_runs),
                secret_store.clone(),
                Arc::clone(&callback),
            );
        }
    }
}

fn kill_poll_pid(active_poll_pid: &AtomicU32) {
    let pid = active_poll_pid.swap(0, Ordering::SeqCst);
    if pid > 1 {
        // SAFETY: Only kills the active polling python3 child process spawned by this TriggerManager.
        unsafe {
            let _ = libc::kill(pid as libc::pid_t, libc::SIGKILL);
        }
    }
}

pub fn parse_telegram_command_rs(raw_text: &str) -> (String, String) {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    let mut split = trimmed.splitn(2, char::is_whitespace);
    let head = split.next().unwrap_or("");
    let rest = split.next().unwrap_or("").trim();
    if head.starts_with('/') {
        let base_cmd = head.split('@').next().unwrap_or(head).to_ascii_lowercase();
        (base_cmd, rest.to_string())
    } else {
        (String::new(), trimmed.to_string())
    }
}

pub fn matches_telegram_filter(
    command_filter: &str,
    allowed_chat_ids: &str,
    msg_text: &str,
    chat_id: &str,
) -> bool {
    let cid_trimmed = chat_id.trim();
    let allowed: Vec<&str> = allowed_chat_ids
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !allowed.is_empty() && !allowed.contains(&cid_trimmed) {
        return false;
    }

    let filters: Vec<&str> = command_filter
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if filters.is_empty() {
        return true;
    }

    let (parsed_cmd, _) = parse_telegram_command_rs(msg_text);
    let msg_lower = msg_text.trim().to_ascii_lowercase();
    for f in filters {
        if f.starts_with('/') {
            let norm_f = f.split('@').next().unwrap_or(f).to_ascii_lowercase();
            if parsed_cmd == norm_f {
                return true;
            }
        } else {
            let f_low = f.to_ascii_lowercase();
            if msg_lower.starts_with(&f_low) {
                return true;
            }
        }
    }
    false
}

fn resolve_trigger_bot_token(doc: &WorkflowDocument) -> Option<String> {
    let node = doc
        .nodes
        .iter()
        .find(|n| n.type_id == "trigger.telegram_message")?;
    let raw = node
        .params
        .get("bot_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if let Some(var_name) = extract_vars_ref(raw) {
        doc.variables
            .get(&var_name)
            .and_then(|v| v.value.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else if !raw.is_empty() {
        Some(raw.to_string())
    } else {
        doc.variables
            .get("telegram_bot_token")
            .and_then(|v| v.value.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Clone)]
struct TelegramBinding {
    workflow: WorkflowDocument,
    node_id: String,
    command_filter: String,
    allowed_chat_ids: String,
}

const TG_POLLER_PY: &str = r#"import json, re, sys, urllib.error, urllib.parse, urllib.request
def _mask(t):
    return re.sub(r'/bot(\d+:[A-Za-z0-9_-]+)', '/bot[REDACTED]', str(t))
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    try:
        req_obj = json.loads(line)
        tok = req_obj["token"]
        base = req_obj["api_base"].rstrip("/")
        q = {"timeout": int(req_obj.get("timeout", 20))}
        if req_obj.get("offset") is not None:
            q["offset"] = int(req_obj["offset"])
        if req_obj.get("limit") is not None:
            q["limit"] = int(req_obj["limit"])
        url = f"{base}/bot{tok}/getUpdates?" + urllib.parse.urlencode(q)
        req = urllib.request.Request(url, headers={"User-Agent": "BANYUX-Flow/0.1.3"})
        to = max(5.0, float(q["timeout"]) + 8.0)
        with urllib.request.urlopen(req, timeout=to) as resp:
            raw = resp.read(2 * 1024 * 1024).decode("utf-8", errors="replace")
        parsed = json.loads(raw)
        sys.stdout.write(json.dumps(parsed) + "\n")
    except urllib.error.HTTPError as e:
        body = ""
        try:
            body = e.read(16384).decode("utf-8", errors="replace")
        except Exception:
            pass
        sys.stdout.write(json.dumps({"ok": False, "error": _mask(f"HTTP {e.code}: {body or e.reason}")}) + "\n")
    except Exception as e:
        sys.stdout.write(json.dumps({"ok": False, "error": _mask(str(e))}) + "\n")
    sys.stdout.flush()
"#;

struct PollerChild {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
}

impl PollerChild {
    fn spawn(pid_slot: &AtomicU32) -> Result<Self, String> {
        let mut child = Command::new("python3")
            .arg("-u")
            .arg("-c")
            .arg(TG_POLLER_PY)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed starting python3 Telegram poller: {e}"))?;
        pid_slot.store(child.id(), Ordering::SeqCst);
        let stdin = child.stdin.take().ok_or("No python3 stdin pipe")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("No python3 stdout pipe")?);
        Ok(Self {
            child,
            stdin,
            stdout,
        })
    }

    fn poll_once(&mut self, req_json: &serde_json::Value) -> Result<serde_json::Value, String> {
        let line = serde_json::to_string(req_json).map_err(|e| e.to_string())?;
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("Poller write failed: {e}"))?;
        let mut resp_line = String::new();
        let n = self
            .stdout
            .read_line(&mut resp_line)
            .map_err(|e| format!("Poller read failed: {e}"))?;
        if n == 0 {
            return Err("Poller worker closed stdout".into());
        }
        serde_json::from_str::<serde_json::Value>(resp_line.trim())
            .map_err(|e| format!("Invalid poller JSON output: {e}"))
    }

    fn terminate(mut self, pid_slot: &AtomicU32) {
        pid_slot.store(0, Ordering::SeqCst);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[allow(clippy::too_many_arguments)]
fn telegram_worker_loop(
    stop_flag: Arc<AtomicBool>,
    telegram_enabled: Arc<AtomicBool>,
    state: Arc<(Mutex<Vec<WorkflowDocument>>, Condvar)>,
    config_epoch: Arc<AtomicUsize>,
    status_out: Arc<Mutex<TelegramListenStatus>>,
    active_poll_pid: Arc<AtomicU32>,
    intentional_restart: Arc<AtomicBool>,
    registry: NodeRegistry,
    runtime: Option<RuntimeInfo>,
    artifacts_dir: PathBuf,
    concurrency_cap: usize,
    active_runs: Arc<AtomicUsize>,
    secret_store: FlowSecretStore,
    offset_store: TelegramOffsetStore,
    callback: TriggerEventCallback,
) {
    let mut applied_epoch = usize::MAX;
    let mut pollers: BTreeMap<String, (String, Vec<TelegramBinding>)> = BTreeMap::new();
    let mut worker: Option<PollerChild> = None;
    let mut backoff_secs: u64 = 0;

    while !stop_flag.load(Ordering::SeqCst) {
        let enabled = telegram_enabled.load(Ordering::SeqCst);
        let cur_epoch = config_epoch.load(Ordering::SeqCst);
        if cur_epoch != applied_epoch {
            applied_epoch = cur_epoch;
            pollers.clear();
            let mut missing_wfs = Vec::new();
            let snapshot = state.0.lock().map(|g| g.clone()).unwrap_or_default();
            for raw_wf in snapshot {
                if !raw_wf.enabled {
                    continue;
                }
                let tg_nodes: Vec<_> = raw_wf
                    .nodes
                    .iter()
                    .filter(|n| n.type_id == "trigger.telegram_message")
                    .cloned()
                    .collect();
                if tg_nodes.is_empty() {
                    continue;
                }
                let (inj_wf, _) = inject_secrets_into_doc(&raw_wf, &secret_store);
                let stored = secret_store.secrets_for_workflow(&raw_wf.id);
                if let Some(tok) = resolve_trigger_bot_token(&inj_wf) {
                    let thash = hash_token(&tok);
                    let entry = pollers.entry(thash).or_insert_with(|| (tok, Vec::new()));
                    for tn in tg_nodes {
                        let cmd_f = tn
                            .params
                            .get("command_filter")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let allowed = tn
                            .params
                            .get("allowed_chat_ids")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        entry.1.push(TelegramBinding {
                            workflow: raw_wf.clone(),
                            node_id: tn.id,
                            command_filter: cmd_f,
                            allowed_chat_ids: allowed,
                        });
                    }
                } else if !missing_required_secrets(&raw_wf, &stored).is_empty()
                    || tg_nodes
                        .iter()
                        .any(|_| resolve_trigger_bot_token(&inj_wf).is_none())
                {
                    missing_wfs.push(raw_wf.name.clone());
                }
            }
            if let Ok(mut st) = status_out.lock() {
                st.enabled = enabled;
                st.active_pollers = if enabled { pollers.len() } else { 0 };
                st.missing_token_workflows = missing_wfs;
            }
            backoff_secs = 0;
        }

        if !enabled || pollers.is_empty() {
            if let Some(w) = worker.take() {
                w.terminate(&active_poll_pid);
            }
            let (lock, cvar) = &*state;
            if let Ok(guard) = lock.lock() {
                if !stop_flag.load(Ordering::SeqCst)
                    && config_epoch.load(Ordering::SeqCst) == applied_epoch
                {
                    drop(cvar.wait(guard));
                }
            }
            continue;
        }

        if backoff_secs > 0 {
            let (lock, cvar) = &*state;
            if let Ok(guard) = lock.lock() {
                if !stop_flag.load(Ordering::SeqCst)
                    && config_epoch.load(Ordering::SeqCst) == applied_epoch
                    && telegram_enabled.load(Ordering::SeqCst)
                {
                    let _ = cvar.wait_timeout(guard, Duration::from_secs(backoff_secs));
                }
            }
            if stop_flag.load(Ordering::SeqCst) || !telegram_enabled.load(Ordering::SeqCst) {
                continue;
            }
        }

        if worker.is_none() {
            match PollerChild::spawn(&active_poll_pid) {
                Ok(child) => worker = Some(child),
                Err(e) => {
                    if let Ok(mut st) = status_out.lock() {
                        st.last_error = Some(e);
                    }
                    backoff_secs = (backoff_secs * 2).clamp(1, 15);
                    continue;
                }
            }
        }

        let api_base = std::env::var("BANYUX_FLOW_TELEGRAM_API_BASE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://api.telegram.org".to_string());
        let poll_timeout = if pollers.len() > 1 { 3 } else { 20 };

        let mut had_error = false;
        let keys: Vec<String> = pollers.keys().cloned().collect();
        for thash in keys {
            if stop_flag.load(Ordering::SeqCst)
                || !telegram_enabled.load(Ordering::SeqCst)
                || config_epoch.load(Ordering::SeqCst) != applied_epoch
            {
                break;
            }
            let Some((tok, bindings)) = pollers.get(&thash) else {
                continue;
            };

            // Initial backlog skip on first poll when offset is absent
            let mut cur_offset = offset_store.get(&thash);
            if cur_offset.is_none() {
                let probe_req = serde_json::json!({
                    "token": tok,
                    "offset": -1,
                    "limit": 1,
                    "timeout": 0,
                    "api_base": api_base,
                });
                let probe_res = worker.as_mut().unwrap().poll_once(&probe_req);
                match probe_res {
                    Ok(val) if val.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
                        let next_off = val
                            .get("result")
                            .and_then(|v| v.as_array())
                            .and_then(|arr| arr.last())
                            .and_then(|u| u.get("update_id"))
                            .and_then(|v| v.as_i64())
                            .map(|uid| uid + 1)
                            .unwrap_or(0);
                        let _ = offset_store.set(&thash, next_off);
                        cur_offset = Some(next_off);
                    }
                    Ok(val) => {
                        had_error = true;
                        let err = val
                            .get("error")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Telegram probe error");
                        if let Ok(mut st) = status_out.lock() {
                            st.last_error =
                                Some(redact_secrets_in_text(err, std::slice::from_ref(tok)));
                        }
                        continue;
                    }
                    Err(e) => {
                        if let Some(w) = worker.take() {
                            w.terminate(&active_poll_pid);
                        }
                        if intentional_restart.swap(false, Ordering::SeqCst)
                            || stop_flag.load(Ordering::SeqCst)
                            || config_epoch.load(Ordering::SeqCst) != applied_epoch
                        {
                            break;
                        }
                        had_error = true;
                        if let Ok(mut st) = status_out.lock() {
                            st.last_error =
                                Some(redact_secrets_in_text(&e, std::slice::from_ref(tok)));
                        }
                        break;
                    }
                }
            }

            let poll_req = serde_json::json!({
                "token": tok,
                "offset": cur_offset,
                "limit": 100,
                "timeout": poll_timeout,
                "api_base": api_base,
            });
            let Some(ref mut child_w) = worker else {
                break;
            };
            match child_w.poll_once(&poll_req) {
                Ok(val) if val.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
                    backoff_secs = 0;
                    if let Ok(mut st) = status_out.lock() {
                        st.last_error = None;
                    }
                    let updates = val
                        .get("result")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let mut aborted = false;
                    for upd in updates {
                        if stop_flag.load(Ordering::SeqCst) {
                            aborted = true;
                            break;
                        }
                        let Some(uid) = upd.get("update_id").and_then(|v| v.as_i64()) else {
                            continue;
                        };
                        let Some(msg) = upd.get("message").and_then(|v| v.as_object()) else {
                            let _ = offset_store.set(&thash, uid + 1);
                            continue;
                        };
                        let text = msg
                            .get("text")
                            .or_else(|| msg.get("caption"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if text.is_empty() {
                            let _ = offset_store.set(&thash, uid + 1);
                            continue;
                        }
                        let chat_id = msg
                            .get("chat")
                            .and_then(|c| c.get("id"))
                            .map(|v| {
                                if let Some(n) = v.as_i64() {
                                    n.to_string()
                                } else {
                                    v.as_str().unwrap_or("").to_string()
                                }
                            })
                            .unwrap_or_default();
                        let from = msg.get("from").and_then(|v| v.as_object());
                        let user_id = from
                            .and_then(|f| f.get("id"))
                            .and_then(|v| v.as_i64())
                            .map(|n| n.to_string())
                            .unwrap_or_default();
                        let username = from
                            .and_then(|f| f.get("username"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let first_name = from
                            .and_then(|f| f.get("first_name"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let msg_id = msg.get("message_id").and_then(|v| v.as_i64()).unwrap_or(0);
                        let (cmd, args) = parse_telegram_command_rs(text);

                        let payload = serde_json::json!({
                            "source": "telegram",
                            "text": text,
                            "command": cmd,
                            "args": args,
                            "chat_id": chat_id,
                            "user_id": user_id,
                            "username": username,
                            "first_name": first_name,
                            "message_id": msg_id,
                        });
                        for b in bindings {
                            if matches_telegram_filter(
                                &b.command_filter,
                                &b.allowed_chat_ids,
                                text,
                                &chat_id,
                            ) && !dispatch_telegram_queued(
                                b.workflow.clone(),
                                b.node_id.clone(),
                                "trigger.telegram_message".to_string(),
                                payload.clone(),
                                registry.clone(),
                                runtime.clone(),
                                artifacts_dir.clone(),
                                concurrency_cap,
                                Arc::clone(&active_runs),
                                &stop_flag,
                                secret_store.clone(),
                                Arc::clone(&callback),
                            ) {
                                aborted = true;
                                break;
                            }
                        }
                        if aborted {
                            break;
                        }
                        let _ = offset_store.set(&thash, uid + 1);
                    }
                    if aborted {
                        break;
                    }
                }
                Ok(val) => {
                    had_error = true;
                    let err = val
                        .get("error")
                        .or_else(|| val.get("description"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("Telegram getUpdates rejected");
                    if let Ok(mut st) = status_out.lock() {
                        st.last_error =
                            Some(redact_secrets_in_text(err, std::slice::from_ref(tok)));
                    }
                }
                Err(e) => {
                    if let Some(w) = worker.take() {
                        w.terminate(&active_poll_pid);
                    }
                    if intentional_restart.swap(false, Ordering::SeqCst)
                        || stop_flag.load(Ordering::SeqCst)
                        || config_epoch.load(Ordering::SeqCst) != applied_epoch
                    {
                        break;
                    }
                    had_error = true;
                    if let Ok(mut st) = status_out.lock() {
                        st.last_error = Some(redact_secrets_in_text(&e, std::slice::from_ref(tok)));
                    }
                    break;
                }
            }
        }
        if had_error {
            backoff_secs = if backoff_secs == 0 {
                1
            } else {
                (backoff_secs * 2).min(15)
            };
        }
    }

    if let Some(w) = worker.take() {
        w.terminate(&active_poll_pid);
    }
}
