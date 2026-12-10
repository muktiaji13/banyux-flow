# BANYUX Flow System Architecture

## 1. Architectural Overview

**BANYUX Flow** (`banyux-flow`, Desktop ID `org.banyux.Flow`) separates visual editing, graph validation, `.mkti` code generation, MukutistSh runtime execution, trigger management, and GTK4 UI into four modular workspace crates plus the main binary:

```text
banyux-flow/
├── Cargo.toml
├── apps/
│   └── banyux-flow/
│       └── src/main.rs           # CLI modes (GUI, headless `run`, `validate`, `compile`, `watch-triggers`), root guard
├── crates/
│   ├── flow-core/                # Pure Rust workflow domain, schema, type system, node registry, plugins, undo/redo
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── types.rs          # FlowValueType, PortDef, ParamSpec, NodeCategory, NodeExecStatus
│   │       ├── schema.rs         # Versioned `.flow` JSON format (separating semantics vs canvas layout) + migration
│   │       ├── registry.rs       # Modular NodeRegistry + plugin node descriptors
│   │       ├── nodes/            # Modular node catalogs: triggers, files, logic, data, scripts, desktop, system, notify
│   │       ├── validator.rs      # Static DAG/loop validator, port type checker, required param & unreachable checks
│   │       ├── plugins.rs        # Explicit external-process JSON-over-stdio plugin manifest loader & validator
│   │       ├── history_cmd.rs    # Editor Undo / Redo snapshot & command history stack
│   │       ├── templates.rs      # 5 real working example workflows (Image Organizer, Download Cleaner, Backup, Build, SysCheck)
│   │       └── config.rs         # Fault-tolerant TOML config (~/.config/banyux-flow/config.toml)
│   ├── flow-compiler/            # Deterministic `.flow` -> MukutistSh `.mkti` compiler
│   │   └── src/
│   │       └── lib.rs            # Topological & branch-aware planner emitting valid polyglot `.mkti` + node source map
│   ├── flow-runtime/             # MukutistSh runtime discovery, setup manager, async runner, debug FIFO, SQLite history, triggers
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── discovery.rs      # MukutistSh discovery, version check, user-local approved setup installer
│   │       ├── runner.rs         # Async process-group MukutistSh runner, `__BANYUX_FLOW_EVENT__:` parser, debug step/pause/cancel
│   │       ├── store.rs          # SQLite WAL execution history & workflow library metadata (~/.local/share/banyux-flow/flow.db)
│   │       └── triggers.rs       # Linux inotify file/directory watcher + interval/time scheduler launching MukutistSh
│   └── flow-ui/                  # Native GTK4 BANYUX Dark Slate + Cobalt/Cyan visual editor & debugger
│       └── src/
│           ├── lib.rs
│           ├── style.rs          # BANYUX dark slate/graphite/cobalt/cyan CSS tokens (1280x720 optimized)
│           ├── canvas.rs         # Custom single-widget `FlowCanvas` (`WidgetImpl::snapshot`), Bezier wires, hit-test, minimap
│           ├── inspector.rs      # Dynamic right-hand Node Inspector & parameter editor + validation navigation
│           ├── debugger.rs       # Resizable/hideable bottom Execution Log, Node I/O Inspector, Breakpoints & SQLite History
│           ├── wizard.rs         # MukutistSh Runtime Setup & Diagnostics modal wizard + Workflow Library manager
│           └── window.rs         # Multi-tab ApplicationWindow with anchored Rc<WindowState> lifecycle
├── examples/                     # Ready-to-open `.flow` example workflow files
├── plugins/                      # Sample external process plugin manifest & executable for testing
├── resources/                    # `.desktop` entry & hicolor SVG/PNG icons
├── scripts/                      # `install.sh`, `uninstall.sh`, `build-deb.sh`, `build-release-assets.sh`
└── packaging/                    # Arch `PKGBUILD` & release `INSTALL.md`
```

---

## 2. Custom GTK4 Canvas Design (`FlowCanvas`)

Allocating GTK widgets per node card and per socket scales poorly past ~30 nodes and complicates cubic Bezier wire routing, zooming, and minimap rendering. Instead, `FlowCanvas` subclasses `gtk4::Widget` and renders in a single `WidgetImpl::snapshot` pass:

- **Viewport Transform:** Pan `(pan_x, pan_y)` and zoom `scale` (`0.35x` to `2.25x`), culling off-screen nodes and wires outside the visible world bounding box so 100+ node graphs redraw in `< 2 ms`.
- **Visual Layers:**
  1. Subtle dark slate dot/line grid (`#162033`), snapping to `16px` world increments when `snap_to_grid` is active.
  2. Labeled **Node Group Frames** behind grouped nodes.
  3. Smooth **Cubic Bezier Connections** colored by output port type, plus live preview wire while dragging from an output socket to an input socket.
  4. **Node Cards** (`210px` wide) with category header stripe, title, breakpoint indicator dot, live execution status badge (`Idle`, `Ready`, `Running`, `Paused`, `Success`, `Failed`, `Skipped`, `Cancelled`), and typed left-input / right-output port sockets.
  5. Rubber-band multi-selection rectangle and bottom-right **Minimap** overlay with live viewport rectangle.

---

## 3. Execution & Security Boundaries

- **Single Source of Truth:** `.flow` JSON files own the workflow definition. Generated `.mkti` scripts are deterministic build artifacts written to a `0700` run/artifact directory and executed exclusively by `mukutistsh`.
- **Zero Root & Zero Persistent Daemon:** `banyux-flow` refuses `UID 0`, installs zero background daemons automatically, and offers an explicit CLI trigger runner (`banyux-flow watch-triggers`) only when the user opts into headless/background trigger watching.
