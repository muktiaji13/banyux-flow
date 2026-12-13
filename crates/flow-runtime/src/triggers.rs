use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use flow_core::registry::NodeRegistry;
use flow_core::schema::WorkflowDocument;

use crate::discovery::RuntimeInfo;
use crate::runner::{run_workflow_blocking, ExecutionMode};
use crate::store::ExecutionHistoryRecord;

const MAX_WATCHED_DIRS_PER_TRIGGER: usize = 64;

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
    fs_thread: Option<JoinHandle<()>>,
    timer_thread: Option<JoinHandle<()>>,
}

impl TriggerManager {
    pub fn start(
        registry: NodeRegistry,
        runtime: Option<RuntimeInfo>,
        artifacts_dir: PathBuf,
        max_concurrent_runs: usize,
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

        let fs_stop = Arc::clone(&stop_flag);
        let fs_state = Arc::clone(&state);
        let fs_epoch = Arc::clone(&config_epoch);
        let fs_reg = registry.clone();
        let fs_rt = runtime.clone();
        let fs_art = artifacts_dir.clone();
        let fs_cb = Arc::clone(&callback);
        let fs_active = Arc::clone(&active_runs);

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
                fs_cb,
            );
        });

        let tm_stop = Arc::clone(&stop_flag);
        let tm_state = Arc::clone(&state);
        let tm_epoch = Arc::clone(&config_epoch);
        let tm_reg = registry;
        let tm_rt = runtime;
        let tm_art = artifacts_dir;
        let tm_cb = callback;
        let tm_active = active_runs;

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
                tm_cb,
            );
        });

        Ok(Self {
            stop_flag,
            wake_efd,
            state,
            config_epoch,
            fs_thread: Some(fs_thread),
            timer_thread: Some(timer_thread),
        })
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
        signal_eventfd(self.wake_efd);
    }

    pub fn shutdown(&mut self) {
        if !self.stop_flag.swap(true, Ordering::SeqCst) {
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
    callback: TriggerEventCallback,
) {
    let current = active_runs.load(Ordering::SeqCst);
    if current >= concurrency_cap {
        return;
    }
    active_runs.fetch_add(1, Ordering::SeqCst);

    thread::spawn(move || {
        let secret_values = if workflow.settings.redact_secrets {
            workflow.secret_values()
        } else {
            Vec::new()
        };
        let run_result = runtime.as_ref().map(|rt| {
            run_workflow_blocking(
                &workflow,
                &registry,
                rt,
                &artifacts_dir,
                ExecutionMode::Triggered {
                    trigger_type: trigger_type.clone(),
                    payload: payload.clone(),
                },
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
                Arc::clone(&callback),
            );
        }
    }
}
