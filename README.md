# BANYUX Flow (`org.banyux.Flow`)

**BANYUX Flow** is a native Linux visual workflow automation app built in **Rust + GTK4** for **BANYUX OS**, Ubuntu 24.04+, Arch Linux, and compatible Linux distributions.

BANYUX Flow provides a responsive single-widget Cairo visual node editor, static graph validator, `.flow` to `.mkti` compiler, execution monitor, zero-polling Linux `inotify` trigger manager, and interactive breakpoint debugger. **[MukutistSh](https://github.com/muktiaji13/mukutistsh)** is the primary execution runtime that runs all generated `.mkti` workflows.

---

# SYSTEM REQUIREMENTS (READ THIS FIRST!)

> [!IMPORTANT]
> **REQUIRED RUNTIME & SYSTEM DEPENDENCIES**
>
> Before running workflows in **BANYUX Flow**, ensure these packages are installed on your Linux system:
>
> 1. **Primary Workflow Runtime (Required for Execution):**
>    - **`mukutistsh` (`>= 0.1.0, < 1.0.0`)** in `~/.cargo/bin/mukutistsh`, `~/.local/bin/mukutistsh`, `$PATH`, or `~/.local/share/banyux-flow/runtime/bin/mukutistsh`.
>    - *(Note: BANYUX Flow checks on startup whether `mukutistsh` is already installed. If missing, the Runtime Setup dialog or `banyux-flow setup-runtime` installs `mukutistsh` from **crates.io via Cargo** without `sudo` or GitHub binary downloads, or you can stay in **Editor-Only Mode**.)*
> 2. **Core Desktop & Runtime Libraries (Required):**
>    - **GTK4 (`>= 4.10`)**, **GLib / GIO**, **Cairo**
>    - **Python 3 (`python3 >= 3.10`)** (used by compiled `@python` orchestration blocks)
> 3. **Optional Polyglot & Desktop Helpers (Recommended):**
>    - `bash` (for `@sh` Bash Script nodes)
>    - `node` (for `@node` Node.js Script nodes)
>    - `sqlite3` (for `@sql` SQLite query nodes)
>    - `rustc` (for `@rust` compiled Rust nodes)
>    - `notify-send` (`libnotify`) and `xdg-open` (`xdg-utils`) for desktop notifications and URL/file launching
>    - `wl-clipboard` (Wayland) or `xclip` (X11) for clipboard automation nodes

### Quick Dependency Install Commands

- **Ubuntu 24.04+ / Debian / BANYUX OS:**
  ```bash
  sudo apt update
  sudo apt install -y libgtk-4-1 libglib2.0-0 libcairo2 python3 libnotify-bin xdg-utils sqlite3 nodejs
  ```
  *(For building from source, also install: `build-essential pkg-config libgtk-4-dev`)*

- **Arch Linux:**
  ```bash
  sudo pacman -S --needed gtk4 glib2 cairo python libnotify xdg-utils sqlite nodejs
  ```

---

## Architecture Overview

```text
Visual Workflow Editor (Rust + GTK4 FlowCanvas)
  -> Versioned .flow Document (schema_version = 1, layout separated from semantics)
  -> Static Graph & Port Type Validator (flow-core)
  -> MukutistSh .mkti Compiler (flow-compiler, BANYUX-FLOW-MKTI/1.0)
  -> Pre-flight Check (`mukutistsh check <workflow.mkti>`)
  -> Primary Execution Runtime (`mukutistsh run --quiet <workflow.mkti> -- <trigger_json>`)
  -> Live Structured Telemetry (`__BANYUX_FLOW_EVENT__:`) & Secret Redaction
  -> Flow Execution Manager, Breakpoint Debugger, & SQLite WAL History (flow-runtime)
```

### Workspace Crates

| Crate | Responsibility |
| :--- | :--- |
| `crates/flow-core` | Versioned `.flow` schema (`v1`) & migration, 100 built-in node specs across 10 categories (9 built-in + `Plugins`), external JSON-stdio plugin manifest loader, static DAG/type validator, undo/redo stack, TOML config, and 9 built-in example workflows (`5` exported in `examples/`) |
| `crates/flow-compiler` | Topological + branch-aware `.flow -> .mkti` compiler generating `@python`, `@sh`, `@node`, `@sql`, and `@rust` blocks plus direct `mukutistsh` utility invocations (`compress`, `extract`, `hash`, `image resize`, `file analyze`, `system info`) |
| `crates/flow-runtime` | MukutistSh discovery & user-local installer, non-blocking process-group runner (`setpgid`), live telemetry parser, breakpoint/step debug controller, SQLite WAL history (`flow.db`), and zero-polling Linux `inotify` + `eventfd` trigger manager |
| `crates/flow-ui` | Native GTK4 BANYUX Dark Slate interface: custom single-widget Cairo `FlowCanvas` with Bezier wires & Minimap, dynamic `NodeInspector`, `ExecutionDebuggerPanel`, Runtime Setup Wizard, and Workflow Library dialog |
| `apps/banyux-flow` | Main `banyux-flow` binary with non-root guard (`geteuid() != 0`) and CLI subcommands (`validate`, `compile`, `run`, `watch-triggers`, `export-examples`, `--doctor`) |

---

## Build, Test, Install, & Package

### 1. Build & Verify from Source

```bash
cargo build --release -p banyux-flow
./target/release/banyux-flow --doctor
```

Run the full automated verification suite (unit tests, real MukutistSh integration tests, and headless Xvfb GTK4 UI tests):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
xvfb-run -a cargo test --workspace -- --test-threads=1
```

### 2. User-Local Desktop Installation (No Root Required)

```bash
chmod +x scripts/*.sh
./scripts/install.sh
```

This installs `~/.local/bin/banyux-flow`, `~/.local/share/applications/org.banyux.Flow.desktop` (with absolute `Exec=`/`TryExec=` paths so XFCE/GNOME/KDE search finds **BANYUX Flow** immediately), full SVG + `16..256` PNG icons, `examples/*.flow`, and `plugins/text_stats`.

To uninstall:

```bash
./scripts/uninstall.sh
# Or remove user config & saved workflows as well:
./scripts/uninstall.sh --purge
```

### 3. Build Debian (`.deb`) or Arch Linux Package

```bash
# Build dist/banyux-flow_0.1.3_amd64.deb
./scripts/build-deb.sh

# Install .deb on Ubuntu / Debian / BANYUX OS:
sudo apt install ./dist/banyux-flow_0.1.3_amd64.deb
```

For Arch Linux, build with `makepkg` from `packaging/arch/PKGBUILD`.

---

## CLI Usage

```bash
banyux-flow                              # Launch GTK4 visual workflow editor
banyux-flow examples/system-check.flow   # Open a specific .flow file in the editor
banyux-flow --doctor                     # Check MukutistSh runtime, sub-runtimes, and plugins
banyux-flow validate examples/project-backup.flow
banyux-flow compile examples/project-backup.flow -o /tmp/backup.mkti
banyux-flow run examples/system-check.flow
banyux-flow watch-triggers               # Optional foreground trigger watcher (no hidden daemon)
```

---

## Implementation Status Matrix

| Subsystem / Feature | Status | Notes |
| :--- | :--- | :--- |
| Native GTK4 Dark Slate UI + Custom `FlowCanvas` (pan, zoom, grid, snap, Bezier wires, multi-select, groups, minimap, DnD) | **Implemented & Tested** | Single custom Cairo `DrawingArea` widget + headless Xvfb UI test |
| Versioned `.flow` JSON format (`v1`), schema migration, & layout/semantic separation | **Implemented & Tested** | Moving/panning/grouping leaves semantic SHA-256 & compiled `.mkti` identical |
| 100 Built-in Nodes across 9 Built-in Categories (`Triggers`, `Files`, `Logic`, `Data`, `Scripts`, `Desktop`, `System`, `Notifications`, `Telegram`) + `Plugins` | **Implemented & Tested** | Modular catalog in `crates/flow-core/src/nodes/` |
| MukutistSh Primary Runtime Integration (`.flow -> .mkti` compiler, `mukutistsh check`, `mukutistsh run`, polyglot `@python`/`@sh`/`@node`/`@sql`/`@rust`) | **Implemented & Tested** | Verified end-to-end against real `mukutistsh 0.1.0` |
| Interactive Workflow Debugger (live status pills, breakpoints, step next, pause, resume, stop, node I/O & variable inspector, secret redaction) | **Implemented & Tested** | Controlled via `0700` `BANYUX_FLOW_DEBUG_DIR` protocol |
| SQLite WAL Execution History & Workflow Metadata (`flow.db`) | **Implemented & Tested** | Automatic secret redaction & bounded retention |
| Zero-Polling Linux `inotify` File Watcher & Schedule/Timer Trigger Manager + `watch-triggers` CLI | **Implemented & Tested** | Uses `inotify_init1` + `eventfd` + `poll()` (`0.00%` idle CPU) |
| External JSON-stdio Plugin Architecture + `plugins/text_stats` Reference Plugin | **Implemented & Tested** | Directory confinement & explicit `plugin.<pkg>.<node>` namespace |
| 5 Real Example Workflows (`System Check`, `Image Organizer`, `Download Folder Cleaner`, `Project Backup`, `Build Automation`) | **Implemented & Tested** | Exported in `examples/*.flow` and validated via `mukutistsh check` |
| Per-Node Isolated Mid-Graph Replay without Re-running Upstream Stateless Nodes | **Partially implemented** | Full workflow re-run and per-node automatic retry (`0..10`) are active; arbitrary mid-graph checkpoint replay is planned for future MukutistSh snapshot support |
| Dynamic Rust `.so` / `dlopen` In-Process Plugins | **Planned** | Subprocess JSON-stdio plugins are default in v0.1.0 for crash & ABI isolation |
| Coordinate-Based Mouse/Keystroke UI Injection & Root Privileged Execution | **Unsupported (By Design)** | Blocked on Wayland and omitted for reliability and user-level safety |

---

## Documentation Index

- [Complete `.flow` Schema, 100 Built-in Nodes & Port ID Reference](docs/FLOW_AND_NODES_GUIDE.md)
- [Reference Analysis (`n8n`, `Node-RED`, `Power Automate`, `Blender Geometry Nodes`)](docs/REFERENCE_ANALYSIS.md)
- [MukutistSh Source Audit & Integration Contract (`BANYUX-FLOW-MKTI/1.0`)](docs/MUKUTISTSH_AUDIT_AND_CONTRACT.md)
- [System Architecture](docs/ARCHITECTURE.md)
- [User Guide](docs/USER_GUIDE.md)
- [Configuration & Runtime Discovery](docs/CONFIGURATION.md)
- [Security Architecture & X11/Wayland Matrix](docs/SECURITY.md)
- [Measured Performance Benchmarks (Intel Celeron N4020)](docs/PERFORMANCE.md)
- [Release Checklist](docs/RELEASE_CHECKLIST.md)

## License

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).
