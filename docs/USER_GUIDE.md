# BANYUX Flow User Guide

## 1. Visual Workflow Concepts

Every BANYUX Flow automation is stored as a versioned `.flow` JSON document (`schema_version = 1`) and executed by compiling the graph into a polyglot MukutistSh `.mkti` script:

1. **Trigger Nodes** initiate a workflow (`Manual Run`, `Schedule`, `Timer`, `File Created`, `File Modified`, `File Deleted`, `Directory Watch`, `Keyboard Shortcut`, `Application Launch`, `System Event`, `Telegram Bot Message`).
2. **Action, Logic, Data, & Script Nodes** transform typed inputs (`Trigger`, `String`, `Number`, `Boolean`, `Array`, `Object`, `FileRef`, `BinaryRef`, `Any`) and emit outputs through color-coded ports. See [FLOW_AND_NODES_GUIDE.md](./FLOW_AND_NODES_GUIDE.md) for the exact port IDs of all 100 built-in nodes.
3. **Error Ports & Retry** allow any node to either automatically retry (`0..10` times), continue on error, or route failures directly through an `error` port.
4. **Canvas Presentation Separation:** Moving nodes, zooming, panning, or grouping nodes only updates `layout` metadata and never alters execution behavior.

## 2. Building a Workflow on the Canvas

- **Add Nodes:** Search or filter the left **Node Library** across all categories (`Triggers`, `Files`, `Logic`, `Data`, `Scripts`, `Desktop`, `System`, `Notifications`, `Telegram`, `Plugins`), then either click `+` or drag-and-drop any node card directly onto the center canvas.
- **Connect Ports:** Drag from an output socket (right side of a card) to a compatible input socket (left side of another card). Dragging an already-connected input socket detaches and reconnects the wire.
- **Pan & Zoom:** Drag with the middle mouse button (or hold `Space` + left-drag) to pan. Hold `Ctrl` + mouse wheel (or click `-` / `100%` / `+` in the toolbar) to zoom between `25%` and `250%`.
- **Multi-Select & Grouping:** Drag an empty canvas area to rubber-band select multiple nodes, or `Shift+Click` nodes. Press `Ctrl+G` (or right-click -> *Group Selected Nodes*) to wrap selected nodes in a titled stage frame.
- **Keyboard Shortcuts:**
  - `Ctrl+S`: Save active `.flow` workflow
  - `Ctrl+Z` / `Ctrl+Y` (`Ctrl+Shift+Z`): Undo / Redo
  - `Ctrl+D`: Duplicate selected nodes
  - `Ctrl+G`: Group selected nodes
  - `Ctrl+A`: Select all nodes
  - `B`: Toggle debug breakpoint on selected node
  - `Delete` / `BackSpace`: Delete selected nodes or connection wire
  - `F5`: Validate, compile to `.mkti`, and Run on MukutistSh
  - `F6`: Start interactive Debug run

## 3. Running & Debugging on MukutistSh

- Click **Validate** to run static graph checks (cycles, port type compatibility, required parameters, destructive node confirmations, and plugin availability). Any issue in the **Validation** tab includes a **Go to** button that centers and selects the offending node.
- Click **View .mkti** in the right Inspector header to inspect the exact MukutistSh `.mkti` script generated for the active workflow.
- Click **Run** (`F5`) for live non-blocking execution. Each node card updates its live status pill (`Ready` -> `Running` -> `OK <ms>` / `Failed` / `Skipped`).
- Click **Debug** (`F6`) to pause on red breakpoint dots (toggle with `B` or right-click -> *Set Debug Breakpoint*). While paused, inspect incoming port data and workflow variables in the **Node I/O & Variables** tab, then click **Step Next**, **Resume**, or **Stop**.

## 4. Background & Headless Trigger Execution

BANYUX Flow never installs a hidden background daemon:

- While the BANYUX Flow desktop app is open (and not in Editor-Only mode), enabled workflows saved in `~/.local/share/banyux-flow/workflows/` automatically register their Linux `inotify` file watchers and schedule timers with zero busy-wait polling.
- To run triggers when the GUI editor is closed, check **Allow background run (`watch-triggers`)** in Workflow Properties, save the workflow, and run:
  ```bash
  banyux-flow watch-triggers
  ```
  Stop it at any time with `Ctrl+C`.

## 5. Creating an External Plugin

Create a folder `~/.local/share/banyux-flow/plugins/<my_plugin>/` containing `plugin.json` and a relative executable script/binary (`chmod +x`). See `plugins/text_stats/` for a complete working reference plugin:

- BANYUX Flow passes `{"node_type": "...", "params": {...}, "inputs": {...}}` on `stdin`.
- Your executable writes a single JSON object mapping output port names to values on `stdout` and exits with code `0`.
