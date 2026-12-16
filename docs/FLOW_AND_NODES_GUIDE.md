# Panduan `.flow`, Katalog 100 Node, dan Referensi Port ID BANYUX Flow

Dokumen ini adalah referensi resmi struktur JSON `.flow`, daftar lengkap **100 node bawaan** di **9 kategori bawaan** plus **Plugins**, nama **`port` input & output yang wajib dipakai pada `connections`**, aturan kompatibilitas tipe port, parameter (`params`), sintaks placeholder `{input}` & `{{...}}`, serta cara penggunaan GUI editor, import/export, dan CLI `banyux-flow`.

> **Penting sebelum membuat atau men-generate file `.flow`:**
> Di canvas visual (`FlowCanvas`), label di sebelah socket menampilkan `port.label` (misalnya `HTTP Status`, `Text Content`), sedangkan validator ([validator.rs](../crates/flow-core/src/validator.rs)) memvalidasi **`from_port` dan `to_port` terhadap `port.name`** (`status`, `content`, `true_out`, `false_out`, dll.). Gunakan nama port di kolom **`Input Ports (to_port)`** dan **`Output Ports (from_port)`** persis huruf per huruf.

> **Lihat juga:** [USER_GUIDE.md](./USER_GUIDE.md) dan [MUKUTISTSH_AUDIT_AND_CONTRACT.md](./MUKUTISTSH_AUDIT_AND_CONTRACT.md).

---

## 1. Perbedaan `.flow` dan `.mkti`

| Format | Peran | Penjelasan |
| --- | --- | --- |
| `.flow` (JSON `schema_version = 1`) | Source of truth | File project yang dibuka, diedit di visual editor, disimpan di Library, atau di-export/import antar perangkat. |
| `.mkti` (MukutistSh script) | Artifact hasil compile | File hasil terjemahan `flow-compiler` yang dieksekusi langsung oleh runtime `mukutistsh`. Tidak perlu diedit manual. |

---

## 2. Isi File `.flow` & Aturan Validasi Port (`schema.rs`, `types.rs`, `validator.rs`)

Setiap file `.flow` adalah dokumen JSON UTF-8 sesuai [`crates/flow-core/src/schema.rs`](../crates/flow-core/src/schema.rs) (`FLOW_SCHEMA_VERSION = 1`).

```json
{
  "schema_version": 1,
  "id": "wf-contoh-automation",
  "name": "Contoh Automation",
  "workflow_version": "0.1.0",
  "description": "Deskripsi singkat fungsi workflow ini.",
  "category_group": "General",
  "enabled": true,
  "variables": {
    "target_dir": {
      "value": "~/Downloads/Sorted",
      "secret": false,
      "description": "Folder tujuan"
    }
  },
  "nodes": [
    {
      "id": "n1",
      "type_id": "trigger.manual",
      "name": "Manual Start",
      "params": {
        "payload_json": "{\"source\":\"manual\"}"
      },
      "continue_on_error": false,
      "timeout_secs": null,
      "retry_count": 0,
      "notes": "Titik mulai manual"
    },
    {
      "id": "n2",
      "type_id": "notify.log",
      "name": "Catat Log",
      "params": {
        "message": "Workflow berjalan: {input}",
        "level": "info"
      },
      "continue_on_error": false,
      "timeout_secs": null,
      "retry_count": 0,
      "notes": ""
    }
  ],
  "connections": [
    {
      "id": "e1",
      "from_node": "n1",
      "from_port": "trigger",
      "to_node": "n2",
      "to_port": "data"
    }
  ],
  "settings": {
    "timeout_secs": 120,
    "per_node_timeout_secs": 60,
    "max_loop_iterations": 1000,
    "max_concurrency": 2,
    "allow_background_execution": false,
    "redact_secrets": true
  },
  "layout": {
    "positions": {
      "n1": { "x": 80.0, "y": 144.0 },
      "n2": { "x": 352.0, "y": 144.0 }
    },
    "groups": [],
    "zoom": 1.0,
    "pan_x": 0.0,
    "pan_y": 0.0,
    "snap_to_grid": true
  }
}
```

### Aturan Validasi Graph & Kompatibilitas Port (`FlowValueType::can_connect_to`)

1. Graph wajib DAG (tidak boleh ada self-loop maupun cycle) dan memiliki minimal 1 node dari kategori `Triggers`.
2. **`from_port`** wajib persis sama dengan salah satu `outputs[].name` pada node sumber; **`to_port`** wajib persis sama dengan salah satu `inputs[].name` pada node tujuan.
3. **Input port bertanda `[required]` wajib tersambung dengan kabel.** Jika tidak tersambung, validator menolak eksekusi.
4. **Kompatibilitas tipe data (`types.rs`):**
   - `Any` kompatibel dengan semua tipe (sebagai sumber maupun tujuan).
   - Tipe identik selalu cocok (`String -> String`, `Number -> Number`, dll.).
   - `Trigger` bisa terhubung ke `Trigger`, `Object`, atau `Any`.
   - `FileRef` bisa terhubung ke `FileRef`, `String`, `Object`, atau `Any`.
   - `String` bisa terhubung ke `String`, `FileRef`, atau `Any`.
   - Tipe `Number`, `Boolean`, `Array`, dan `Object` **tidak** otomatis berubah ke `String` jika target port bertipe `String` (pakai `data.format_convert` atau port target `Any` / template `{{node.field}}`).
5. **Template placeholder runtime (`_resolve_flow_template`):** Parameter string mendukung `{input}` (nilai input utama/terakhir), `{{vars.<key>}}`, `{{prev.<field>}}`, dan `{{<node_id>.<field>}}`.

---

## 3. Daftar Lengkap 100 Node Bawaan (Semua Port ID & Parameter)

Sumber resmi: [`crates/flow-core/src/nodes/`](../crates/flow-core/src/nodes/mod.rs). Format kolom port: **`port_name`** (`Label`: `Tipe`). `[required]` menandakan port input wajib diberi kabel. Tanda `*` pada parameter berarti `required: true`.

### 3.1 Triggers (11 Item: `triggers.rs` + `trigger.telegram_message`)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `trigger.manual` | Manual Run | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `payload` (`Payload`: `Object`) | `payload_json` (code, default `"{}"`) |
| `trigger.schedule` | Schedule | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `timestamp` (`Timestamp`: `String`) | `mode` (`interval_seconds` / `daily_time`, default `interval_seconds`), `interval_secs` (number, default `300`), `daily_hhmm` (text, default `09:00`) |
| `trigger.timer` | Timer | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`) | `seconds`* (number, default `60`), `repeat` (bool, default `false`) |
| `trigger.file_created` | File Created | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `file` (`File`: `FileRef`) | `watch_dir`* (path, default `~/Downloads`), `pattern` (text, default `*`) |
| `trigger.file_modified` | File Modified | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `file` (`File`: `FileRef`) | `watch_dir`* (path, default `~/Downloads`), `pattern` (text, default `*`) |
| `trigger.file_deleted` | File Deleted | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `file` (`File`: `FileRef`) | `watch_dir`* (path, default `~/Downloads`), `pattern` (text, default `*`) |
| `trigger.directory_watch` | Directory Watch | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `file` (`Changed File`: `FileRef`), `event_kind` (`Event Kind`: `String`) | `directory`* (path, default `~/Downloads`), `recursive` (bool, default `false`) |
| `trigger.shortcut` | Keyboard Shortcut | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`) | `chord`* (text, default `Ctrl+Alt+R`) |
| `trigger.app_launch` | Application Launch | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`) | `process_name` (text, kosong = startup Flow) |
| `trigger.system_event` | System Event | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `event` (`Event Payload`: `Object`) | `event_type` (`mount_changed` / `low_disk_space`, default `mount_changed`) |
| `trigger.telegram_message` | Telegram Bot Message | *(tidak ada)* | `trigger` (`Trigger`: `Trigger`), `text` (`Message Text`: `String`), `command` (`Command`: `String`), `args` (`Command Args`: `String`), `chat_id` (`Chat ID`: `String`), `user_id` (`User ID`: `String`), `username` (`Username`: `String`), `first_name` (`First Name`: `String`), `message_id` (`Message ID`: `Number`), `message` (`Message Object`: `Object`) | `bot_token`* (secret, default `{{vars.telegram_bot_token}}`), `command_filter` (text), `allowed_chat_ids` (text), `sample_text` (text, default `/status`), `sample_chat_id` (text) |

### 3.2 Files (22 Item)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `file.read` | Read File | `in` (`Trigger / In`: `Any`), `path` (`File Path`: `FileRef`) | `content` (`Text Content`: `String`), `file` (`File Ref`: `FileRef`), `error` (`Error`: `Object`) | `path` (path), `max_kb` (number, default `1024`) |
| `file.write` | Write File | `in` (`In`: `Any`), `content` (`Content`: `Any`) | `file` (`Written File`: `FileRef`), `error` (`Error`: `Object`) | `path`* (path), `content` (text), `append` (bool, default `false`), `create_dirs` (bool, default `true`) |
| `file.copy` | Copy File | `file` (`Source File`: `FileRef`), `dest_dir` (`Destination`: `FileRef`) | `file` (`Copied File`: `FileRef`), `error` (`Error`: `Object`) | `source` (path), `destination`* (path), `overwrite` (bool, default `false`) |
| `file.move` | Move File | `file` (`Source File(s)`: `Any`), `dest` (`Destination`: `FileRef`) | `moved` (`Moved Path(s)`: `Any`), `error` (`Error`: `Object`) | `source` (path), `destination`* (path), `overwrite` (bool, default `false`) |
| `file.rename` | Rename File | `file` (`File`: `FileRef`) | `file` (`Renamed File`: `FileRef`), `error` (`Error`: `Object`) | `source` (path), `new_name`* (text) |
| `file.delete` | Delete File | `file` (`File`: `FileRef`) | `deleted` (`Deleted Path`: `String`), `error` (`Error`: `Object`) | `path` (path), `confirm_delete` (bool, default `false`, wajib `true`) |
| `file.mkdir` | Create Directory | `in` (`In`: `Any`) | `dir` (`Directory`: `FileRef`), `error` (`Error`: `Object`) | `path`* (path) |
| `file.rmdir` | Remove Directory | `dir` (`Directory`: `FileRef`) | `removed` (`Removed`: `Boolean`), `error` (`Error`: `Object`) | `path` (path), `recursive` (bool, default `false`), `confirm_delete` (bool, default `false`, wajib `true`) |
| `file.list_dir` | List Directory | `in` (`In`: `Any`) | `files` (`Files`: `Array`), `count` (`Count`: `Number`), `error` (`Error`: `Object`) | `directory`* (path, default `.`), `include_hidden` (bool, default `false`), `files_only` (bool, default `true`) |
| `file.search` | Search Files | `in` (`In`: `Any`) | `matches` (`Matched Files`: `Array`), `error` (`Error`: `Object`) | `directory`* (path, default `.`), `pattern`* (text, default `*.txt`), `max_results` (number, default `500`) |
| `file.filter` | Filter Files | `files` (`Files Array`: `Array`) **[required]** | `matched` (`Matched`: `Array`), `rejected` (`Rejected`: `Array`) | `extensions` (text, default `png,jpg,jpeg,webp`), `min_bytes` (number, default `0`) |
| `file.metadata` | File Metadata | `file` (`File`: `FileRef`) | `metadata` (`Metadata`: `Object`), `error` (`Error`: `Object`) | `path` (path) |
| `file.exists` | Check File Exists | `file` (`Path`: `FileRef`) | `exists` (`Exists`: `Boolean`), `file` (`File`: `FileRef`) | `path` (path) |
| `file.check_type` | Check File Type | `file` (`Path`: `FileRef`) | `matches` (`Matches`: `Boolean`), `kind` (`Detected Kind`: `String`) | `path` (path), `expected` (`file` / `dir` / `symlink`, default `file`) |
| `file.check_size` | Check File Size | `file` (`File`: `FileRef`) | `within_bounds` (`Within Bounds`: `Boolean`), `size_bytes` (`Size (Bytes)`: `Number`) | `path` (path), `min_bytes` (number, default `0`), `max_bytes` (number, default `0`) |
| `file.check_ext` | Check File Extension | `file` (`File`: `FileRef`) | `matches` (`Matches`: `Boolean`), `file` (`Matched File`: `FileRef`), `extension` (`Extension`: `String`) | `path` (path), `allowed`* (text, default `png,jpg,jpeg,webp`) |
| `file.archive` | Archive | `in` (`In`: `Any`), `source` (`Source Path`: `FileRef`) | `archive` (`Archive File`: `FileRef`), `error` (`Error`: `Object`) | `source` (path), `output`* (path) |
| `file.extract` | Extract Archive | `archive` (`Archive`: `FileRef`) | `dest_dir` (`Destination Dir`: `FileRef`), `error` (`Error`: `Object`) | `archive` (path), `destination`* (path) |
| `file.hash` | Generate Hash | `file` (`File`: `FileRef`) | `digest` (`Hex Digest`: `String`), `file` (`File`: `FileRef`), `error` (`Error`: `Object`) | `path` (path), `algo` (`sha256` / `sha512`, default `sha256`) |
| `file.duplicate_detect` | Duplicate Detection | `files` (`Files / Dir`: `Any`) | `duplicates` (`Duplicate Groups`: `Array`), `count` (`Duplicate Count`: `Number`) | `directory` (path, default `.`) |
| `file.bulk_rename` | Bulk Rename | `files` (`Files Array`: `Array`) **[required]** | `renamed` (`Renamed Files`: `Array`), `error` (`Error`: `Object`) | `find` (text), `replace` (text), `prefix` (text), `dry_run` (bool, default `false`) |
| `file.image_resize` | Resize Image | `file` (`Image File`: `FileRef`), `in` (`Gate / Trigger`: `Any`) | `image` (`Resized Image`: `FileRef`), `error` (`Error`: `Object`) | `input` (path), `output` (path), `width`* (number, default `1280`), `height` (number, default `0`) |

### 3.3 Logic (17 Item)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `logic.if` | If | `value` (`Value`: `Any`) **[required]**, `compare_to` (`Compare To`: `Any`) | `true_out` (`True`: `Any`), `false_out` (`False`: `Any`) | `operator` (`truthy` / `eq` / `ne` / `gt` / `gte` / `lt` / `lte` / `contains`, default `truthy`), `expected` (text) |
| `logic.else` | Else | `in` (`False Branch`: `Any`) **[required]** | `out` (`Else Out`: `Any`) | *(tidak ada)* |
| `logic.switch` | Switch | `value` (`Value`: `Any`) **[required]** | `case_1` (`Case 1`: `Any`), `case_2` (`Case 2`: `Any`), `default` (`Default`: `Any`) | `case_1_val` (text, default `ok`), `case_2_val` (text, default `err`) |
| `logic.compare` | Compare | `a` (`Value A`: `Any`) **[required]**, `b` (`Value B`: `Any`) | `result` (`Result`: `Boolean`) | `op` (`eq` / `ne` / `gt` / `gte` / `lt` / `lte` / `contains`, default `eq`), `b_fallback` (text, default `0`) |
| `logic.and` | AND | `a` (`A`: `Boolean`) **[required]**, `b` (`B`: `Boolean`) **[required]** | `result` (`Result`: `Boolean`) | *(tidak ada)* |
| `logic.or` | OR | `a` (`A`: `Boolean`) **[required]**, `b` (`B`: `Boolean`) **[required]** | `result` (`Result`: `Boolean`) | *(tidak ada)* |
| `logic.not` | NOT | `a` (`A`: `Boolean`) **[required]** | `result` (`Result`: `Boolean`) | *(tidak ada)* |
| `logic.loop` | Loop | `in` (`Trigger`: `Any`) | `items` (`Indices`: `Array`), `done` (`Completed`: `Trigger`) | `count`* (number, default `5`) |
| `logic.for_each` | For Each | `items` (`Array`: `Array`) **[required]** | `items` (`Processed Items`: `Array`), `count` (`Item Count`: `Number`) | `extract_key` (text) |
| `logic.while` | While | `seed` (`Initial Value`: `Number`) | `final` (`Final Value`: `Number`) | `target`* (number, default `10`), `step`* (number, default `1`) |
| `logic.delay` | Delay | `in` (`In`: `Any`) | `out` (`Out`: `Any`) | `delay_ms`* (number, default `250`) |
| `logic.retry` | Retry | `in` (`In`: `Any`) **[required]** | `out` (`Out`: `Any`) | `max_attempts`* (number, default `3`), `backoff_ms` (number, default `200`) |
| `logic.merge` | Merge | `left` (`Branch A`: `Any`), `right` (`Branch B`: `Any`) | `merged` (`Merged`: `Any`) | *(tidak ada)* |
| `logic.split` | Split | `in` (`In`: `Any`) **[required]** | `out_a` (`Branch A`: `Any`), `out_b` (`Branch B`: `Any`) | *(tidak ada)* |
| `logic.filter` | Filter | `in` (`Value`: `Any`) **[required]** | `passed` (`Passed`: `Any`) | `must_contain` (text) |
| `logic.stop` | Stop Workflow | `in` (`Trigger`: `Any`) **[required]** | *(tidak ada)* | `reason` (text, default `Stopped by workflow rule`) |
| `logic.error_handler` | Error Handler | `error` (`Error Input`: `Object`) **[required]** | `recovered` (`Fallback Value`: `Object`), `message` (`Error Message`: `String`) | `fallback_json` (code, default `{"recovered": true}`) |

### 3.4 Data (15 Item)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `data.variable` | Variable | `in` (`Trigger`: `Any`) | `value` (`Value`: `Any`) | `value_type` (`string` / `number` / `boolean` / `json`, default `string`), `raw_value` (text) |
| `data.set_var` | Set Variable | `value` (`Value`: `Any`) | `value` (`Value`: `Any`) | `key`* (text, default `my_var`), `fallback` (text) |
| `data.get_var` | Get Variable | `in` (`Trigger`: `Any`) | `value` (`Value`: `Any`) | `key`* (text, default `my_var`), `default_val` (text) |
| `data.json_parse` | JSON Parse | `json` (`JSON String`: `String`) | `data` (`Parsed Value`: `Any`), `error` (`Error`: `Object`) | `fallback_json` (code, default `{}`) |
| `data.json_serialize` | JSON Serialize | `data` (`Data`: `Any`) **[required]** | `json` (`JSON Text`: `String`) | `pretty` (bool, default `true`) |
| `data.text_transform` | Text Transform | `text` (`Text`: `Any`) | `text` (`Result`: `String`) | `mode` (`trim` / `uppercase` / `lowercase` / `replace` / `template`, default `trim`), `find` (text), `replace` (text) |
| `data.regex` | Regex | `text` (`Input Text`: `String`) **[required]** | `matches` (`Matches`: `Array`), `replaced` (`Replaced Text`: `String`) | `pattern`* (text, default `\w+`), `replacement` (text) |
| `data.csv_read` | CSV Read | `source` (`File or Text`: `Any`) | `rows` (`Rows`: `Array`), `error` (`Error`: `Object`) | `path` (path), `delimiter`* (text, default `,`) |
| `data.csv_write` | CSV Write | `rows` (`Rows Array`: `Array`) **[required]** | `file` (`CSV File`: `FileRef`), `error` (`Error`: `Object`) | `path`* (path) |
| `data.array_op` | Array Operations | `array` (`Array`: `Array`) **[required]** | `result` (`Result`: `Any`) | `op` (`length` / `unique` / `sort` / `reverse` / `first` / `last` / `join`, default `length`), `separator` (text, default `, `) |
| `data.object_op` | Object Operations | `object` (`Object`: `Object`) **[required]** | `result` (`Result`: `Any`) | `op` (`get` / `keys` / `set`, default `get`), `key_path` (text), `set_value` (text) |
| `data.datetime` | Date and Time | `in` (`Trigger`: `Any`) | `formatted` (`Formatted`: `String`), `epoch_secs` (`Unix Seconds`: `Number`) | `format`* (text, default `%Y-%m-%d %H:%M:%S`) |
| `data.format_convert` | Format Conversion | `value` (`Input`: `Any`) **[required]** | `converted` (`Converted`: `Any`) | `target` (`string` / `number` / `boolean` / `json`, default `string`) |
| `data.merge` | Data Merge | `primary` (`Primary`: `Any`) **[required]**, `secondary` (`Secondary`: `Any`) **[required]** | `merged` (`Merged`: `Any`) | *(tidak ada)* |
| `data.filter` | Data Filter | `items` (`Array`: `Array`) **[required]** | `filtered` (`Filtered`: `Array`) | `field` (text), `contains`* (text) |

### 3.5 Scripts (7 Item)

Semua node script dikompilasi ke blok runtime MukutistSh secara langsung:

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters & Mekanisme Data |
| --- | --- | --- | --- | --- |
| `script.python` | Python Script | `in` (`JSON Input`: `Any`) | `out` (`JSON Output`: `Any`), `stdout` (`Stdout`: `String`), `error` (`Error`: `Object`) | `code`* (code), `working_dir` (path). Input di `flow_in`, vars di `flow_vars`, hasil ke `flow_out`. |
| `script.bash` | Bash Script | `in` (`JSON Input`: `Any`) | `out` (`JSON Output`: `Any`), `stdout` (`Stdout`: `String`), `error` (`Error`: `Object`) | `code`* (code), `working_dir` (path). Input di `$FLOW_NODE_INPUT_JSON`, kirim hasil via `flow_emit_json`. |
| `script.node` | Node.js Script | `in` (`JSON Input`: `Any`) | `out` (`JSON Output`: `Any`), `stdout` (`Stdout`: `String`), `error` (`Error`: `Object`) | `code`* (code), `working_dir` (path). Input di `flowIn`, kirim hasil via `flowEmit(...)`. |
| `script.sql` | SQLite Query | `in` (`JSON Input`: `Any`) | `out` (`JSON Output`: `Any`), `stdout` (`Stdout`: `String`), `error` (`Error`: `Object`) | `code`* (code), `working_dir` (path). Query SQLite di `@sql ... @end`. |
| `script.rust` | Rust Block | `in` (`JSON Input`: `Any`) | `out` (`JSON Output`: `Any`), `stdout` (`Stdout`: `String`), `error` (`Error`: `Object`) | `code`* (code), `working_dir` (path). Kirim hasil via `flow_emit_raw(...)`. |
| `script.exec_binary` | Run Executable | `in` (`Trigger / Stdin`: `Any`) | `stdout` (`Stdout`: `String`), `stderr` (`Stderr`: `String`), `exit_code` (`Exit Code`: `Number`), `result` (`Result Object`: `Object`), `error` (`Error`: `Object`) | `executable`* (path), `args_json` (text JSON array), `working_dir` (path), `timeout_secs` (number, default `30`), `fail_on_nonzero` (bool, default `false`) |
| `script.mkti_raw` | Advanced .mkti Block | `in` (`Input`: `Any`) | `out` (`Emitted JSON`: `Any`), `error` (`Error`: `Object`) | `language` (`python` / `sh` / `node` / `ts` / `lua` / `sql` / `rust` / `c` / `cpp` / `go`, default `python`), `code`* (code) |

### 3.6 Desktop (11 Item)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `desktop.open_app` | Open Application | `in` (`Trigger`: `Any`) | `launched` (`Launched`: `Boolean`), `error` (`Error`: `Object`) | `executable`* (text, default `banyux-files`), `args_json` (text JSON array, default `[]`) |
| `desktop.open_url` | Open URL | `url` (`URL`: `String`) | `opened` (`Opened URL`: `String`), `error` (`Error`: `Object`) | `url`* (text, default `https://mukutist.my.id`) |
| `desktop.open_file` | Open File | `file` (`File`: `FileRef`) | `file` (`File`: `FileRef`) | `path` (path) |
| `desktop.open_dir` | Open Directory | `dir` (`Directory`: `FileRef`) | `dir` (`Directory`: `FileRef`) | `path` (path, default `~`) |
| `desktop.launch_terminal` | Launch Terminal | `in` (`Trigger`: `Any`) | `launched` (`Launched`: `Boolean`) | `working_dir` (path, default `~`) |
| `desktop.clipboard_read` | Clipboard Read | `in` (`Trigger`: `Any`) | `text` (`Clipboard Text`: `String`) | *(tidak ada)* |
| `desktop.clipboard_write` | Clipboard Write | `text` (`Text`: `String`) | `copied` (`Copied`: `Boolean`) | `text` (text) |
| `desktop.set_env` | Set Environment | `value` (`Value`: `String`) | `env` (`Updated Value`: `String`) | `name`* (text, default `FLOW_CUSTOM_VAR`), `value` (text, default `1`) |
| `desktop.action` | Execute Desktop Action | `in` (`Trigger`: `Any`) | `ok` (`Success`: `Boolean`) | `desktop_id`* (text, default `org.banyux.Terminal`) |
| `desktop.dbus_call` | D-Bus Method Call | `in` (`Trigger`: `Any`) | `result` (`D-Bus Reply`: `String`), `error` (`Error`: `Object`) | `bus` (`session` / `system`, default `session`), `destination`* (text), `object_path`* (path, diawali `/`), `method`* (text `Interface.Method`), `args_json` (text JSON array, default `[]`) |
| `desktop.banyux_app` | BANYUX Ecosystem Action | `target` (`Target Path / URL`: `Any`) | `launched` (`Launched`: `Boolean`), `app` (`App Executable`: `String`), `error` (`Error`: `Object`) | `app` (`banyux-files` / `banyux-rust-browser` / `banyux-browser` / `banyux-terminal` / `banyux-quick-action`, default `banyux-files`), `target` (text) |

### 3.7 System (8 Item)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `system.info` | Read System Information | `in` (`Trigger`: `Any`) | `info` (`System Info`: `Object`), `summary` (`Text Summary`: `String`) | *(tidak ada)* |
| `system.disk_space` | Check Disk Space | `in` (`Trigger`: `Any`) | `free_pct` (`Free %`: `Number`), `free_gib` (`Free GiB`: `Number`), `stats` (`Disk Stats`: `Object`) | `mount_path`* (path, default `/`) |
| `system.memory` | Check Available Memory | `in` (`Trigger`: `Any`) | `avail_pct` (`Available %`: `Number`), `avail_mib` (`Available MiB`: `Number`), `stats` (`Memory Stats`: `Object`) | *(tidak ada)* |
| `system.process_status` | Check Process Status | `in` (`Trigger`: `Any`) | `running` (`Is Running`: `Boolean`), `matches` (`Process Output`: `String`) | `filter`* (text, default `mukutistsh`) |
| `system.network_status` | Read Network Status | `in` (`Trigger`: `Any`) | `online` (`Any Interface Up`: `Boolean`), `interfaces` (`Interfaces`: `Object`) | *(tidak ada)* |
| `system.http_request` | HTTP Request (Optional) | `body` (`Request Body`: `Any`) | `response` (`Response`: `Any`), `status` (`HTTP Status`: `Number`), `error` (`Error`: `Object`) | `method` (`GET` / `POST` / `PUT` / `PATCH` / `DELETE`, default `GET`), `url`* (text, default `https://example.com`), `auth_token` (secret), `headers` (text JSON object, default `{}`), `timeout_secs` (number, default `10`) |
| `system.file_permissions` | Check File Permissions | `file` (`Path`: `FileRef`) | `perms` (`Permissions`: `Object`) | `path` (path, default `.`) |
| `system.read_env` | Read Environment Variables | `in` (`Trigger`: `Any`) | `value` (`Value`: `String`) | `name`* (text, default `USER`), `default_val` (text) |

### 3.8 Notifications (7 Item)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `notify.desktop` | Desktop Notification | `message` (`Message / Data`: `Any`) | `sent` (`Delivered`: `Boolean`) | `title`* (text, default `BANYUX Flow`), `body` (text, default `Workflow step finished: {input}`) |
| `notify.completed` | Workflow Completed | `result` (`Final Result`: `Any`) | `summary` (`Summary`: `Object`) | `summary_msg` (text, default `Workflow completed successfully`) |
| `notify.failed` | Workflow Failed | `error` (`Reason`: `Any`) | *(tidak ada)* | `error_msg`* (text, default `Workflow check failed`) |
| `notify.log` | Send Message to Log | `data` (`Data`: `Any`) | `passthrough` (`Passthrough`: `Any`) | `level` (`info` / `warn` / `error`, default `info`), `message`* (text, default `Value: {input}`) |
| `notify.dialog` | Show Dialog | `in` (`Message`: `Any`) | `out` (`Passthrough`: `Any`) | `title`* (text, default `Workflow Notice`), `text`* (text, default `{input}`) |
| `notify.save_report` | Save Execution Report | `data` (`Report Data`: `Any`) **[required]** | `report_file` (`Report File`: `FileRef`), `error` (`Error`: `Object`) | `output_path`* (path, default `~/.local/share/banyux-flow/reports/flow-report.json`), `format` (`json` / `markdown`, default `json`) |
| `notify.webhook` | Webhook Alert (Discord/Slack/Telegram) | `message` (`Message / Payload`: `Any`) | `status` (`HTTP Status`: `Number`), `response` (`Response Body`: `Any`), `error` (`Error`: `Object`) | `preset` (`custom` / `discord` / `slack` / `telegram` / `ntfy`, default `discord`), `url`* (text), `secret_token` (secret), `message` (text, default `BANYUX Flow notification: {input}`), `extra_json` (text JSON object, default `{}`) |

### 3.9 Telegram (2 Item Aksi; `trigger.telegram_message` ada di kategori Triggers)

| `type_id` | Display Name | Input Ports (`to_port`) | Output Ports (`from_port`) | Parameters (`params`) |
| --- | --- | --- | --- | --- |
| `telegram.send_message` | Telegram Send Message | `in` (`Trigger`: `Any`), `chat_id` (`Chat ID`: `Any`), `text` (`Text`: `Any`) | `message_id` (`Message ID`: `Number`), `ok` (`OK`: `Boolean`), `response` (`API Response`: `Object`), `error` (`Error`: `Object`) | `bot_token`* (secret, default `{{vars.telegram_bot_token}}`), `chat_id` (text, default `{{n1.chat_id}}`), `text` (code, default `{{n1.text}}`), `reply_to_message_id` (text), `parse_mode` (`""` / `Markdown` / `HTML`) |
| `telegram.send_document` | Telegram Send Document | `in` (`Trigger`: `Any`), `file` (`File`: `FileRef`) | `message_id` (`Message ID`: `Number`), `ok` (`OK`: `Boolean`), `response` (`API Response`: `Object`), `error` (`Error`: `Object`) | `bot_token`* (secret, default `{{vars.telegram_bot_token}}`), `chat_id` (text, default `{{n1.chat_id}}`), `file_path` (path), `caption` (text) |

### 3.10 Plugin Eksternal

Node custom dimuat dari folder plugin memakai file manifest `plugin.json` dan protokol JSON lewat `stdin`/`stdout`. Contoh manifest di `plugins/text_stats/plugin.json`:

```json
{
  "name": "Text Stats Plugin",
  "version": "1.0.0",
  "command": "python3",
  "args": ["handler.py"],
  "node": {
    "type_id": "plugin.text_stats.analyze",
    "display_name": "Text Stats Analyzer",
    "category": "Plugins",
    "description": "Counts words, lines, and characters from upstream text using a standalone subprocess.",
    "inputs": [
      { "id": "text", "label": "Text", "value_type": "string", "required": false }
    ],
    "outputs": [
      { "id": "stats", "label": "Stats JSON", "value_type": "object" },
      { "id": "words", "label": "Word Count", "value_type": "number" }
    ],
    "params": [
      {
        "key": "fallback_text",
        "label": "Fallback Text",
        "kind": "text",
        "default_value": "Hello BANYUX Flow Plugin",
        "required": false,
        "hint": "Used when input port is unconnected"
      }
    ]
  }
}
```

Saat dijalankan, BANYUX Flow mengirim payload JSON berikut ke `stdin` milik `handler.py`:

```json
{"node_type": "plugin.text_stats.analyze", "params": {"fallback_text": "..."}, "inputs": {"text": "Isi teks"}}
```

---

## 4. Cara Penggunaan 1: Menyusun Item Node dan Kodenya

Mode ini dipakai ketika kamu membuat workflow dari awal dengan menggabungkan item node di canvas GTK4 atau menulis konfigurasi `.flow` secara terstruktur.

### Alur Kerja di Visual Editor

1. Buka BANYUX Flow (`banyux-flow`).
2. Di **Node Library (kiri)**, cari node lalu drag ke **Canvas (tengah)**.
3. Hubungkan output port satu node ke input port node berikutnya.
4. Klik node untuk mengisi **Params** di **Inspector (kanan)**.
5. Tekan `Validate` untuk cek tipe port, input wajib, & loop; `F6` (Debug) atau `F5` (Run) untuk eksekusi lewat MukutistSh; lalu `Ctrl+S` untuk menyimpan sebagai `.flow`.

Shortcut editor yang tersedia:
- `Ctrl+S`: Save workflow
- `Ctrl+Z` / `Ctrl+Y` (`Ctrl+Shift+Z`): Undo / Redo
- `Ctrl+D`: Duplicate node terpilih
- `Ctrl+G`: Group node terpilih
- `Ctrl+A`: Select all
- `B`: Toggle breakpoint pada node terpilih
- `Delete`: Hapus node atau kabel terpilih
- `F5` / `F6`: Run / Debug workflow

### Contoh Fungsi Item & Kodenya

#### A. File + Kondisi (`file.check_ext` -> `logic.if` -> `file.mkdir` -> `file.image_resize` -> `file.move`)

**Fungsi:** Memantau file baru di `~/Downloads`; jika file berakhiran `png`/`jpg`/`jpeg`/`webp`, buat folder tujuan, resize gambar ke max lebar `1920`, pindahkan, lalu kirim notifikasi desktop (mengikuti [`examples/image-organizer.flow`](../examples/image-organizer.flow)).

```json
{
  "nodes": [
    {
      "id": "n1",
      "type_id": "trigger.file_created",
      "name": "Watch Downloads",
      "params": { "watch_dir": "~/Downloads", "pattern": "*" }
    },
    {
      "id": "n2",
      "type_id": "file.check_ext",
      "name": "Is Image?",
      "params": { "allowed": "png,jpg,jpeg,webp" }
    },
    {
      "id": "n3",
      "type_id": "logic.if",
      "name": "If Image",
      "params": { "operator": "truthy", "expected": "" }
    },
    {
      "id": "n4",
      "type_id": "file.mkdir",
      "name": "Ensure Sorted Folder",
      "params": { "path": "~/Pictures/FlowSorted" }
    },
    {
      "id": "n5",
      "type_id": "file.image_resize",
      "name": "Resize Copy (Max 1920)",
      "params": { "width": 1920, "height": 1080, "output": "/tmp/banyux_resized.png" }
    },
    {
      "id": "n6",
      "type_id": "file.move",
      "name": "Move Into Sorted",
      "params": { "destination": "~/Pictures/FlowSorted" }
    },
    {
      "id": "n7",
      "type_id": "notify.desktop",
      "name": "Notify Sorted",
      "params": { "title": "Image Organized", "body": "Organized downloaded image: {input}" }
    }
  ],
  "connections": [
    { "id": "c1", "from_node": "n1", "from_port": "file", "to_node": "n2", "to_port": "file" },
    { "id": "c2", "from_node": "n2", "from_port": "matches", "to_node": "n3", "to_port": "value" },
    { "id": "c3", "from_node": "n3", "from_port": "true_out", "to_node": "n4", "to_port": "in" },
    { "id": "c4", "from_node": "n1", "from_port": "file", "to_node": "n5", "to_port": "file" },
    { "id": "c5", "from_node": "n4", "from_port": "dir", "to_node": "n5", "to_port": "in" },
    { "id": "c6", "from_node": "n5", "from_port": "image", "to_node": "n6", "to_port": "file" },
    { "id": "c7", "from_node": "n6", "from_port": "moved", "to_node": "n7", "to_port": "message" }
  ]
}
```

#### B. Node Script (`script.python`, `script.bash`, `script.node`, `script.rust`)

1. **`script.python`** (membaca `flow_in` & `flow_vars`, mengeluarkan hasil lewat `flow_out`):

```python
items = flow_in if isinstance(flow_in, list) else [flow_in]
prefix = flow_vars.get("target_dir", "/tmp")
flow_out = {
    "count": len(items),
    "target": prefix,
    "ok": True
}
```

2. **`script.bash`** (membaca `$FLOW_NODE_INPUT_JSON`, mengirim hasil ke downstream lewat `flow_emit_json`):

```bash
echo "Input diterima: $FLOW_NODE_INPUT_JSON"
flow_emit_json '{"shell_ok": true, "source": "bash"}'
```

3. **`script.node`** (membaca `flowIn`, mengirim hasil lewat `flowEmit`):

```javascript
const count = Array.isArray(flowIn) ? flowIn.length : 1;
flowEmit({ processedBy: "node", itemCount: count });
```

4. **`script.rust`** (menulis output JSON ke downstream lewat `flow_emit_raw`):

```rust
println!("Compiled Rust step active");
flow_emit_raw(r#"{"rust_ok": true}"#);
```

#### C. Menjalankan Binary Eksternal + Cek Exit Code (`script.exec_binary` + `logic.if` + `notify.log`)

```json
{
  "nodes": [
    { "id": "n1", "type_id": "trigger.manual", "name": "Run Build", "params": { "payload_json": "{}" } },
    {
      "id": "n2",
      "type_id": "script.exec_binary",
      "name": "Run Cargo Check",
      "params": {
        "executable": "cargo",
        "args_json": "[\"check\", \"--workspace\"]",
        "working_dir": ".",
        "timeout_secs": 120,
        "fail_on_nonzero": false
      }
    },
    {
      "id": "n3",
      "type_id": "logic.if",
      "name": "Exit Code == 0?",
      "params": { "operator": "eq", "expected": "0" }
    },
    {
      "id": "n4",
      "type_id": "notify.desktop",
      "name": "Build Passed",
      "params": { "title": "Build Succeeded", "body": "Cargo check passed!" }
    },
    {
      "id": "n5",
      "type_id": "notify.log",
      "name": "Log Failure",
      "params": { "message": "Build gagal: {input}", "level": "error" }
    }
  ],
  "connections": [
    { "id": "e1", "from_node": "n1", "from_port": "trigger", "to_node": "n2", "to_port": "in" },
    { "id": "e2", "from_node": "n2", "from_port": "exit_code", "to_node": "n3", "to_port": "value" },
    { "id": "e3", "from_node": "n3", "from_port": "true_out", "to_node": "n4", "to_port": "message" },
    { "id": "e4", "from_node": "n2", "from_port": "stderr", "to_node": "n5", "to_port": "data" }
  ]
}
```

#### D. System Monitor & Gerbang Logika (`system.disk_space` + `system.memory` + `logic.compare` + `logic.and`)

Membaca `free_pct` dari `system.disk_space` dan `avail_pct` dari `system.memory` ([`examples/system-check.flow`](../examples/system-check.flow)), lalu menghubungkannya ke input `a` pada `logic.compare` dan menggabungkan hasil Boolean `result` lewat `logic.and` (`a` & `b`).

#### E. Telegram Bot Responder (`trigger.telegram_message` -> `telegram.send_message`)

Aktifkan toggle **Bot Listen** di UI BANYUX Flow (atau jalankan `banyux-flow watch-triggers`) agar pesan Telegram masuk diteruskan ke `trigger.telegram_message`, lalu balas lewat `telegram.send_message` memakai `{{vars.telegram_bot_token}}`.

---

## 5. Cara Penggunaan 2: Import, Export, dan Template `.flow`

### A. Import Lewat GUI Editor

1. **Toolbar `Open`**: Klik **Open**, pilih file `*.flow`. Editor memvalidasi schema, input port wajib, dan tipe koneksi.
2. **Toolbar `Library`**: Menampilkan workflow tersimpan di `~/.local/share/banyux-flow/workflows/`.

### B. Import & Export Lewat CLI

```bash
# Buka file .flow langsung di GUI editor
banyux-flow ~/Downloads/backup-automation.flow

# Ekspor contoh workflow bawaan ke folder target
banyux-flow export-examples ~/Documents/contoh-flows
```

### C. Checklist Keamanan Sebelum Run `.flow` Hasil Import

1. Jangan langsung `--autorun` pada `.flow` dari sumber luar; buka dulu di editor.
2. Klik **Validate** dan periksa node `script.*` maupun parameter path tujuan di Inspector.
3. Isi ulang variable `secret: true` di panel **Variables** karena file hasil export sudah disensor.

### D. Kompatibilitas `.flow` dengan MFlow (Android)

Kedua aplikasi memakai `.flow` `schema_version = 1`, namun ada dua hal penting saat memindahkan workflow:

1. **Node khusus Desktop (ditolak validator MFlow):** semua `script.*`, `desktop.*`, `system.*` (di MFlow gunakan `http.request` untuk HTTP dan `android.*` untuk aksi perangkat), `trigger.file_*`, `trigger.directory_watch`, `trigger.timer`, `trigger.shortcut`, `trigger.app_launch`, `trigger.system_event`, serta `file.move`, `file.mkdir`, `file.rmdir`, `file.search`, `file.filter`, `file.metadata`, `file.exists`, `file.check_*`, `file.archive`, `file.extract`, `file.duplicate_detect`, `file.bulk_rename`, `file.image_resize`.
2. **Perbedaan nama port & kewajiban kabel:** Pada MFlow tidak ada port input `[required]` secara validator dan beberapa node memakai nama port berbeda:

| `type_id` | BANYUX Flow (Desktop) Input -> Output | MFlow (Android) Input -> Output |
| --- | --- | --- |
| `file.list_dir` | `in` -> `files`, `count`, `error` | `in` -> `entries`, `count` |
| `file.read` | `in` / `path` -> `content`, `file`, `error` | `in` -> `content` |
| `file.write` | `in` / `content` -> `file`, `error` | `in` -> `path` |
| `file.copy` | `file` / `dest_dir` -> `file`, `error` | `in` -> `path` |
| `file.delete` | `file` -> `deleted`, `error` | `in` -> `deleted` |
| `file.hash` | `file` -> `digest`, `file`, `error` | `in` -> `sha256` |
| `notify.webhook` | `message` -> `status`, `response`, `error` | `in` -> `status`, `body` |
| `logic.for_each` | `items` -> `items`, `count` | `items` -> `item`, `done` |
| `data.json_parse` | `json` -> `data`, `error` | `text` -> `json` |
| `data.text_transform` | `text` -> `text` | `in` -> `out` |
| `data.regex` | `text` -> `matches`, `replaced` | `in` -> `out`, `matched` |
| `data.set_var` | `value` -> `value` | `in` -> `value` |
| `data.object_op` | `object` -> `result` | `object` -> `value` |
| `trigger.telegram_message` / `telegram.send_message` / `telegram.send_document` | **Identik** | **Identik** |

3. **Interval `trigger.schedule`:** Di Android `WorkManager` memaksa minimum `900` detik (15 menit), sedangkan di Linux desktop bisa lebih singkat saat memakai `watch-triggers`.

---

## 6. Cara Penggunaan 3: CLI Headless & Background Trigger

```bash
# 1. Cek kesiapan runtime MukutistSh, GTK4, dan environment
banyux-flow --doctor

# 2. Pasang atau update MukutistSh runtime bila belum tersedia
banyux-flow setup-runtime

# 3. Validasi struktur graph, tipe port, dan batas keamanan tanpa menjalankan workflow
banyux-flow validate examples/image-organizer.flow

# 4. Compile .flow menjadi artifact .mkti untuk dicek hasilnya
banyux-flow compile examples/image-organizer.flow -o /tmp/image-organizer.mkti

# 5. Jalankan satu kali lewat CLI (termasuk JSON event akhir)
banyux-flow run examples/system-check.flow

# 6. Buka GUI lalu langsung jalankan workflow tersebut
banyux-flow --autorun examples/system-check.flow

# 7. Jalankan listener trigger ringan untuk folder workflow tertentu (inotify / schedule / Telegram bot)
banyux-flow watch-triggers ~/.local/share/banyux-flow/workflows
```
