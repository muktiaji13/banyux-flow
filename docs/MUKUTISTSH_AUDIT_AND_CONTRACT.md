# MukutistSh Runtime Audit & Integration Contract (`BANYUX-FLOW-MKTI/1.0`)

This document records the mandatory Stage 0 / Stage 3 audit of the **MukutistSh** repository (`/home/mukti/Projects/MukutistSh`, `v0.1.0`) and defines the versioned execution contract between **BANYUX Flow** (`banyux-flow`) and **MukutistSh** (`mukutistsh`).

---

## 1. MukutistSh Source Repository Audit Findings

### 1.1 Audited Components
- **Package & Binaries (`Cargo.toml`):** `mukutistsh` `v0.1.0` (Rust 2021, MIT license), producing `mukutistsh` and `mksh` binaries. Installed on the development host at `/home/mukti/.local/bin/mukutistsh`.
- **`.mkti` Parser & Block Model (`src/script/parser.rs`, `src/script/block.rs`, `src/script/validator.rs`):**
  - Scripts consist of sequential language blocks opened by `@<lang>` on its own line (`@python`, `@node`, `@ts`, `@sh`, `@pwsh`, `@sql`, `@lua`, `@php`, `@rust`, `@c`, `@cpp`, `@go`, `@nim`) and closed by `@end` on its own line.
  - Comments outside blocks begin with `#` or `//`. Brace syntax (`@python {`) is rejected by the parser.
  - `@import <package>` resolves installed MukutistSh packages.
- **Inter-Block JSON IPC (`src/runtime/ipc.rs`, `src/runtime/executor.rs`):**
  - `IpcContext` creates a run-scoped temporary directory passing `input_<idx>.json` (`MUKTI_INPUT_FILE`) and `output_<idx>.json` (`MUKTI_OUTPUT_FILE`) sequentially across blocks, plus CLI trailing arguments via `MUKTI_ARGS_JSON` (`mukti.args()`).
  - Each language adapter injects a native `mukti` helper SDK (`mukti.input()`, `mukti.emit(val)`, `mukti.args()`, `mukti.env(k, default)`, `mukti.log(...)`, `mukti.call(script, ...)` in Python/Node/TS/Lua; `mukti_input` / `mukti_emit` in `@sh`; `_mukti_input` in `@sql`).
- **CLI Subcommands & Built-in Native Utilities (`src/cli/parser.rs`, `src/cli/commands.rs`):**
  - `mukutistsh --version` / `mukutistsh version` -> outputs `mukutistsh 0.1.0`.
  - `mukutistsh check <script.mkti>` -> validates `.mkti` block syntax and verifies required language interpreters/compilers exist on the host.
  - `mukutistsh run <script.mkti> [--timeout <SECS>] [--max-output <BYTES>] [--env-file <PATH>] [--quiet] [--json] [-- <ARGS...>]`:
    - Without `--json`, `stream_live` is `true`: block `stdout` and `stderr` stream live to the caller as blocks execute!
    - With `--json`, `stream_live` is `false` and a summary JSON (`script`, `blocks_executed`, `had_failures`, `final_output`) prints upon completion.
  - **Built-in Native Rust Utilities in `mukutistsh`:**
    - `mukutistsh image resize <input> [--width W] [--height H] [-o <output>]`
    - `mukutistsh image compress <input> [-q QUALITY] [-o <output>]` & `mukutistsh image info <input>`
    - `mukutistsh compress <input> [-o <output.zip>]` & `mukutistsh extract <archive.zip> [-o <dest_dir>]`
    - `mukutistsh hash <file> --algo sha256|sha512`
    - `mukutistsh file analyze <path>`
    - `mukutistsh system info` & `mukutistsh system process --limit N [--filter F]`

### 1.2 Identified Gaps in Raw MukutistSh `0.1.0` & Contract Solution
1. **Per-Node Progress & Debugger Telemetry:** `mukutistsh` knows about `@<lang>` blocks (`block_index`), not visual Flow graph node IDs, branch skips, or node-level input/output snapshots.
   - **Solution (Zero Breaking Changes to MukutistSh):** Generated `.mkti` scripts run via `mukutistsh run --quiet <artifact.mkti> -- <flow_trigger_json>` (where `stream_live = true`) and emit structured single-line JSON events prefixed with `__BANYUX_FLOW_EVENT__:` for each Flow node ID, while passing the canonical workflow state envelope (`vars`, `outputs`, `active_edges`, `error`) between polyglot `.mkti` blocks via `mukti.input()` and `mukti.emit()`.
2. **Interactive Debug Breakpoints & Step Execution:** `mukutistsh` does not have a built-in `--debug-socket` CLI flag.
   - **Solution:** In Debug Mode, BANYUX Flow creates a `0700` user-private session directory (`BANYUX_FLOW_DEBUG_DIR`) with a control command file/FIFO. Compiled node prologues in the `.mkti` artifact check `BANYUX_FLOW_DEBUG_DIR` for active node breakpoints or step-mode, emit `node_paused` with live input/variable state, and block cleanly on the debug gate until the user clicks **Resume**, **Step Next**, or **Stop** in BANYUX Flow. MukutistSh remains 100% the sole execution engine!

---

## 2. Versioned Integration Contract (`BANYUX-FLOW-MKTI/1.0`)

### 2.1 Runtime Discovery & Version Compatibility
- **Minimum Compatible Version:** `mukutistsh >= 0.1.0, < 1.0.0`.
- **Discovery Search Order (Never Reinstalls If Found):**
  1. Explicit path configured in `~/.config/banyux-flow/config.toml` (`runtime.mukutistsh_path`).
  2. Flow-managed user-local runtime directory: `~/.local/share/banyux-flow/runtime/bin/mukutistsh`.
  3. Standard user bin: `~/.local/bin/mukutistsh`.
  4. System `PATH` lookup (`mukutistsh`).
- **Verification Probe:** Executes `<binary> --version` with direct `Command::new` (2s timeout), parses `mukutistsh <major>.<minor>.<patch>`, and optionally probes `<binary> system info` to record available host sub-runtimes (`python3`, `bash`, `node`, `sqlite3`, `rustc`, etc.).
- **First-Launch Setup Policy:** If no compatible `mukutistsh` binary is discovered, BANYUX Flow remains 100% usable in **Editor & Validator Mode** (edit, save, load, undo/redo, validate `.flow`, preview generated `.mkti`) and presents an explicit **MukutistSh Runtime Setup Wizard** allowing the user to:
  1. Point to an existing `mukutistsh` binary path,
  2. Build/install a user-local managed copy into `~/.local/share/banyux-flow/runtime/bin/mukutistsh` (with explicit user approval, zero `sudo`, zero overwriting existing binaries), or
  3. Continue in Editor-Only mode.

### 2.2 Invocation & Process Group Cancellation
- **Syntax Pre-check:** `mukutistsh check <generated.mkti>`
- **Execution Command (Direct Argv, No Shell Eval):**
  ```text
  mukutistsh run --quiet --timeout <per_block_timeout_secs> --max-output 4194304 <generated.mkti> -- <trigger_context_json>
  ```
- **Environment Isolation & Secret Redaction:**
  - Spawned in its own POSIX process group (`setpgid(0, 0)`).
  -Passes `BANYUX_FLOW_PROTO=1.0`, `BANYUX_FLOW_MUKUTISTSH_BIN=<resolved_mukutistsh_path>`, optional `BANYUX_FLOW_DEBUG_DIR=<0700_dir>`, and user-configured workflow variables.
  - Any variable or parameter marked secret (or matching `PASSWORD`, `TOKEN`, `SECRET`, `API_KEY`, `AUTH`) is redacted as `[REDACTED]` in all emitted events, UI debugger panels, and SQLite execution history!
- **Cancellation & Timeout:** Clicking **Stop** or hitting workflow timeout sends `SIGTERM` to the entire `-pgid` process group, followed after a 400ms grace window by `SIGKILL` to `-pgid`, marking active nodes `Cancelled` and reaping the child process cleanly.

### 2.3 Structured Event Protocol (`__BANYUX_FLOW_EVENT__:`)
Every line on `stdout` starting with `__BANYUX_FLOW_EVENT__:` is parsed as a UTF-8 JSON object:

```json
{"proto":"banyux-flow-mkti/1.0","event":"run_start","workflow_id":"wf_01","ts_ms":1765340000000}
{"proto":"banyux-flow-mkti/1.0","event":"node_start","node_id":"n_read","ts_ms":1765340000005,"input":{"path":"/tmp/a.txt"}}
{"proto":"banyux-flow-mkti/1.0","event":"node_log","node_id":"n_read","level":"info","message":"Read 128 bytes"}
{"proto":"banyux-flow-mkti/1.0","event":"node_paused","node_id":"n_if","ts_ms":1765340000010,"input":{"size":128},"vars":{"limit":64}}
{"proto":"banyux-flow-mkti/1.0","event":"node_done","node_id":"n_read","ts_ms":1765340000018,"duration_ms":13,"output":{"content":"hello","bytes":5}}
{"proto":"banyux-flow-mkti/1.0","event":"node_skip","node_id":"n_else","ts_ms":1765340000020,"reason":"Inactive branch"}
{"proto":"banyux-flow-mkti/1.0","event":"node_error","node_id":"n_script","ts_ms":1765340000050,"duration_ms":30,"error":"Exit code 2","routed_to_error_port":true}
{"proto":"banyux-flow-mkti/1.0","event":"run_done","status":"success","duration_ms":55,"vars":{"processed":4}}
```

Non-prefixed `stdout` and `stderr` lines from user scripts are captured verbatim (with secret redaction and bounded ring-buffer truncation) into the active node's stdout/stderr log stream.
