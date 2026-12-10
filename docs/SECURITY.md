# BANYUX Flow Security Architecture & Threat Model

## 1. Execution Privilege Boundaries

- **Non-Root Enforcement:** `banyux-flow` calls `libc::geteuid()` at process startup (`apps/banyux-flow/src/main.rs`). If `UID == 0`, the application prints a clear error and terminates immediately before initializing GTK4 or touching user configuration.
- **User-Local Runtime Setup:** The optional MukutistSh installation helper (`install_user_local_mukutistsh` in `crates/flow-runtime/src/discovery.rs`) installs exclusively into `~/.local/share/banyux-flow/runtime/bin/mukutistsh` (`0755`), verifies binary SHA-256 integrity and `mukutistsh --version` semver compatibility (`>= 0.1.0, < 1.0.0`), and never invokes `sudo`, `pkexec`, or writes to `/usr`.
- **No Unsolicited Overwrite:** Runtime discovery never modifies existing binaries. Explicit user approval (`allow_overwrite = true` in the Runtime Setup Wizard) is required before replacing a managed user-local binary.

## 2. Command Injection & Process Isolation

- **Zero Shell String Concatenation:** Built-in nodes and the Flow runtime invoke external utilities (`mukutistsh`, `notify-send`, `xdg-open`, `wl-copy`/`xclip`, and `script.exec_binary`) using explicit `argv` vectors (`std::process::Command` in Rust and `subprocess.run([...])` without `shell=True` in generated `@python` blocks).
- **Isolated Process Groups:** Each workflow execution runs inside its own POSIX process group (`CommandExt::process_group(0)` / `setpgid(0, 0)`). Cancellation or wall-clock timeout sends `SIGTERM` followed by a bounded 200 ms grace period and `SIGKILL` to `-pgid`, preventing orphaned child interpreters.
- **Bounded Loops & Timeouts:** `ExecutionSettings` enforces finite bounds on `timeout_secs` (`1..86400`), `per_node_timeout_secs` (`1..3600`), `max_loop_iterations` (`1..100000`), and `max_concurrency` (`1..16`).

## 3. Workflow Import & Destructive Operation Guards

- **No Automatic Execution on Open/Import:** Opening or importing a `.flow` file in the GUI or CLI only parses, migrates, and displays the graph. Workflows never auto-execute on import.
- **Explicit Destructive Confirmation:** Destructive built-in nodes (`file.delete` and `file.rmdir`) default to `confirm_delete = false` / `confirm_remove = false`. The graph validator (`validate_workflow`) rejects execution with `UNCONFIRMED_DESTRUCTIVE_OP` until the user explicitly enables confirmation on that node.
- **Archive Path-Traversal Protection:** Archive extraction delegates to `mukutistsh extract` and validates destination paths so archive entries cannot escape the configured target directory via `../` segments.

## 4. Plugin Confinement & Capabilities

- **Explicit Opt-In Installation:** External plugins are loaded only from the user's configured plugin directory (`~/.local/share/banyux-flow/plugins/<name>/plugin.json`) and bundled official plugins. No remote plugin marketplace auto-downloads code.
- **Directory Boundary Validation:** `PluginManifest::validate_in_dir` canonicalizes both the plugin folder and declared `executable`, rejecting absolute paths, `..` traversal, symlinks escaping the plugin folder, non-executable files, and attempts to override built-in node `type_id` namespaces (`plugin.<plugin>.<node>` is mandatory).
- **Subprocess Isolation:** Plugins execute as separate user-level subprocesses communicating strictly over JSON `stdin`/`stdout` with a 30-second per-invocation timeout rather than loading arbitrary `.so` libraries into the GTK4 UI address space.

## 5. Secret Handling & Private Session Storage

- **Secret Redaction:** Variables marked `secret = true` and parameters matching credential key patterns (`PASSWORD`, `SECRET`, `TOKEN`, `API_KEY`, `AUTH_KEY`) are collected via `WorkflowDocument::secret_values()` and replaced with `[REDACTED]` across:
  1. Live `__BANYUX_FLOW_EVENT__:` telemetry emitted by compiled `.mkti` blocks,
  2. Live `stdout` / `stderr` lines captured by `ActiveRunHandle`, and
  3. Persistent execution logs and node I/O summaries written to `~/.local/share/banyux-flow/flow.db` (SQLite WAL).
- **Private Run & Config Permissions:** `~/.config/banyux-flow/config.toml` is written atomically with mode `0600` inside a `0700` directory. Per-run debug control and polyglot state stash directories (`generated-mkti/.runs/<run_id>`) are created with mode `0700` and removed automatically upon run completion.

## 6. X11 vs Wayland Desktop Automation Matrix

| Feature | X11 (XFCE / i3 / KDE X11) | Wayland (GNOME / KDE / Sway) | Security & Reliability Notes |
| :--- | :--- | :--- | :--- |
| Open App / File / URL (`desktop.open_*`) | Supported | Supported | Uses direct `argv` or `xdg-open` |
| Desktop Notifications (`notify.desktop`) | Supported | Supported | Uses `notify-send` / Freedesktop D-Bus |
| Clipboard Read/Write (`desktop.clipboard_*`) | Supported (`xclip` / `xsel`) | Supported (`wl-paste` / `wl-copy`) | Automatic session tool detection |
| In-App Shortcut Trigger (`trigger.shortcut`) | Supported | Supported | Handled inside GTK4 window focus |
| Global Background Hotkey | Supported via DE binding to `banyux-flow run <file.flow>` | Supported via compositor binding to `banyux-flow run <file.flow>` | Avoids fragile X11 key-grab snooping |
| Coordinate Mouse/Keystroke Injection | Intentionally Omitted | Blocked by Wayland security model | Omitted by design to avoid fragile automation |
