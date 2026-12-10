use std::env;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use flow_core::config::default_data_dir;

pub const MIN_COMPATIBLE_VERSION: (u32, u32, u32) = (0, 1, 0);
pub const MAX_EXCLUSIVE_MAJOR: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeInfo {
    pub path: PathBuf,
    pub version: String,
    pub sha256: String,
    pub detected_subruntimes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeStatus {
    Ready(RuntimeInfo),
    Incompatible {
        path: PathBuf,
        found_version: String,
        reason: String,
    },
    Missing {
        searched_paths: Vec<PathBuf>,
    },
}

impl RuntimeStatus {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    pub fn ready_info(&self) -> Option<&RuntimeInfo> {
        match self {
            Self::Ready(info) => Some(info),
            _ => None,
        }
    }

    pub fn summary_line(&self) -> String {
        match self {
            Self::Ready(info) => format!("MukutistSh v{} ({})", info.version, info.path.display()),
            Self::Incompatible {
                path,
                found_version,
                reason,
            } => format!(
                "Incompatible MukutistSh ({found_version} at {}): {reason}",
                path.display()
            ),
            Self::Missing { .. } => "MukutistSh runtime not found (Editor-Only mode)".to_string(),
        }
    }
}

pub fn candidate_runtime_paths(configured_path: Option<&str>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(cfg) = configured_path {
        let trimmed = cfg.trim();
        if !trimmed.is_empty() {
            out.push(expand_tilde(trimmed));
        }
    }

    let managed = default_data_dir()
        .join("runtime")
        .join("bin")
        .join("mukutistsh");
    push_unique(&mut out, managed);

    if let Ok(cargo_home) = env::var("CARGO_HOME") {
        if !cargo_home.trim().is_empty() {
            push_unique(
                &mut out,
                PathBuf::from(cargo_home).join("bin").join("mukutistsh"),
            );
        }
    }

    if let Ok(home) = env::var("HOME") {
        if !home.trim().is_empty() {
            let home_pb = PathBuf::from(&home);
            push_unique(
                &mut out,
                home_pb.join(".cargo").join("bin").join("mukutistsh"),
            );
            push_unique(
                &mut out,
                home_pb.join(".local").join("bin").join("mukutistsh"),
            );
        }
    }

    if let Ok(path_var) = env::var("PATH") {
        for entry in env::split_paths(&path_var) {
            push_unique(&mut out, entry.join("mukutistsh"));
        }
    }
    out
}

fn push_unique(list: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !list.contains(&candidate) {
        list.push(candidate);
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Ok(home) = env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

/// Discovers an existing MukutistSh installation without modifying or installing anything.
pub fn discover_mukutistsh(configured_path: Option<&str>) -> RuntimeStatus {
    let candidates = candidate_runtime_paths(configured_path);
    let mut first_incompatible: Option<RuntimeStatus> = None;

    for candidate in &candidates {
        if !candidate.is_file() {
            continue;
        }
        match inspect_mukutistsh_binary(candidate) {
            RuntimeStatus::Ready(info) => return RuntimeStatus::Ready(info),
            inc @ RuntimeStatus::Incompatible { .. } => {
                if first_incompatible.is_none() {
                    first_incompatible = Some(inc);
                }
            }
            RuntimeStatus::Missing { .. } => {}
        }
    }

    first_incompatible.unwrap_or(RuntimeStatus::Missing {
        searched_paths: candidates,
    })
}

pub fn inspect_mukutistsh_binary(path: &Path) -> RuntimeStatus {
    if !path.is_file() {
        return RuntimeStatus::Missing {
            searched_paths: vec![path.to_path_buf()],
        };
    }

    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            return RuntimeStatus::Incompatible {
                path: path.to_path_buf(),
                found_version: "unreadable".into(),
                reason: format!("Cannot stat runtime binary: {e}"),
            }
        }
    };

    if meta.permissions().mode() & 0o111 == 0 {
        return RuntimeStatus::Incompatible {
            path: path.to_path_buf(),
            found_version: "non-executable".into(),
            reason: "Binary does not have executable permission bits set".into(),
        };
    }

    let version_output = match run_bounded(path, &["--version"], Duration::from_secs(3)) {
        Ok(out) => out,
        Err(reason) => {
            return RuntimeStatus::Incompatible {
                path: path.to_path_buf(),
                found_version: "unknown".into(),
                reason,
            }
        }
    };

    let Some((ver_str, semver)) = parse_mukutistsh_version(&version_output) else {
        return RuntimeStatus::Incompatible {
            path: path.to_path_buf(),
            found_version: version_output.trim().to_string(),
            reason: "Output did not match `mukutistsh <major>.<minor>.<patch>`".into(),
        };
    };

    if semver < MIN_COMPATIBLE_VERSION || semver.0 >= MAX_EXCLUSIVE_MAJOR {
        return RuntimeStatus::Incompatible {
            path: path.to_path_buf(),
            found_version: ver_str,
            reason: format!(
                "Requires MukutistSh >= {}.{}.{} and < {}.0.0",
                MIN_COMPATIBLE_VERSION.0,
                MIN_COMPATIBLE_VERSION.1,
                MIN_COMPATIBLE_VERSION.2,
                MAX_EXCLUSIVE_MAJOR
            ),
        };
    }

    let sha256 = compute_file_sha256(path).unwrap_or_else(|_| "unavailable".to_string());
    let detected_subruntimes = probe_subruntimes();

    RuntimeStatus::Ready(RuntimeInfo {
        path: path.to_path_buf(),
        version: ver_str,
        sha256,
        detected_subruntimes,
    })
}

pub fn parse_mukutistsh_version(raw: &str) -> Option<(String, (u32, u32, u32))> {
    let lower = raw.trim();
    if !lower.to_ascii_lowercase().contains("mukutistsh") {
        return None;
    }
    for token in lower.split_whitespace() {
        let cleaned = token.trim_start_matches('v');
        let core = cleaned.split('-').next().unwrap_or(cleaned);
        let parts: Vec<&str> = core.split('.').collect();
        if parts.len() == 3 {
            if let (Ok(maj), Ok(min), Ok(pat)) = (
                parts[0].parse::<u32>(),
                parts[1].parse::<u32>(),
                parts[2].parse::<u32>(),
            ) {
                return Some((format!("{maj}.{min}.{pat}"), (maj, min, pat)));
            }
        }
    }
    None
}

fn probe_subruntimes() -> Vec<String> {
    let checks = [
        ("python3", "Python"),
        ("bash", "Shell (Bash)"),
        ("node", "Node.js"),
        ("sqlite3", "SQLite"),
        ("rustc", "Rust"),
        ("luajit", "LuaJIT"),
        ("gcc", "C (GCC)"),
        ("go", "Go"),
    ];
    let mut found = Vec::new();
    let Ok(path_var) = env::var("PATH") else {
        return found;
    };
    let dirs: Vec<PathBuf> = env::split_paths(&path_var).collect();
    for (bin, label) in checks {
        if dirs.iter().any(|d| d.join(bin).is_file()) {
            found.push(label.to_string());
        }
    }
    found
}

fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut f =
        fs::File::open(path).map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn run_bounded(bin: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to execute {}: {e}", bin.display()))?;

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_string(&mut stdout);
                }
                if let Some(mut err) = child.stderr.take() {
                    let _ = err.read_to_string(&mut stderr);
                }
                if status.success() {
                    return Ok(stdout);
                }
                return Err(format!("Exited with status {}: {}", status, stderr.trim()));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Timed out probing runtime binary".into());
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("Error waiting for runtime probe: {e}")),
        }
    }
}

/// Installs or updates `mukutistsh` directly from crates.io via `cargo install mukutistsh`
/// into `<target_data_dir>/runtime/bin/mukutistsh` (never via GitHub binary downloads, never `sudo`).
/// If `!force_update` and a compatible `mukutistsh` is already installed on the machine, reuses it
/// without re-downloading.
pub fn install_mukutistsh_via_cargo(
    target_data_dir: &Path,
    force_update: bool,
) -> Result<RuntimeInfo, String> {
    if !force_update {
        if let RuntimeStatus::Ready(existing) = discover_mukutistsh(None) {
            return Ok(existing);
        }
    }

    let cargo_bin = resolve_cargo_executable()?;
    let runtime_root = target_data_dir.join("runtime");
    fs::create_dir_all(&runtime_root).map_err(|e| {
        format!(
            "Failed to create runtime root {}: {e}",
            runtime_root.display()
        )
    })?;

    let mut cmd = Command::new(&cargo_bin);
    cmd.arg("install")
        .arg("mukutistsh")
        .arg("--locked")
        .arg("--root")
        .arg(&runtime_root)
        .env("CARGO_BUILD_JOBS", "2")
        .stdin(Stdio::null());
    if force_update {
        cmd.arg("--force");
    }

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run `{}`: {e}", cargo_bin.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "`cargo install mukutistsh` failed ({}): {}",
            out.status,
            stderr.trim()
        ));
    }

    let target_bin = runtime_root.join("bin").join("mukutistsh");
    match inspect_mukutistsh_binary(&target_bin) {
        RuntimeStatus::Ready(installed) => Ok(installed),
        other => Err(format!(
            "Cargo install completed, but post-install check failed: {}",
            other.summary_line()
        )),
    }
}

pub fn resolve_cargo_executable() -> Result<PathBuf, String> {
    if let Ok(cargo_home) = env::var("CARGO_HOME") {
        let p = PathBuf::from(cargo_home).join("bin").join("cargo");
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Ok(home) = env::var("HOME") {
        let p = PathBuf::from(home).join(".cargo").join("bin").join("cargo");
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let p = dir.join("cargo");
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err(
        "Cargo (`cargo`) was not found on this system. Install Rust/Cargo first (e.g. `sudo apt install cargo` or `rustup`), then retry Install via Cargo."
            .into(),
    )
}

/// User-approved user-local installation into `<target_data_dir>/runtime/bin/mukutistsh`.
/// If `source_binary_or_repo` is `None` and no local binary exists yet, installs from crates.io via Cargo.
/// Never uses `sudo`, never modifies `/usr`, and never overwrites an existing installation
/// unless `allow_overwrite` is explicitly true.
pub fn install_user_local_mukutistsh(
    source_binary_or_repo: Option<&Path>,
    target_data_dir: &Path,
    allow_overwrite: bool,
) -> Result<RuntimeInfo, String> {
    let target_bin = target_data_dir
        .join("runtime")
        .join("bin")
        .join("mukutistsh");

    if target_bin.exists() && !allow_overwrite {
        if let RuntimeStatus::Ready(info) = inspect_mukutistsh_binary(&target_bin) {
            return Ok(info);
        }
        return Err(format!(
            "Target runtime path {} already exists; explicit overwrite confirmation required",
            target_bin.display()
        ));
    }

    if source_binary_or_repo.is_none() {
        return install_mukutistsh_via_cargo(target_data_dir, allow_overwrite);
    }

    let source_bin = resolve_install_source_binary(source_binary_or_repo)?;
    let source_status = inspect_mukutistsh_binary(&source_bin);
    let RuntimeStatus::Ready(source_info) = source_status else {
        return Err(format!(
            "Selected MukutistSh source `{}` failed verification: {}",
            source_bin.display(),
            source_status.summary_line()
        ));
    };

    if let Some(parent) = target_bin.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create user-local runtime directory: {e}"))?;
    }

    let tmp_bin = target_bin.with_extension("install.tmp");
    fs::copy(&source_bin, &tmp_bin)
        .map_err(|e| format!("Failed to copy MukutistSh binary: {e}"))?;
    fs::set_permissions(&tmp_bin, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("Failed to set executable permissions: {e}"))?;

    let copied_sha = compute_file_sha256(&tmp_bin)?;
    if copied_sha != source_info.sha256 {
        let _ = fs::remove_file(&tmp_bin);
        return Err("SHA-256 integrity mismatch while staging MukutistSh binary".into());
    }

    fs::rename(&tmp_bin, &target_bin)
        .map_err(|e| format!("Failed to finalize user-local runtime binary: {e}"))?;

    match inspect_mukutistsh_binary(&target_bin) {
        RuntimeStatus::Ready(installed) => Ok(installed),
        other => Err(format!(
            "Post-install verification failed: {}",
            other.summary_line()
        )),
    }
}

fn resolve_install_source_binary(hint: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = hint {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        if p.is_dir() {
            let rel_bin = p.join("target").join("release").join("mukutistsh");
            if rel_bin.is_file() {
                return Ok(rel_bin);
            }
            let manifest = p.join("Cargo.toml");
            if manifest.is_file() {
                let status = Command::new("cargo")
                    .arg("build")
                    .arg("--release")
                    .arg("--manifest-path")
                    .arg(&manifest)
                    .env("CARGO_BUILD_JOBS", "2")
                    .status()
                    .map_err(|e| format!("Failed to invoke cargo build for MukutistSh: {e}"))?;
                if !status.success() {
                    return Err(format!(
                        "Cargo release build of MukutistSh at {} failed with {status}",
                        p.display()
                    ));
                }
                if rel_bin.is_file() {
                    return Ok(rel_bin);
                }
            }
        }
        return Err(format!(
            "Could not locate MukutistSh binary or source project at {}",
            p.display()
        ));
    }

    // Check existing local installations or sibling MukutistSh workspace
    if let RuntimeStatus::Ready(existing) = discover_mukutistsh(None) {
        return Ok(existing.path);
    }

    if let Ok(home) = env::var("HOME") {
        let local_repo = PathBuf::from(home).join("Projects").join("MukutistSh");
        if local_repo.join("Cargo.toml").is_file() {
            return resolve_install_source_binary(Some(&local_repo));
        }
    }

    Err("No local MukutistSh binary or source repository found. Provide a binary path or MukutistSh source folder.".into())
}
