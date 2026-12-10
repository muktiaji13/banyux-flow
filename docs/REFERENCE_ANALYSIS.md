# BANYUX Flow Reference Analysis

This document records the Stage 0 product and UX analysis of four established visual automation and node-graph systems (**n8n**, **Node-RED**, **Microsoft Power Automate**, and **Blender Geometry Nodes**) to inform an original, native Linux **BANYUX Flow** (`org.banyux.Flow`) implementation.

No source code, visual assets, branding, or pixel layouts are copied from any reference product.

---

## 1. Product-by-Product Analysis

### 1.1 n8n (`https://n8n.io/`)
- **What Makes It Useful:** Clear trigger-to-action pipeline mental model, structured JSON item passing between nodes, visual per-node execution badges (running, succeeded, failed, item counts), pinned/inspected input-output payloads, error-branch routing, and execution history replay.
- **UX Concepts Worth Learning From:**
  - Separating **Trigger** nodes (leftmost entry points with distinct accent headers) from downstream **Action / Logic / Data** nodes.
  - Clicking any node after or during a run opens its **Input**, **Parameters**, and **Output** side-by-side or in the right/bottom inspector so users immediately see why a transformation produced a value.
  - Explicit **Error Output** ports (`on_error`) so recoverable failures can branch to a report or fallback notification instead of crashing silently.
- **Unsuitable Ideas for BANYUX Flow:**
  - Mandatory Node.js server + browser WebUI architecture (high idle RAM and background port listeners).
  - Cloud-centric SaaS OAuth credential vaults as the primary workflow focus rather than local Linux files, scripts, desktop actions, and polyglot MukutistSh orchestration.

### 1.2 Node-RED (`https://nodered.org/`)
- **What Makes It Useful:** Categorized left-hand node palette with instant search filtering, lightweight message envelope passing (`msg.payload` + metadata), clean workspace tabs for multiple flows, and strict separation between the visual editor and the underlying execution runtime.
- **UX Concepts Worth Learning From:**
  - Fast categorized **Node Library** on the left with search + click/drag placement onto the canvas.
  - Multi-tab workflow editing so users can keep several `.flow` documents open simultaneously.
  - Runtime decoupling: the visual graph compiles/deploys to a dedicated runtime (**MukutistSh** in BANYUX Flow) rather than coupling UI widgets to execution logic.
- **Unsuitable Ideas for BANYUX Flow:**
  - Untyped single-wire `msg` mutation where any node can overwrite arbitrary keys without port type validation. BANYUX Flow instead enforces typed ports (`Any`, `Trigger`, `String`, `Number`, `Boolean`, `Array`, `Object`, `FileRef`, `BinaryRef`) validated prior to compilation.
  - Persistent local HTTP server daemon running even when the user only wants on-demand or scheduled automation.

### 1.3 Microsoft Power Automate Desktop (`https://powerautomate.microsoft.com/`)
- **What Makes It Useful:** Accessible, task-oriented action naming for non-programmers ("Copy File", "Create Directory", "Check Disk Space", "Archive", "Show Notification"), guided parameter forms with clear defaults, and practical desktop/file repetitive-task templates.
- **UX Concepts Worth Learning From:**
  - Human-readable parameter forms in the right-hand **Inspector** (dropdowns, spin controls, booleans, path fields, and inline validation errors) so ordinary Linux users never have to write code for file organization, backups, or system checks.
  - Ready-to-run real-world templates (Image Organizer, Download Folder Cleaner, Project Backup, Build Automation, System Check).
- **Unsuitable Ideas for BANYUX Flow:**
  - Microsoft account sign-in gates and cloud telemetry synchronization.
  - Fragile screen-coordinate mouse-click macros that break across resolutions and are incompatible with Linux Wayland security boundaries. BANYUX Flow uses XDG/GIO/portal desktop actions (`xdg-open`, `gio`, `notify-send`/DBus notifications, terminal launch, clipboard) and documents X11 vs Wayland boundaries explicitly.

### 1.4 Blender Geometry Nodes (`https://www.blender.org/`)
- **What Makes It Useful:** Hardware-friendly immediate/retained custom 2D node canvas capable of rendering hundreds of nodes smoothly without creating OS widgets per socket, color-coded typed port sockets, smooth pan/zoom, snap-to-grid, box multi-selection, node frame grouping, and a corner minimap for graph navigation.
- **UX Concepts Worth Learning From:**
  - **Single Custom Canvas Widget (`FlowCanvas`):** All grid dots, group frames, cubic Bezier wires, node cards, category color bars, typed port sockets, status pills, and minimap are drawn in one custom GTK4 `WidgetImpl::snapshot` pass with mathematical hit-testing. Zero GTK child widgets are allocated per node or wire.
  - **Color-Coded Port Sockets:** Distinct socket colors per data type (`Trigger` cyan, `FileRef` blue, `String` emerald, `Number` amber, `Boolean` violet, `Object/Array` slate-cyan, `Error` red) prevent invalid wiring visually before validation even runs.
  - **Visual Node Groups & Minimap:** Framed labeled regions on the canvas keep 20-100 node workflows readable at `1280x720`.
- **Unsuitable Ideas for BANYUX Flow:**
  - Pull-based lazy geometry field evaluation (appropriate for 3D meshes, unsuitable for stateful side-effecting file/system automation, which requires deterministic forward topological control/data execution).

---

## 2. How BANYUX Flow Differs & Preserves Original BANYUX Identity

| Dimension | Reference Tools | BANYUX Flow (`org.banyux.Flow`) |
|---|---|---|
| **UI Stack** | Electron / Browser DOM (n8n, Node-RED), .NET WPF (Power Automate), Custom OpenGL 3D UI (Blender) | **100% Native Rust + GTK4** (`WidgetImpl::snapshot` GSK/Cairo canvas) |
| **Visual Identity** | Branded orange/red/purple palettes | **BANYUX Design System:** Executive Dark Slate (`#0B0F17`), Graphite cards (`#131B2B`), Cobalt Blue (`#2563EB`) & Cyan (`#06B6D4`) accents, `1280x720`-friendly compact chrome |
| **Execution Engine** | Embedded JS/Node VM or cloud worker | **Graph Compiler -> `.mkti` -> MukutistSh Primary Runtime** (`mukutistsh run`), zero duplicate Flow execution engine |
| **Account / Cloud** | Cloud accounts or persistent local web server | **100% Local-First**, zero cloud requirement, zero persistent daemon by default |
| **Extensibility** | JS npm packages or unsafe dynamic `.so` plugins | **Safe JSON-over-stdio External Process Plugins** with declared permissions + polyglot MukutistSh blocks (`@python`, `@sh`, `@node`, `@sql`, `@rust`) |

---

## 3. Technical Suitability & Research Boundaries on Linux

### Implemented Independently in BANYUX Flow
- Versioned `.flow` JSON schema (`schema_version = 1`) separating execution semantics (`nodes`, `connections`, `variables`, `settings`, `triggers`) from presentation (`layout.positions`, `layout.groups`, `layout.viewport`).
- Modular built-in node registry across all 9 categories (**Triggers**, **Files**, **Logic**, **Data**, **Scripts**, **Desktop**, **System**, **Notifications**, **Plugins**).
- Static graph validator (cycle detection, type compatibility, required parameters, unreachable warnings, missing trigger/plugin checks) and `.flow` -> `.mkti` compiler.
- Custom GTK4 `FlowCanvas` with pan, zoom, snap-to-grid, wire dragging, multi-select rubber-band, node grouping, minimap, context menu, and full `Undo` / `Redo` command stack.
- Linux `inotify` (`inotify_init1` / `inotify_add_watch`) zero-polling file/directory watcher and interval/cron-like local scheduler launching generated `.mkti` workflows via MukutistSh.
- SQLite (`~/.local/share/banyux-flow/flow.db`) WAL-mode execution history & run log store with automatic secret redaction.

### Documented Platform & Research Boundaries
- **Wayland Global Hotkeys & UI Coordinate Automation:** Unlike X11, Wayland compositors isolate global keystrokes and synthetic pointer injection by design. Global shortcut triggers support in-app shortcuts everywhere and XDG GlobalShortcuts / desktop command invocation (`banyux-flow run <workflow.flow>`) for compositor keybindings, avoiding fragile screen-coordinate click injection.
- **WASM Sandboxed Plugins:** Deferred to post-v0.1 research; v0.1 uses explicit user-installed JSON-over-stdio external process plugins with declared permission manifests and timeouts, avoiding unsafe `dlopen` dynamic Rust ABI loading.
