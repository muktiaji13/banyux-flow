use crate::registry::NodeRegistry;
use crate::schema::{CanvasGroup, Connection, WorkflowDocument};

pub fn all_example_workflows() -> Vec<WorkflowDocument> {
    let reg = NodeRegistry::with_builtins();
    vec![
        build_system_check(&reg),
        build_image_organizer(&reg),
        build_download_cleaner(&reg),
        build_project_backup(&reg),
        build_automation_pipeline(&reg),
        build_webhook_alert(&reg),
        build_dbus_desktop_control(&reg),
        build_api_to_banyux_app(&reg),
        build_telegram_bot_example(&reg),
    ]
}

/// 14.5 System Check: Schedule -> Check Disk Space & Check Available Memory -> Compare Thresholds -> Notify User
pub fn build_system_check(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("System Check");
    doc.id = "wf_example_system_check".into();
    doc.category_group = "System & Maintenance".into();
    doc.description = "Checks root disk free percentage and available RAM, compares thresholds, and notifies the user.".into();

    let n_sched = make_node(reg, "trigger.schedule", "t_sched", "Schedule Check");
    let mut n_disk = make_node(reg, "system.disk_space", "n_disk", "Check Disk Space");
    n_disk
        .params
        .insert("mount_path".into(), serde_json::json!("/"));
    let n_mem = make_node(reg, "system.memory", "n_mem", "Check Available Memory");

    let mut n_cmp_disk = make_node(reg, "logic.compare", "n_cmp_disk", "Disk Free >= 10%");
    n_cmp_disk
        .params
        .insert("op".into(), serde_json::json!("gte"));
    n_cmp_disk
        .params
        .insert("b_fallback".into(), serde_json::json!("10"));

    let mut n_cmp_mem = make_node(reg, "logic.compare", "n_cmp_mem", "RAM Free >= 5%");
    n_cmp_mem
        .params
        .insert("op".into(), serde_json::json!("gte"));
    n_cmp_mem
        .params
        .insert("b_fallback".into(), serde_json::json!("5"));

    let n_and = make_node(reg, "logic.and", "n_and", "Both Healthy");
    let n_if = make_node(reg, "logic.if", "n_if", "Threshold Gate");

    let mut n_ok = make_node(reg, "notify.desktop", "n_ok", "Healthy Notification");
    n_ok.params
        .insert("title".into(), serde_json::json!("BANYUX System Check OK"));
    n_ok.params.insert(
        "body".into(),
        serde_json::json!("Disk and RAM thresholds are healthy."),
    );

    let mut n_warn = make_node(reg, "notify.desktop", "n_warn", "Low Resource Alert");
    n_warn
        .params
        .insert("title".into(), serde_json::json!("BANYUX Resource Warning"));
    n_warn.params.insert(
        "body".into(),
        serde_json::json!("Disk or RAM free space fell below threshold!"),
    );

    doc.nodes = vec![
        n_sched, n_disk, n_mem, n_cmp_disk, n_cmp_mem, n_and, n_if, n_ok, n_warn,
    ];
    doc.connections = vec![
        conn("c1", "t_sched", "trigger", "n_disk", "in"),
        conn("c2", "t_sched", "trigger", "n_mem", "in"),
        conn("c3", "n_disk", "free_pct", "n_cmp_disk", "a"),
        conn("c4", "n_mem", "avail_pct", "n_cmp_mem", "a"),
        conn("c5", "n_cmp_disk", "result", "n_and", "a"),
        conn("c6", "n_cmp_mem", "result", "n_and", "b"),
        conn("c7", "n_and", "result", "n_if", "value"),
        conn("c8", "n_if", "true_out", "n_ok", "message"),
        conn("c9", "n_if", "false_out", "n_warn", "message"),
    ];

    doc.set_position("t_sched", 48.0, 160.0);
    doc.set_position("n_disk", 288.0, 80.0);
    doc.set_position("n_mem", 288.0, 240.0);
    doc.set_position("n_cmp_disk", 528.0, 80.0);
    doc.set_position("n_cmp_mem", 528.0, 240.0);
    doc.set_position("n_and", 768.0, 160.0);
    doc.set_position("n_if", 992.0, 160.0);
    doc.set_position("n_ok", 1232.0, 80.0);
    doc.set_position("n_warn", 1232.0, 256.0);
    doc.layout.groups.push(CanvasGroup {
        id: "grp_probes".into(),
        title: "Resource Probes".into(),
        x: 264.0,
        y: 44.0,
        width: 488.0,
        height: 320.0,
        color_hex: "#1E3A8A".into(),
    });
    doc
}

/// 14.1 Image Organizer: File Created -> Check Extension -> If -> Resize Image -> Move to Pictures -> Notification
pub fn build_image_organizer(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("Image Organizer");
    doc.id = "wf_example_image_organizer".into();
    doc.category_group = "File Automation".into();
    doc.description = "Watches incoming images, verifies extension, resizes via MukutistSh native image engine, moves to Pictures, and notifies.".into();

    let mut n_trig = make_node(reg, "trigger.file_created", "t_file", "File Created");
    n_trig.params.insert(
        "watch_dir".into(),
        serde_json::json!("~/.local/share/banyux-flow/inbox"),
    );

    let mut n_ext = make_node(reg, "file.check_ext", "n_ext", "Check Image Extension");
    n_ext
        .params
        .insert("allowed".into(), serde_json::json!("png,jpg,jpeg,webp"));

    let n_if = make_node(reg, "logic.if", "n_if", "Is Image?");

    let mut n_mkdir = make_node(reg, "file.mkdir", "n_mkdir", "Ensure Pictures Folder");
    n_mkdir.params.insert(
        "path".into(),
        serde_json::json!("~/.local/share/banyux-flow/pictures"),
    );

    let mut n_resize = make_node(
        reg,
        "file.image_resize",
        "n_resize",
        "Resize Image (1280px)",
    );
    n_resize
        .params
        .insert("width".into(), serde_json::json!(1280.0));

    let mut n_move = make_node(reg, "file.move", "n_move", "Move to Pictures");
    n_move.params.insert(
        "destination".into(),
        serde_json::json!("~/.local/share/banyux-flow/pictures"),
    );
    n_move
        .params
        .insert("overwrite".into(), serde_json::json!(true));

    let mut n_notify = make_node(reg, "notify.desktop", "n_notify", "Image Organized Notice");
    n_notify
        .params
        .insert("title".into(), serde_json::json!("Image Organized"));
    n_notify.params.insert(
        "body".into(),
        serde_json::json!("Saved resized image: {input}"),
    );

    doc.nodes = vec![n_trig, n_ext, n_if, n_mkdir, n_resize, n_move, n_notify];
    doc.connections = vec![
        conn("c1", "t_file", "file", "n_ext", "file"),
        conn("c2", "n_ext", "matches", "n_if", "value"),
        conn("c3", "n_if", "true_out", "n_mkdir", "in"),
        conn("c4", "n_ext", "file", "n_resize", "file"),
        conn("c4_gate", "n_if", "true_out", "n_resize", "in"),
        conn("c5", "n_mkdir", "dir", "n_move", "dest"),
        conn("c6", "n_resize", "image", "n_move", "file"),
        conn("c7", "n_move", "moved", "n_notify", "message"),
    ];

    doc.set_position("t_file", 48.0, 128.0);
    doc.set_position("n_ext", 288.0, 128.0);
    doc.set_position("n_if", 528.0, 128.0);
    doc.set_position("n_mkdir", 768.0, 64.0);
    doc.set_position("n_resize", 768.0, 224.0);
    doc.set_position("n_move", 1024.0, 144.0);
    doc.set_position("n_notify", 1264.0, 144.0);
    doc
}

/// 14.2 Download Folder Cleaner: Schedule -> List Downloads -> Filter by Extension -> Create Category Folder -> Move Files -> Save Report
pub fn build_download_cleaner(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("Download Folder Cleaner");
    doc.id = "wf_example_download_cleaner".into();
    doc.category_group = "File Automation".into();
    doc.description = "Scans a downloads directory on schedule, filters document/archive files, organizes them into a category folder, and writes an audit report.".into();

    let n_sched = make_node(reg, "trigger.schedule", "t_sched", "Hourly Schedule");
    let mut n_list = make_node(reg, "file.list_dir", "n_list", "List Downloads");
    n_list
        .params
        .insert("directory".into(), serde_json::json!("~/Downloads"));

    let mut n_filter = make_node(
        reg,
        "file.filter",
        "n_filter",
        "Filter Documents & Archives",
    );
    n_filter
        .params
        .insert("extensions".into(), serde_json::json!("pdf,txt,md,zip,csv"));

    let mut n_mkdir = make_node(reg, "file.mkdir", "n_mkdir", "Create Organized Folder");
    n_mkdir
        .params
        .insert("path".into(), serde_json::json!("~/Downloads/Organized"));

    let mut n_move = make_node(reg, "file.move", "n_move", "Move Matched Files");
    n_move.params.insert(
        "destination".into(),
        serde_json::json!("~/Downloads/Organized"),
    );
    n_move
        .params
        .insert("overwrite".into(), serde_json::json!(true));

    let mut n_report = make_node(reg, "notify.save_report", "n_report", "Save Cleanup Report");
    n_report.params.insert(
        "output_path".into(),
        serde_json::json!("~/.local/share/banyux-flow/reports/cleanup-report.json"),
    );

    doc.nodes = vec![n_sched, n_list, n_filter, n_mkdir, n_move, n_report];
    doc.connections = vec![
        conn("c1", "t_sched", "trigger", "n_list", "in"),
        conn("c2", "n_list", "files", "n_filter", "files"),
        conn("c3", "t_sched", "trigger", "n_mkdir", "in"),
        conn("c4", "n_filter", "matched", "n_move", "file"),
        conn("c5", "n_mkdir", "dir", "n_move", "dest"),
        conn("c6", "n_move", "moved", "n_report", "data"),
    ];

    doc.set_position("t_sched", 48.0, 144.0);
    doc.set_position("n_list", 288.0, 96.0);
    doc.set_position("n_mkdir", 288.0, 256.0);
    doc.set_position("n_filter", 528.0, 96.0);
    doc.set_position("n_move", 784.0, 160.0);
    doc.set_position("n_report", 1040.0, 160.0);
    doc
}

/// 14.3 Project Backup: Manual Run -> Create Backup Dir -> Archive (mukutistsh compress) -> Generate Hash -> Copy -> Check Exists -> Notification
pub fn build_project_backup(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("Project Backup");
    doc.id = "wf_example_project_backup".into();
    doc.category_group = "Developer & Backup".into();
    doc.description = "Archives a project folder using MukutistSh compress, computes SHA-256 digest, copies to backup vault, verifies existence, and notifies.".into();

    let n_trig = make_node(reg, "trigger.manual", "t_manual", "Manual Run");

    let mut n_mkdir = make_node(reg, "file.mkdir", "n_mkdir", "Ensure Backup Vault");
    n_mkdir.params.insert(
        "path".into(),
        serde_json::json!("~/.local/share/banyux-flow/backups"),
    );

    let mut n_arch = make_node(reg, "file.archive", "n_arch", "Archive Project (.zip)");
    n_arch
        .params
        .insert("source".into(), serde_json::json!("."));
    n_arch.params.insert(
        "output".into(),
        serde_json::json!("~/.local/share/banyux-flow/backups/project-stage.zip"),
    );

    let mut n_hash = make_node(reg, "file.hash", "n_hash", "Compute SHA-256");
    n_hash
        .params
        .insert("algo".into(), serde_json::json!("sha256"));

    let mut n_copy = make_node(reg, "file.copy", "n_copy", "Copy to Backup Vault");
    n_copy.params.insert(
        "destination".into(),
        serde_json::json!("~/.local/share/banyux-flow/backups/project-backup.zip"),
    );
    n_copy
        .params
        .insert("overwrite".into(), serde_json::json!(true));

    let n_verify = make_node(reg, "file.exists", "n_verify", "Verify Backup Exists");
    let mut n_done = make_node(reg, "notify.completed", "n_done", "Backup Verified");
    n_done.params.insert(
        "summary_msg".into(),
        serde_json::json!("Backup archived, hashed, and verified"),
    );

    doc.nodes = vec![n_trig, n_mkdir, n_arch, n_hash, n_copy, n_verify, n_done];
    doc.connections = vec![
        conn("c1", "t_manual", "trigger", "n_mkdir", "in"),
        conn("c2", "t_manual", "trigger", "n_arch", "in"),
        conn("c3", "n_arch", "archive", "n_hash", "file"),
        conn("c4", "n_hash", "file", "n_copy", "file"),
        conn("c5", "n_copy", "file", "n_verify", "file"),
        conn("c6", "n_verify", "file", "n_done", "result"),
    ];

    doc.set_position("t_manual", 48.0, 144.0);
    doc.set_position("n_mkdir", 288.0, 64.0);
    doc.set_position("n_arch", 288.0, 208.0);
    doc.set_position("n_hash", 528.0, 208.0);
    doc.set_position("n_copy", 768.0, 208.0);
    doc.set_position("n_verify", 1008.0, 208.0);
    doc.set_position("n_done", 1248.0, 208.0);
    doc
}

/// 14.4 Build Automation: Manual Run -> Run Build Executable -> Compare Exit Code == 0 -> If True: Notify / If False: Save Error Report
pub fn build_automation_pipeline(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("Build Automation");
    doc.id = "wf_example_build_automation".into();
    doc.category_group = "Developer & Backup".into();
    doc.description = "Runs a build command directly, checks exit code == 0, notifies on clean build, or saves a structured error report on failure.".into();

    let n_trig = make_node(reg, "trigger.manual", "t_manual", "Manual Run");

    let mut n_exec = make_node(reg, "script.exec_binary", "n_exec", "Run Build Command");
    n_exec
        .params
        .insert("executable".into(), serde_json::json!("/usr/bin/cargo"));
    n_exec
        .params
        .insert("args_json".into(), serde_json::json!("[\"--version\"]"));
    n_exec
        .params
        .insert("fail_on_nonzero".into(), serde_json::json!(false));

    let mut n_check = make_node(reg, "logic.if", "n_check", "Exit Code == 0?");
    n_check
        .params
        .insert("operator".into(), serde_json::json!("eq"));
    n_check
        .params
        .insert("expected".into(), serde_json::json!("0"));

    let mut n_pass = make_node(reg, "notify.desktop", "n_pass", "Build Succeeded");
    n_pass
        .params
        .insert("title".into(), serde_json::json!("Build Passed"));
    n_pass.params.insert(
        "body".into(),
        serde_json::json!("Build command exited cleanly (0)."),
    );

    let mut n_err_rep = make_node(
        reg,
        "notify.save_report",
        "n_err_rep",
        "Save Build Error Report",
    );
    n_err_rep.params.insert(
        "output_path".into(),
        serde_json::json!("~/.local/share/banyux-flow/reports/build-error-report.json"),
    );

    doc.nodes = vec![n_trig, n_exec, n_check, n_pass, n_err_rep];
    doc.connections = vec![
        conn("c1", "t_manual", "trigger", "n_exec", "in"),
        conn("c2", "n_exec", "exit_code", "n_check", "value"),
        conn("c3", "n_check", "true_out", "n_pass", "message"),
        conn("c4", "n_check", "false_out", "n_err_rep", "data"),
    ];

    doc.set_position("t_manual", 48.0, 160.0);
    doc.set_position("n_exec", 288.0, 160.0);
    doc.set_position("n_check", 544.0, 160.0);
    doc.set_position("n_pass", 800.0, 80.0);
    doc.set_position("n_err_rep", 800.0, 240.0);
    doc
}

/// 14.6 Webhook Alert: Manual Run -> Check Disk Space -> Compare < 15% -> If Low -> Webhook Alert + Healthy Notice
pub fn build_webhook_alert(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("Webhook Disk Alert");
    doc.id = "wf_example_webhook_alert".into();
    doc.category_group = "Integrations & Webhooks".into();
    doc.description = "Checks free disk percentage and sends a Discord/Slack/Telegram webhook alert if disk space drops below 15%.".into();

    let n_trig = make_node(reg, "trigger.manual", "t_manual", "Manual Run");
    let mut n_disk = make_node(reg, "system.disk_space", "n_disk", "Check Root Disk");
    n_disk
        .params
        .insert("mount_path".into(), serde_json::json!("/"));

    let mut n_cmp = make_node(reg, "logic.compare", "n_cmp", "Free Disk < 15%");
    n_cmp.params.insert("op".into(), serde_json::json!("lt"));
    n_cmp
        .params
        .insert("b_fallback".into(), serde_json::json!("15"));

    let n_if = make_node(reg, "logic.if", "n_if", "Disk Low?");

    let mut n_hook = make_node(reg, "notify.webhook", "n_hook", "Send Webhook Alert");
    n_hook
        .params
        .insert("preset".into(), serde_json::json!("discord"));
    n_hook.params.insert(
        "url".into(),
        serde_json::json!("https://discord.com/api/webhooks/YOUR_ID/YOUR_TOKEN"),
    );
    n_hook.params.insert(
        "message".into(),
        serde_json::json!("Low disk space warning on BANYUX host: {input}"),
    );

    let mut n_ok = make_node(reg, "notify.desktop", "n_ok", "Disk Healthy Notice");
    n_ok.params
        .insert("title".into(), serde_json::json!("Disk Space Healthy"));
    n_ok.params.insert(
        "body".into(),
        serde_json::json!("Root filesystem free space is above 15% threshold."),
    );

    doc.nodes = vec![n_trig, n_disk, n_cmp, n_if, n_hook, n_ok];
    doc.connections = vec![
        conn("c1", "t_manual", "trigger", "n_disk", "in"),
        conn("c2", "n_disk", "free_pct", "n_cmp", "a"),
        conn("c3", "n_cmp", "result", "n_if", "value"),
        conn("c4", "n_if", "true_out", "n_hook", "message"),
        conn("c5", "n_if", "false_out", "n_ok", "message"),
    ];

    doc.set_position("t_manual", 48.0, 160.0);
    doc.set_position("n_disk", 288.0, 160.0);
    doc.set_position("n_cmp", 528.0, 160.0);
    doc.set_position("n_if", 768.0, 160.0);
    doc.set_position("n_hook", 1024.0, 80.0);
    doc.set_position("n_ok", 1024.0, 240.0);
    doc
}

/// 14.7 Linux D-Bus Desktop Controller: Manual Run -> D-Bus Method Call -> Log Reply
pub fn build_dbus_desktop_control(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("Linux D-Bus Desktop Control");
    doc.id = "wf_example_dbus_desktop_control".into();
    doc.category_group = "Integrations & Desktop".into();
    doc.description = "Communicates with Linux desktop services or MPRIS media players safely over D-Bus without shell string interpolation.".into();

    let n_trig = make_node(reg, "trigger.manual", "t_manual", "Manual Run");
    let mut n_dbus = make_node(reg, "desktop.dbus_call", "n_dbus", "Query Session D-Bus");
    n_dbus
        .params
        .insert("bus".into(), serde_json::json!("session"));
    n_dbus.params.insert(
        "destination".into(),
        serde_json::json!("org.freedesktop.DBus"),
    );
    n_dbus.params.insert(
        "object_path".into(),
        serde_json::json!("/org/freedesktop/DBus"),
    );
    n_dbus.params.insert(
        "method".into(),
        serde_json::json!("org.freedesktop.DBus.GetId"),
    );
    n_dbus
        .params
        .insert("args_json".into(), serde_json::json!("[]"));

    let mut n_log = make_node(reg, "notify.log", "n_log", "Log D-Bus Response");
    n_log
        .params
        .insert("level".into(), serde_json::json!("info"));
    n_log.params.insert(
        "message".into(),
        serde_json::json!("D-Bus response: {input}"),
    );

    doc.nodes = vec![n_trig, n_dbus, n_log];
    doc.connections = vec![
        conn("c1", "t_manual", "trigger", "n_dbus", "in"),
        conn("c2", "n_dbus", "result", "n_log", "data"),
    ];

    doc.set_position("t_manual", 48.0, 160.0);
    doc.set_position("n_dbus", 304.0, 160.0);
    doc.set_position("n_log", 560.0, 160.0);
    doc
}

/// 14.8 API Fetch & Open in BANYUX App: Manual Run -> HTTP Request -> Save Report -> Open with BANYUX Files
pub fn build_api_to_banyux_app(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("API Report & Open in BANYUX App");
    doc.id = "wf_example_api_banyux_app".into();
    doc.category_group = "Integrations & Webhooks".into();
    doc.description = "Fetches JSON from a REST API, saves a local execution report, and opens it directly in BANYUX File Manager.".into();

    let n_trig = make_node(reg, "trigger.manual", "t_manual", "Manual Run");
    let mut n_http = make_node(reg, "system.http_request", "n_http", "Fetch API JSON");
    n_http
        .params
        .insert("method".into(), serde_json::json!("GET"));
    n_http.params.insert(
        "url".into(),
        serde_json::json!("https://api.github.com/repos/muktiaji13/banyux-flow"),
    );
    n_http.params.insert(
        "headers".into(),
        serde_json::json!("{\"Accept\":\"application/vnd.github+json\"}"),
    );

    let mut n_rep = make_node(reg, "notify.save_report", "n_rep", "Save API Report");
    n_rep.params.insert(
        "output_path".into(),
        serde_json::json!("~/.local/share/banyux-flow/reports/github-api-report.json"),
    );
    n_rep
        .params
        .insert("format".into(), serde_json::json!("json"));

    let mut n_open = make_node(
        reg,
        "desktop.banyux_app",
        "n_open",
        "Reveal in BANYUX Files",
    );
    n_open
        .params
        .insert("app".into(), serde_json::json!("banyux-files"));

    doc.nodes = vec![n_trig, n_http, n_rep, n_open];
    doc.connections = vec![
        conn("c1", "t_manual", "trigger", "n_http", "body"),
        conn("c2", "n_http", "response", "n_rep", "data"),
        conn("c3", "n_rep", "report_file", "n_open", "target"),
    ];

    doc.set_position("t_manual", 48.0, 160.0);
    doc.set_position("n_http", 304.0, 160.0);
    doc.set_position("n_rep", 560.0, 160.0);
    doc.set_position("n_open", 816.0, 160.0);
    doc
}

/// 14.9 Telegram Bot Echo & Command Responder: Telegram Trigger -> Send Message Reply
pub fn build_telegram_bot_example(reg: &NodeRegistry) -> WorkflowDocument {
    let mut doc = WorkflowDocument::new_empty("Telegram Bot Responder");
    doc.id = "wf_example_telegram_bot".into();
    doc.category_group = "Telegram Bot".into();
    doc.description = "Listens for incoming Telegram bot messages and sends an automated reply using your secret BotFather token."
        .into();

    doc.variables.insert(
        "telegram_bot_token".into(),
        crate::schema::WorkflowVariable {
            value: serde_json::json!(""),
            secret: true,
            description: "Telegram Bot Token dari @BotFather".into(),
        },
    );

    let mut n1 = make_node(reg, "trigger.telegram_message", "n1", "On Telegram Chat");
    n1.params.insert(
        "bot_token".into(),
        serde_json::json!("{{vars.telegram_bot_token}}"),
    );
    n1.params
        .insert("sample_text".into(), serde_json::json!("/status"));

    let mut n2 = make_node(reg, "telegram.send_message", "n2", "Reply via Bot");
    n2.params.insert(
        "bot_token".into(),
        serde_json::json!("{{vars.telegram_bot_token}}"),
    );
    n2.params
        .insert("chat_id".into(), serde_json::json!("{{n1.chat_id}}"));
    n2.params.insert(
        "text".into(),
        serde_json::json!("BANYUX Bot aktif! Pesan diterima: {{n1.text}}"),
    );

    doc.nodes = vec![n1, n2];
    doc.connections = vec![conn("c1", "n1", "trigger", "n2", "in")];
    doc.set_position("n1", 80.0, 144.0);
    doc.set_position("n2", 384.0, 144.0);
    doc
}

fn make_node(
    reg: &NodeRegistry,
    type_id: &str,
    id: &str,
    custom_name: &str,
) -> crate::schema::NodeInstance {
    let mut node =
        reg.instantiate(type_id, id.to_string())
            .unwrap_or_else(|| crate::schema::NodeInstance {
                id: id.into(),
                type_id: type_id.into(),
                name: custom_name.into(),
                params: Default::default(),
                continue_on_error: false,
                timeout_secs: None,
                retry_count: 0,
                notes: String::new(),
            });
    node.name = custom_name.to_string();
    node
}

fn conn(id: &str, from_node: &str, from_port: &str, to_node: &str, to_port: &str) -> Connection {
    Connection {
        id: id.into(),
        from_node: from_node.into(),
        from_port: from_port.into(),
        to_node: to_node.into(),
        to_port: to_port.into(),
    }
}
