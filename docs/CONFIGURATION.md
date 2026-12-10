# BANYUX Flow Configuration & Runtime Reference

## 1. Configuration File Location

BANYUX Flow stores its application configuration in standard XDG user configuration storage:

- Default path: `~/.config/banyux-flow/config.toml` (or `$XDG_CONFIG_HOME/banyux-flow/config.toml`)
- File permissions: `0600` (atomic write via `.toml.tmp`)

If `config.toml` is missing or contains invalid TOML syntax or out-of-range numbers, BANYUX Flow logs a non-fatal warning and falls back to safe clamped defaults without crashing.

## 2. Example `config.toml`

```toml
# Optional explicit path to mukutistsh binary. Leave empty for automatic discovery.
mukutistsh_path = ""

# When true, disables workflow execution and background triggers while keeping
# visual editing, saving, and graph validation active.
editor_only_mode = false

# User workflow library directory (.flow files)
library_dir = "/home/user/.local/share/banyux-flow/workflows"

# External JSON-stdio plugin directory
plugin_dir = "/home/user/.local/share/banyux-flow/plugins"

# Output folder for compiled reproducible MukutistSh (.mkti) scripts
artifacts_dir = "/home/user/.local/share/banyux-flow/generated-mkti"

# Default window dimensions (tuned for 1280x720 and above)
window_width = 1220
window_height = 700

# Visual editor preferences
show_minimap = true
show_execution_panel = true
snap_to_grid = true
rendering_backend = "auto"

# Execution & logging bounds
default_timeout_secs = 120
max_log_entries = 2000
```

## 3. MukutistSh Primary Runtime Discovery Order

Unless `editor_only_mode = true`, BANYUX Flow probes for a compatible `mukutistsh` binary (`>= 0.1.0, < 1.0.0`) in the following order:

1. `mukutistsh_path` in `~/.config/banyux-flow/config.toml` (when non-empty)
2. `~/.local/share/banyux-flow/runtime/bin/mukutistsh` (Flow user-local Cargo-managed runtime)
3. `$CARGO_HOME/bin/mukutistsh` and `~/.cargo/bin/mukutistsh` (standard Cargo `crates.io` installation)
4. `~/.local/bin/mukutistsh` (standard MukutistSh user installation)
5. `$PATH` entries (`mukutistsh`)

If `mukutistsh` is not yet installed, BANYUX Flow automatically opens the **MukutistSh Runtime Setup** dialog on startup so you can install it in 1 click directly from **crates.io via Cargo** (`cargo install mukutistsh --locked --root ~/.local/share/banyux-flow/runtime`, zero GitHub binary downloads, zero `sudo`), or run `banyux-flow setup-runtime` from the terminal.

Run `banyux-flow --doctor` at any time to inspect the resolved binary path, version, SHA-256 digest, detected host sub-runtimes (`Python`, `Shell`, `Node.js`, `SQLite`, `Rust`, `LuaJIT`, `GCC`, `Go`), and loaded plugins.

## 4. Data & Storage Directories

| Path | Purpose |
| :--- | :--- |
| `~/.config/banyux-flow/config.toml` | User TOML settings (`0600`) |
| `~/.local/share/banyux-flow/workflows/` | User-saved editable `.flow` JSON documents (source of truth) |
| `~/.local/share/banyux-flow/generated-mkti/` | Reproducible `.mkti` scripts compiled from `.flow` graphs |
| `~/.local/share/banyux-flow/plugins/` | Installed external process plugins (`<plugin>/plugin.json`) |
| `~/.local/share/banyux-flow/flow.db` | SQLite WAL database storing redacted execution history and library index |
| `~/.local/share/banyux-flow/runtime/bin/mukutistsh` | Optional user-local MukutistSh binary installed via Setup Wizard |
