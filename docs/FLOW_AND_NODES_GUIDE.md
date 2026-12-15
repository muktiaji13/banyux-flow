# Panduan `.flow`, Fungsi Item Node, dan Cara Penggunaan BANYUX Flow

Dokumen ini menjelaskan struktur internal file `.flow`, daftar lengkap item node bawaan serta plugin eksternal, fungsi dan contoh kode nyata per item, serta beberapa cara penggunaan BANYUX Flow mulai dari menyusun node di canvas, import/export file `.flow`, sampai menjalankan automation lewat CLI.

> **Catatan:** Untuk panduan instalasi dan setup runtime awal, lihat [USER_GUIDE.md](./USER_GUIDE.md) dan [MUKUTISTSH_AUDIT_AND_CONTRACT.md](./MUKUTISTSH_AUDIT_AND_CONTRACT.md).

---

## 1. Perbedaan `.flow` dan `.mkti`

Di BANYUX Flow terdapat dua format file dengan peran berbeda:

| Format | Peran | Penjelasan |
| --- | --- | --- |
| `.flow` (JSON `schema_version = 1`) | Source of truth | File project yang bisa dibuka, diedit ulang di visual editor, disimpan di Library, dibagikan, atau di-import ke perangkat lain. |
| `.mkti` (MukutistSh script) | Artifact hasil compile | File hasil terjemahan dari `flow-compiler` yang dieksekusi langsung oleh runtime `mukutistsh`. Tidak perlu diedit manual karena selalu di-generate ulang dari `.flow`. |

---

## 2. Isi File `.flow` Secara Lengkap

Setiap file `.flow` adalah dokumen JSON standar (UTF-8) sesuai schema di `crates/flow-core/src/schema.rs` (`FLOW_SCHEMA_VERSION = 1`).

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
        "payload": "{\"source\":\"manual\"}"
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
    "per_node_timeout_secs": 30,
    "max_loop_iterations": 1000,
    "max_concurrency": 4,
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

### Penjelasan Field Top-Level `.flow`

- `schema_version`: Versi format schema `.flow`, saat ini bernilai `1`.
- `id`, `name`, `workflow_version`, `description`, `category_group`, `enabled`: Identitas, kategori grup, versi workflow, dan status aktif.
- `variables`: Map/objek daftar variable level workflow keyed by nama variable (`value`, `secret`, `description`). Jika `secret: true`, nilainya otomatis disensor (`[REDACTED]` / `***`) pada log eksekusi. Di dalam node script Python, variable ini bisa dibaca lewat dictionary `flow_vars`.
- `nodes`: Array daftar item node yang ada di canvas:
  - `id`: ID unik node di dalam workflow (misalnya `"n1"`, `"n2"`).
  - `type_id`: Identifier item node dari Node Registry (misalnya `"file.move"`, `"script.python"`, `"notify.desktop"`).
  - `name`: Judul node yang tampil di kartu canvas.
  - `params`: Objek JSON pasangan key-value konfigurasi node tersebut.
  - `continue_on_error`, `timeout_secs`, `retry_count`: Kebijakan error handling dan timeout khusus per node.
  - `notes`: Catatan opsional pada node.
- `connections`: Array kabel penghubung antar port node:
  - `from_node` / `from_port`: Node sumber dan nama port outputnya (misalnya `"true"`, `"false"`, `"stdout"`, `"file"`, `"data"`).
  - `to_node` / `to_port`: Node tujuan dan nama port inputnya (misalnya `"in"`, `"value"`, `"json"`, `"text"`, `"body"`).
- `settings`: Batas keamanan eksekusi:
  - `timeout_secs`: Batas total timeout workflow (detik).
  - `per_node_timeout_secs`: Batas waktu per node (detik).
  - `max_loop_iterations`: Batas iterasi aman untuk mencegah infinite loop.
  - `max_concurrency`: Batas eksekusi paralel.
  - `allow_background_execution`: Izin apakah trigger boleh dijalankan di background lewat `watch-triggers`.
  - `redact_secrets`: Sensor nilai bertanda secret pada output dan log.
- `layout`: Posisi koordinat `x`/`y` tiap node, grup visual (`groups`), `zoom`, `pan_x`, `pan_y`, dan opsi `snap_to_grid`.

---

## 3. Daftar Lengkap Item Node (97 Bawaan + Plugin)

Berdasarkan `crates/flow-core/src/nodes/`, BANYUX Flow menyediakan **97 item node bawaan** dalam 8 kategori plus dukungan node dari **Plugin Eksternal**.

### 3.1 Triggers (10 Item)

| `type_id` | Nama | Fungsi | Parameter / Port Penting |
| --- | --- | --- | --- |
| `trigger.manual` | Manual Run | Memicu workflow saat tombol Run / CLI dijalankan | `payload` -> output `trigger` |
| `trigger.schedule` | Schedule | Menjadwalkan workflow berdasarkan interval atau jam harian | `mode` (`interval_seconds` / `daily_time`), `interval_secs`, `daily_hhmm` -> output `trigger` |
| `trigger.timer` | Timer | Delay awal sebelum eksekusi sekali atau berulang | `seconds`, `repeat` -> output `trigger` |
| `trigger.file_created` | File Created | Memantau folder dengan Linux `inotify` saat ada file baru | `watch_dir`, `pattern` -> output `trigger`, `file` |
| `trigger.file_modified` | File Modified | Memantau perubahan isi file dengan `inotify` | `watch_dir`, `pattern` -> output `trigger`, `file` |
| `trigger.file_deleted` | File Deleted | Memantau penghapusan file di folder target | `watch_dir`, `pattern` -> output `trigger`, `file` |
| `trigger.directory_watch` | Directory Watch | Memantau event file di folder (opsional rekursif) | `directory`, `recursive` -> output `trigger`, `file` |
| `trigger.shortcut` | Keyboard Shortcut | Deklarasi pemicu hotkey desktop | `chord` -> output `trigger` |
| `trigger.app_launch` | Application Launch | Menunggu / mendeteksi proses aplikasi tertentu aktif | `process_name` -> output `trigger` |
| `trigger.system_event` | System Event | Merespons event sistem tingkat user | `event_type` (`mount_changed` / `low_disk_space`) -> output `trigger` |

### 3.2 Files (22 Item)

| `type_id` | Fungsi |
| --- | --- |
| `file.read` | Membaca isi file teks ke output string |
| `file.write` | Menulis atau menambahkan teks ke file target |
| `file.copy` | Menyalin file dari source ke destination |
| `file.move` | Memindahkan file (aman antar filesystem) |
| `file.rename` | Mengubah nama file |
| `file.delete` | Menghapus file (memerlukan konfirmasi `confirm_delete`) |
| `file.mkdir` | Membuat folder baru beserta parent directory bila perlu |
| `file.rmdir` | Menghapus folder (mendukung `recursive` dan `confirm_delete`) |
| `file.list_dir` | Mengambil daftar isi folder |
| `file.search` | Mencari file berdasarkan pola nama |
| `file.filter` | Menyaring daftar file berdasarkan kriteria |
| `file.metadata` | Membaca ukuran, tipe, dan timestamp file |
| `file.exists` | Mengecek apakah path ada di filesystem |
| `file.check_type` | Mengecek tipe file (regular file, directory, symlink) |
| `file.check_size` | Mengecek ukuran file terhadap batas tertentu |
| `file.check_ext` | Mengecek kecocokan ekstensi file (`allowed`) -> port `matches` (Boolean) |
| `file.archive` | Mengarsipkan file ke `.zip` via `mukutistsh compress` |
| `file.extract` | Mengekstrak arsip via `mukutistsh extract` (dengan proteksi zip-slip) |
| `file.hash` | Menghitung checksum `SHA-256` atau `SHA-512` via `mukutistsh hash` |
| `file.duplicate_detect` | Mendeteksi file duplikat berdasarkan hash / ukuran |
| `file.bulk_rename` | Mengganti nama banyak file sekaligus (tersedia mode `dry_run`) |
| `file.image_resize` | Mengubah ukuran gambar via `mukutistsh image resize` (`width`, `height`, `output_path`) |

### 3.3 Logic (17 Item)

| `type_id` | Fungsi |
| --- | --- |
| `logic.if` | Percabangan kondisi (`operator`: `truthy`, `eq`, `ne`, `gt`, `gte`, `lt`, `lte`, `contains`; `expected`) dengan port output `true` dan `false` |
| `logic.else` | Cabang fallback pelengkap |
| `logic.switch` | Routing multi-cabang (`case_1_val`, `case_2_val`) |
| `logic.compare` | Membandingkan port `a` dan `b` (atau `b_fallback`) memakai `op`, output Boolean `result` |
| `logic.and` | Gerbang logika `A AND B` |
| `logic.or` | Gerbang logika `A OR B` |
| `logic.not` | Gerbang negasi `!A` |
| `logic.loop` | Menghasilkan array indeks `0..count` dibatasi `max_loop_iterations` |
| `logic.for_each` | Mengiterasi item array dengan batas `max_loop_iterations` dan opsi ekstrak field `extract_key` |
| `logic.while` | Iterasi kondisi terikat target dan step (`target`, `step`) |
| `logic.delay` | Jeda eksekusi dalam milidetik (`delay_ms`) |
| `logic.retry` | Pengulangan saat gagal (`max_attempts`, `backoff_ms`) |
| `logic.merge` | Menggabungkan data dari beberapa cabang masuk |
| `logic.split` | Memecah payload menjadi item terpisah |
| `logic.filter` | Menyaring data berdasarkan kecocokan teks (`must_contain`) |
| `logic.stop` | Menghentikan alur workflow lebih awal dengan catatan `reason` |
| `logic.error_handler` | Menangkap cabang `error` dan mengembalikan JSON fallback (`fallback_json`) |

### 3.4 Data (15 Item)

| `type_id` | Fungsi |
| --- | --- |
| `data.variable` | Mendeklarasikan nilai awal variable lokal |
| `data.set_var` | Menyimpan nilai ke state variable workflow |
| `data.get_var` | Mengambil nilai variable workflow (`default_val` jika belum ada) |
| `data.json_parse` | Mengubah teks JSON menjadi Object/Array ke port `data` (mendukung port `error`) |
| `data.json_serialize` | Mengubah data terstruktur ke teks JSON (`pretty`: true/false) |
| `data.text_transform` | Manipulasi string (`trim`, `uppercase`, `lowercase`, `replace`, `template` dengan `{input}`) |
| `data.regex` | Pencocokan atau penggantian teks berbasis regular expression |
| `data.csv_read` | Membaca file CSV menjadi array baris terstruktur |
| `data.csv_write` | Menulis data array ke format CSV |
| `data.array_op` | Operasi list/array (length, push, slice, sort, join, dll.) |
| `data.object_op` | Mengambil atau memodifikasi key dalam JSON object |
| `data.datetime` | Membaca atau memformat waktu lokal/UTC |
| `data.format_convert` | Konversi format data sederhana |
| `data.merge` | Menggabungkan dua objek/struktur data |
| `data.filter` | Menyaring koleksi data |

### 3.5 Scripts (7 Item)

Semua node script dikompilasi ke blok runtime MukutistSh secara langsung:

| `type_id` | Blok MukutistSh | Mekanisme Data |
| --- | --- | --- |
| `script.python` | `@python ... @end` | Input masuk di `flow_in`, variable workflow di `flow_vars`, hasil keluar di `flow_out` |
| `script.bash` | `@sh ... @end` | Input JSON tersedia di `$FLOW_NODE_INPUT_JSON`, kirim output via `flow_emit_json` |
| `script.node` | `@node ... @end` | Input JSON di `flowIn`, kirim output via `flowEmit(...)` |
| `script.sql` | `@sql ... @end` | Menjalankan query SQLite/SQL pada blok MukutistSh |
| `script.rust` | `@rust ... @end` | Menjalankan snippet Rust dan kirim output via `flow_emit_raw(...)` |
| `script.exec_binary` | Direct subprocess | Menjalankan executable eksternal tanpa shell concatenation (`executable`, `args_json`, `working_dir`, `timeout_secs`, `fail_on_nonzero`), output: `stdout`, `stderr`, `exit_code`, `result`, `error` |
| `script.mkti_raw` | Blok `@<language> ... @end` | Kode MukutistSh mentah (`python`, `sh`, `node`, `ts`, `lua`, `sql`, `rust`, `c`, `cpp`, `go`) dengan akses penuh ke `mukti.emit(...)` |

### 3.6 Desktop (11 Item)

- `desktop.open_app`: Membuka aplikasi desktop berdasarkan nama / desktop entry.
- `desktop.open_url`: Membuka URL di browser default.
- `desktop.open_file`: Membuka file dengan aplikasi terkait (`xdg-open` / GIO).
- `desktop.open_dir`: Membuka folder di file manager.
- `desktop.launch_terminal`: Meluncurkan terminal di working directory target.
- `desktop.clipboard_read`: Membaca teks dari clipboard Wayland/X11.
- `desktop.clipboard_write`: Menulis teks ke clipboard.
- `desktop.set_env`: Mengatur environment variable untuk konteks eksekusi.
- `desktop.action`: Menjalankan aksi integrasi desktop standar.
- `desktop.dbus_call`: Memanggil method DBus session bus tingkat user.
- `desktop.banyux_app`: Membuka aplikasi ekosistem BANYUX (`app`: `banyux-files`, `banyux-rust-browser`, `banyux-browser`, `banyux-terminal`, `banyux-quick-action`) dengan argumen `target`.

### 3.7 System (8 Item)

- `system.info`: Informasi OS, host, kernel, dan arsitektur.
- `system.disk_space`: Membaca pemakaian disk dan persentase kapasitas di `path`.
- `system.memory`: Membaca penggunaan RAM sistem.
- `system.process_status`: Mengecek proses user yang sedang berjalan via `mukutistsh system process --filter <filter>` -> port `running` dan `matches`.
- `system.network_status`: Membaca status interface `/sys/class/net` secara offline -> port `online` dan `interfaces`.
- `system.http_request`: Request HTTP/HTTPS opsional (`method`: `GET`/`POST`/`PUT`/`PATCH`/`DELETE`, `url`, `auth_token`, `headers`, `timeout_secs`) -> port `response`, `status`, `error`.
- `system.file_permissions`: Memeriksa mode POSIX (`0755`) dan akses read/write/execute -> port `perms`.
- `system.read_env`: Membaca satu environment variable (`name`, `default_val`) -> port `value`.

### 3.8 Notifications (7 Item)

- `notify.desktop`: Mengirim notifikasi desktop (`title`, `body`, `urgency`, mendukung `{input}`).
- `notify.completed`: Notifikasi khusus status workflow selesai.
- `notify.failed`: Notifikasi khusus status workflow gagal.
- `notify.log`: Mencatat pesan ke panel log eksekusi.
- `notify.dialog`: Menampilkan dialog informasi/konfirmasi.
- `notify.save_report`: Menulis laporan eksekusi ke file (`path`, `append`).
- `notify.webhook`: Mengirim notifikasi ke webhook eksternal (`custom`, `discord`, `slack`, `telegram`, `ntfy`).

### 3.9 Plugin Eksternal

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

Mode ini dipakai ketika kamu membuat workflow dari awal dengan menggabungkan item-item node di canvas GTK4 atau menulis konfigurasi `.flow` secara terstruktur.

### Alur Kerja di Visual Editor

1. Buka BANYUX Flow (`banyux-flow`).
2. Di **Node Library (kiri)**, cari node lalu drag ke **Canvas (tengah)**.
3. Hubungkan output port satu node ke input port node berikutnya.
4. Klik node untuk mengisi **Params** di **Inspector (kanan)**.
5. Tekan `Validate` untuk cek tipe port & loop, `F6` (Debug) atau `F5` (Run) untuk eksekusi lewat MukutistSh, lalu `Ctrl+S` untuk menyimpan sebagai `.flow`.

Shortcut editor yang tersedia:
- `Ctrl+S`: Save workflow
- `Ctrl+Z` / `Ctrl+Y`: Undo / Redo
- `Ctrl+D`: Duplicate node terpilih
- `Ctrl+G`: Group node terpilih
- `Ctrl+A`: Select all
- `B`: Toggle breakpoint pada node terpilih
- `Delete`: Hapus node terpilih
- `F5` / `F6`: Run / Debug workflow

### Contoh Fungsi Item & Kodenya

#### A. File + Kondisi (`file.check_ext` -> `logic.if` -> `file.mkdir` -> `file.move`)

**Fungsi:** Memantau file baru di folder Downloads; jika file berakhiran `png`/`jpg`/`jpeg`/`webp`, buat folder tujuan, resize gambar ke max `1920x1080`, pindahkan, lalu kirim notifikasi desktop (mengikuti pola nyata di `examples/image-organizer.flow`).

Potongan JSON node dan koneksinya di dalam `.flow`:

```json
{
  "nodes": [
    {
      "id": "n1",
      "type_id": "trigger.file_created",
      "name": "Watch Downloads",
      "params": {
        "watch_dir": "~/Downloads",
        "pattern": "*"
      }
    },
    {
      "id": "n2",
      "type_id": "file.check_ext",
      "name": "Is Image?",
      "params": {
        "allowed": "png,jpg,jpeg,webp"
      }
    },
    {
      "id": "n3",
      "type_id": "logic.if",
      "name": "If Image",
      "params": {
        "operator": "truthy",
        "expected": ""
      }
    },
    {
      "id": "n4",
      "type_id": "file.mkdir",
      "name": "Ensure Sorted Folder",
      "params": {
        "path": "~/Pictures/FlowSorted"
      }
    },
    {
      "id": "n5",
      "type_id": "file.image_resize",
      "name": "Resize Copy (Max 1920)",
      "params": {
        "width": 1920,
        "height": 1080,
        "output": "/tmp/banyux_resized.png"
      }
    },
    {
      "id": "n6",
      "type_id": "file.move",
      "name": "Move Into Sorted",
      "params": {
        "destination": "~/Pictures/FlowSorted"
      }
    },
    {
      "id": "n7",
      "type_id": "notify.desktop",
      "name": "Notify Sorted",
      "params": {
        "title": "Image Organized",
        "body": "Organized downloaded image: {input}"
      }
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

Perhatikan placeholder `{input}` pada `notify.desktop`: teks itu otomatis diganti dengan output dari port `message` milik node sebelumnya (`n6`).

#### B. Node Script (`script.python`, `script.bash`, `script.node`, `script.rust`)

**Fungsi:** Menulis logika bebas saat node visual standar belum cukup. Semua input dari node sebelumnya masuk lewat objek terstruktur sesuai bahasa:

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

**Fungsi:** Menjalankan command `cargo check` tanpa merangkai string shell sembarangan, lalu bercabang berdasarkan `exit_code == 0` ke notifikasi desktop atau log error (`notify.log`):

```json
{
  "nodes": [
    { "id": "n1", "type_id": "trigger.manual", "name": "Run Build", "params": { "payload": "{}" } },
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

**Fungsi:** Membaca kondisi disk `/` dan memori lalu mengecek dua threshold sekaligus dengan `logic.compare` dan `logic.and` (pola `examples/system-check.flow`). Port output `percent` dihubungkan ke input `a` pada `logic.compare`, parameter `op: "gte"` dan `b_fallback: "90"` membandingkan angka tersebut, lalu hasil `result` digabung di `logic.and`.

---

## 5. Cara Penggunaan 2: Import, Export, dan Template `.flow`

Jika kamu sudah memiliki file `.flow` (dari rekan tim, backup, folder `examples/`, atau export dari MFlow Android), gunakan salah satu jalur berikut:

### A. Import Lewat GUI Editor

1. **Toolbar `Open`**: Klik **Open** di toolbar utama, pilih file `*.flow` melalui GTK FileDialog. Editor akan memvalidasi JSON schema dan memuat node serta posisi layout ke tab aktif (atau tab baru lewat action tab).
2. **Toolbar `Library`**: Klik **Library** untuk membuka daftar workflow yang tersimpan di direktori user:
   `~/.local/share/banyux-flow/workflows/`
   Menaruh file `.flow` di folder tersebut membuat workflow langsung muncul di jendela Library.

### B. Import & Export Lewat CLI

```bash
# Buka file .flow langsung di GUI editor
banyux-flow ~/Downloads/backup-automation.flow

# Ekspor seluruh contoh workflow bawaan ke folder pilihanmu untuk dipelajari atau diedit
banyux-flow export-examples ~/Documents/contoh-flows
```

### C. Checklist Keamanan Sebelum Run `.flow` Hasil Import

Karena `.flow` bisa berisi `script.*`, `script.exec_binary`, atau aksi destruktif seperti `file.delete` / `file.rmdir`:
1. Buka file `.flow` dulu di editor (jangan langsung `--autorun` untuk file dari sumber eksternal).
2. Klik **Validate** dan periksa node `script.*` maupun parameter path tujuan di Inspector.
3. Cek panel **Variables**: isi ulang variable yang `secret: true` karena file `.flow` yang di-export bersih umumnya sudah mengosongkan rahasia.

### D. Kompatibilitas `.flow` dengan MFlow (Android)

Keduanya memakai dasar JSON `schema_version = 1`, namun tidak semua node desktop ada di Android:
- **Bisa dipindahkan antar platform:** `trigger.manual`, `trigger.schedule`, `file.read`, `file.write`, `file.copy`, `file.delete`, `file.list_dir`, `file.hash`, `logic.if`, `logic.switch`, `logic.delay`, `logic.for_each`, `logic.stop`, `data.variable`, `data.set_var`, `data.get_var`, `data.json_parse`, `data.object_op`, `data.text_transform`, `data.regex`, `notify.webhook`.
- **Khusus BANYUX Flow Desktop (ditolak validator MFlow):** semua `script.*`, `desktop.*`, `system.*` (kecuali pola HTTP via `http.request` di MFlow), `trigger.file_*`, dan `file.image_resize` / `file.archive`.
- **Perbedaan interval `trigger.schedule`:** di Android `WorkManager` memaksa minimum `900` detik (15 menit), sedangkan di Linux desktop bisa lebih singkat saat memakai `watch-triggers`.

---

## 6. Cara Penggunaan 3: CLI Headless & Background Trigger

Untuk menjalankan workflow dari terminal, cron/systemd user, atau watcher event file tanpa membuka jendela editor:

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

# 7. Jalankan daemon trigger ringan untuk folder workflow tertentu (inotify / schedule)
banyux-flow watch-triggers ~/.local/share/banyux-flow/workflows
```
