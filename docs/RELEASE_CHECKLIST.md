# BANYUX Flow v0.1.0 Release Checklist

- [x] **Stage 0 Reference & Runtime Audit:** `docs/REFERENCE_ANALYSIS.md`, `docs/MUKUTISTSH_AUDIT_AND_CONTRACT.md`, and `docs/ARCHITECTURE.md` completed based on real MukutistSh `v0.1.0` source audit.
- [x] **Versioned `.flow` Schema (`v1`):** Strict separation between execution semantics and `layout` geometry, with legacy `v0 -> v1` migration and atomic file writes.
- [x] **Modular Built-in Node System:** 79 built-in nodes across all 9 categories (`Triggers`, `Files`, `Logic`, `Data`, `Scripts`, `Desktop`, `System`, `Notifications`, `Plugins`) plus external JSON-stdio plugin manifest loader.
- [x] **MukutistSh Primary Runtime Integration:** `.flow -> .mkti` compiler (`BANYUX-FLOW-MKTI/1.0`), pre-flight `mukutistsh check`, non-blocking `mukutistsh run --quiet` execution, polyglot `@python`/`@sh`/`@node`/`@sql`/`@rust` blocks, and native `mukutistsh` subcommand integration (`compress`, `extract`, `hash`, `image resize`, `file analyze`, `system info`).
- [x] **Interactive Debugger & SQLite History:** Breakpoints, step execution, pause/resume/stop, per-node I/O & variable inspection, secret redaction, and persistent SQLite WAL history (`flow.db`).
- [x] **Zero-Polling Linux Triggers:** Kernel `inotify` + `eventfd` file/directory watcher and condition-variable schedule/timer trigger manager.
- [x] **5 Functional Example Workflows:** `system-check.flow`, `image-organizer.flow`, `download-cleaner.flow`, `project-backup.flow`, and `build-automation.flow` validated and `mukutistsh check` verified.
- [x] **Quality Gates:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), zero production `.unwrap()`/`.expect()`, and unit + real MukutistSh integration + headless Xvfb GTK4 UI tests passing.
- [x] **Hardware Benchmarks:** Measured on Intel Celeron N4020 / 8 GB RAM and recorded in `docs/PERFORMANCE.md`.
- [x] **Linux Packaging:** `.desktop` launcher, SVG + `16..256` PNG hicolor icons, `scripts/install.sh`, `scripts/uninstall.sh`, `scripts/build-deb.sh` (`.deb` package), and `packaging/arch/PKGBUILD` tested in clean staging prefix.
