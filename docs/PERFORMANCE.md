# BANYUX Flow Measured Performance Benchmarks

All numbers in this document were measured directly on the development and target low-end hardware host without synthetic estimates or extrapolated figures.

## 1. Test Hardware & Environment

- **CPU:** Intel(R) Celeron(R) N4020 CPU @ 1.10GHz (2 cores / 2 threads, Gemini Lake Refresh)
- **Graphics:** Intel UHD Graphics 600
- **System RAM:** 7.57 GiB usable (8 GB physical)
- **Display Target:** `1280x720` (`GSK_RENDERER=cairo` / X11 & Wayland compatible)
- **Primary Workflow Runtime:** `mukutistsh 0.1.0` (`/home/mukti/.local/bin/mukutistsh`)
- **Build Profile:** `cargo build --release -p banyux-flow` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`)
- **Release Binary Size:** `5,992,936` bytes (**5.72 MiB**, statically bundling SQLite WAL engine, `.flow -> .mkti` compiler, 94 built-in nodes, and GTK4 UI)

## 2. Measured Startup, Memory, & Idle CPU

Memory metrics were sampled from Linux `/proc/<pid>/smaps_rollup` (`Pss` = proportional set size accounting fairly for shared system GTK4/GLib libraries; `Rss` = total resident set size). Idle CPU was sampled from `/proc/<pid>/stat` kernel ticks (`utime + stime`) over a steady window after window mapping.

| Metric | Measured Result | Notes |
| :--- | :--- | :--- |
| CLI Diagnostics (`banyux-flow --doctor`, 5-run median) | **283.64 ms** | Includes runtime binary SHA-256 verification, `--version` probe, 8 host sub-runtime checks, and plugin discovery |
| GTK4 Full Editor Window Cold/Warm Startup (`1280x720` Xvfb) | **1,470.75 ms** | Full GTK4 initialization, CSS theme load, SQLite WAL open, `TriggerManager` startup, 95-node library population, and `System Check` canvas render |
| GTK4 Editor Idle Memory (`Pss` / `Rss`) | **68.32 MiB Pss** (`115.62 MiB Rss`) | Measured with 9-node `System Check` workflow open, Minimap enabled, and Execution Panel visible |
| GTK4 Editor Idle CPU Usage (3.0 s window) | **0.00%** | Event-driven `FlowCanvas` redraws only on user input or incoming runtime telemetry |
| Headless `banyux-flow watch-triggers` Memory (`Pss` / `Rss`) | **13.45 MiB Pss** (`23.09 MiB Rss`) | Optional foreground user-level trigger watcher without GTK4 UI |
| Headless `banyux-flow watch-triggers` Idle CPU (2.0 s window) | **0.00%** | Blocks in kernel `poll()` on `inotify_init1` + `eventfd` descriptors and `Condvar::wait_timeout` |

## 3. Workflow Validation, `.mkti` Compilation, & Execution Benchmarks

| Workload | Measured Result | Notes |
| :--- | :--- | :--- |
| 100-Node, 99-Edge DAG Validation (`banyux-flow validate`, 5-run median) | **190.65 ms** | End-to-end CLI invocation including process start, plugin scan, cycle detection, topological sort, and port type checking |
| 100-Node, 99-Edge `.mkti` Compilation (`banyux-flow compile`, 5-run median) | **163.36 ms** | End-to-end CLI invocation generating reproducible `BANYUX-FLOW-MKTI/1.0` `.mkti` script |
| 9-Node `System Check` End-to-End Execution (`banyux-flow run`, 3-run median) | **879.10 ms** | Validates graph, compiles `.mkti`, runs `mukutistsh check`, executes via `mukutistsh run --quiet`, streams live telemetry, and writes SQLite history |
| 16 MiB Large File SHA-256 + Streaming Copy (`file.hash` + `file.copy`) | **708.64 ms** | Invokes native `mukutistsh hash --algo sha256` and streaming file copy without loading whole files into UI memory |
| External JSON-Stdio Plugin Workflow (`plugin.text_stats.analyze`) | **866.39 ms** | End-to-end validation, `.mkti` compilation, `mukutistsh check`, and isolated plugin subprocess execution |

## 4. Key Architectural Optimizations for Low-End Hardware

1. **Single-Widget Virtualized `FlowCanvas`:** Nodes, ports, cubic Bezier wires, rubber-band selection, group frames, and the corner Minimap are drawn inside a single `gtk4::DrawingArea` with viewport bounding-box culling instead of allocating dozens of nested GTK widgets per node.
2. **Zero-Polling Trigger & Execution Bridges:** File triggers use Linux `inotify` (`IN_NONBLOCK | IN_CLOEXEC`) woken via `eventfd`, schedules sleep on `Condvar::wait_timeout` until the next deadline, and live MukutistSh stdout/stderr streams run on dedicated reader threads so the GTK4 main thread never blocks.
3. **Bounded Log & SQLite Retention:** Execution logs enforce `max_log_entries` (`2,000` lines default with incremental 10% FIFO eviction) and SQLite WAL execution history caps retained runs (`200` default) with automatic secret redaction.
