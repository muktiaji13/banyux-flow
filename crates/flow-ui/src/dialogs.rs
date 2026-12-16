use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    Align, ApplicationWindow, Box as GtkBox, Button, CheckButton, Entry, Label, Orientation,
    ScrolledWindow, SpinButton, TextView, ToggleButton, Window, WrapMode,
};

use flow_core::config::{default_config_path, default_data_dir, FlowAppConfig};
use flow_core::schema::WorkflowDocument;
use flow_core::templates::all_example_workflows;
use flow_runtime::discovery::{
    discover_mukutistsh, install_mukutistsh_via_cargo, install_user_local_mukutistsh, RuntimeInfo,
    RuntimeStatus,
};
use flow_runtime::store::FlowSqliteStore;

pub fn show_mkti_preview_dialog(parent: &ApplicationWindow, title: &str, mkti_code: &str) {
    let win = Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(format!("Generated MukutistSh (.mkti) - {title}"))
        .default_width(720)
        .default_height(480)
        .build();

    let root = GtkBox::new(Orientation::Vertical, 8);
    root.set_margin_top(10);
    root.set_margin_bottom(10);
    root.set_margin_start(10);
    root.set_margin_end(10);

    let note = Label::new(Some(
        "Reproducible MukutistSh artifact compiled from the .flow graph. MukutistSh executes this script directly.",
    ));
    note.add_css_class("flow-muted");
    note.set_halign(Align::Start);
    root.append(&note);

    let tv = TextView::new();
    tv.set_editable(false);
    tv.set_monospace(true);
    tv.set_wrap_mode(WrapMode::None);
    tv.add_css_class("flow-log-view");
    tv.buffer().set_text(mkti_code);

    let sc = ScrolledWindow::new();
    sc.set_vexpand(true);
    sc.set_hexpand(true);
    sc.set_child(Some(&tv));
    root.append(&sc);

    let close_btn = Button::with_label("Close");
    close_btn.set_halign(Align::End);
    let win_cl = win.clone();
    close_btn.connect_clicked(move |_| {
        win_cl.close();
    });
    root.append(&close_btn);

    win.set_child(Some(&root));
    win.present();
}

pub fn show_runtime_setup_dialog<F>(
    parent: &ApplicationWindow,
    current_cfg: &FlowAppConfig,
    current_status: &RuntimeStatus,
    on_updated: F,
) where
    F: Fn(FlowAppConfig, RuntimeStatus) + 'static,
{
    let win = Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("MukutistSh Runtime Setup & Diagnostics")
        .default_width(620)
        .default_height(420)
        .build();

    let root = GtkBox::new(Orientation::Vertical, 10);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let hdr = Label::new(Some("PRIMARY WORKFLOW RUNTIME: MUKUTISTSH"));
    hdr.add_css_class("flow-section-title");
    hdr.set_halign(Align::Start);
    root.append(&hdr);

    let desc = Label::new(Some(
        "BANYUX Flow checks automatically whether MukutistSh is already installed (~/.cargo/bin, ~/.local/bin, or PATH). If missing, click 'Install via Cargo (crates.io)' to download and build `mukutistsh` directly via Cargo without root/sudo or GitHub binary downloads, or continue in Editor-Only mode.",
    ));
    desc.add_css_class("flow-muted");
    desc.set_wrap(true);
    desc.set_halign(Align::Start);
    desc.set_xalign(0.0);
    root.append(&desc);

    let status_card = GtkBox::new(Orientation::Vertical, 4);
    status_card.add_css_class("flow-card");
    let status_lbl = Label::new(Some(&format!(
        "Detected Status: {}",
        current_status.summary_line()
    )));
    status_lbl.set_halign(Align::Start);
    status_lbl.set_wrap(true);
    status_card.append(&status_lbl);

    if let RuntimeStatus::Ready(info) = current_status {
        let sub_lbl = Label::new(Some(&format!(
            "SHA-256: {}\nHost Sub-Runtimes: {}",
            info.sha256,
            info.detected_subruntimes.join(", ")
        )));
        sub_lbl.add_css_class("flow-muted");
        sub_lbl.set_halign(Align::Start);
        sub_lbl.set_wrap(true);
        sub_lbl.set_selectable(true);
        status_card.append(&sub_lbl);
    }
    root.append(&status_card);

    let path_lbl = Label::new(Some(
        "Custom MukutistSh Binary or Source Repo Path (optional):",
    ));
    path_lbl.set_halign(Align::Start);
    root.append(&path_lbl);

    let path_entry = Entry::new();
    path_entry.set_text(&current_cfg.mukutistsh_path);
    path_entry.set_placeholder_text(Some(
        "Leave empty for automatic discovery (~/.local/bin/mukutistsh or PATH)",
    ));
    root.append(&path_entry);

    let editor_only_chk = CheckButton::with_label(
        "Editor-Only Mode (edit, save, and validate .flow files without running workflows)",
    );
    editor_only_chk.set_active(current_cfg.editor_only_mode);
    root.append(&editor_only_chk);

    let feedback_lbl = Label::new(Some(""));
    feedback_lbl.add_css_class("flow-muted");
    feedback_lbl.set_halign(Align::Start);
    feedback_lbl.set_wrap(true);
    root.append(&feedback_lbl);

    let btn_row = GtkBox::new(Orientation::Horizontal, 8);
    btn_row.set_halign(Align::End);

    let already_ready = current_status.is_ready();
    let detect_btn = Button::with_label("Re-Detect Runtime");
    let install_btn = Button::with_label(if already_ready {
        "Update via Cargo (crates.io)"
    } else {
        "Install via Cargo (crates.io)"
    });
    install_btn.add_css_class("flow-btn-cyan");
    let save_btn = Button::with_label("Apply & Save");
    save_btn.add_css_class("flow-btn-primary");
    let close_btn = Button::with_label("Cancel");

    btn_row.append(&detect_btn);
    btn_row.append(&install_btn);
    btn_row.append(&save_btn);
    btn_row.append(&close_btn);
    root.append(&btn_row);

    let cb_rc = Rc::new(on_updated);
    let cfg_base = current_cfg.clone();

    {
        let pe = path_entry.clone();
        let sl = status_lbl.clone();
        let fl = feedback_lbl.clone();
        detect_btn.connect_clicked(move |_| {
            let txt = pe.text().to_string();
            let opt = if txt.trim().is_empty() {
                None
            } else {
                Some(txt.as_str())
            };
            let st = discover_mukutistsh(opt);
            sl.set_text(&format!("Detected Status: {}", st.summary_line()));
            fl.set_text(if st.is_ready() {
                "MukutistSh is already installed and ready."
            } else {
                "MukutistSh not detected yet. Click 'Install via Cargo (crates.io)' or enable Editor-Only Mode."
            });
        });
    }

    {
        let pe = path_entry.clone();
        let sl = status_lbl.clone();
        let fl = feedback_lbl.clone();
        let ib = install_btn.clone();
        install_btn.connect_clicked(move |_| {
            let raw_hint = pe.text().trim().to_string();
            ib.set_sensitive(false);
            fl.set_text(
                "Running `cargo install mukutistsh` from crates.io in background (no sudo, please wait)...",
            );

            let (tx, rx) = std::sync::mpsc::channel::<Result<RuntimeInfo, String>>();
            let force_cargo = already_ready;
            std::thread::spawn(move || {
                let res = if !raw_hint.is_empty() && Path::new(&raw_hint).exists() {
                    install_user_local_mukutistsh(
                        Some(Path::new(&raw_hint)),
                        &default_data_dir(),
                        true,
                    )
                } else {
                    install_mukutistsh_via_cargo(&default_data_dir(), force_cargo)
                };
                let _ = tx.send(res);
            });

            let pe_done = pe.clone();
            let sl_done = sl.clone();
            let fl_done = fl.clone();
            let ib_done = ib.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                match rx.try_recv() {
                    Ok(Ok(info)) => {
                        pe_done.set_text(&info.path.to_string_lossy());
                        sl_done.set_text(&format!(
                            "Detected Status: MukutistSh v{} ({})",
                            info.version,
                            info.path.display()
                        ));
                        fl_done.set_text(
                            "MukutistSh is ready via Cargo! Click 'Apply & Save' to use it.",
                        );
                        ib_done.set_sensitive(true);
                        gtk4::glib::ControlFlow::Break
                    }
                    Ok(Err(err)) => {
                        fl_done.set_text(&format!("Cargo install error: {err}"));
                        ib_done.set_sensitive(true);
                        gtk4::glib::ControlFlow::Break
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        ib_done.set_sensitive(true);
                        gtk4::glib::ControlFlow::Break
                    }
                }
            });
        });
    }

    {
        let pe = path_entry.clone();
        let eo = editor_only_chk.clone();
        let cb = Rc::clone(&cb_rc);
        let win_cl = win.clone();
        save_btn.connect_clicked(move |_| {
            let mut next_cfg = cfg_base.clone();
            next_cfg.mukutistsh_path = pe.text().trim().to_string();
            next_cfg.editor_only_mode = eo.is_active();
            let _ = next_cfg.save_to_path(&default_config_path());
            let opt = if next_cfg.mukutistsh_path.is_empty() {
                None
            } else {
                Some(next_cfg.mukutistsh_path.as_str())
            };
            let next_st = discover_mukutistsh(opt);
            cb(next_cfg, next_st);
            win_cl.close();
        });
    }

    {
        let win_cl = win.clone();
        close_btn.connect_clicked(move |_| {
            win_cl.close();
        });
    }

    win.set_child(Some(&root));
    win.present();
}

pub fn show_workflow_library_dialog<F>(
    parent: &ApplicationWindow,
    library_dir: &Path,
    store: Option<&FlowSqliteStore>,
    on_open_workflow: F,
) where
    F: Fn(WorkflowDocument, Option<PathBuf>) + 'static,
{
    let win = Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("BANYUX Flow - Workflow Library & Templates")
        .default_width(740)
        .default_height(500)
        .build();

    let root = GtkBox::new(Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let search_entry = Entry::new();
    search_entry.set_placeholder_text(Some("Search saved workflows and built-in templates..."));
    root.append(&search_entry);

    let sc = ScrolledWindow::new();
    sc.set_vexpand(true);
    sc.set_hexpand(true);
    let list_box = GtkBox::new(Orientation::Vertical, 6);
    sc.set_child(Some(&list_box));
    root.append(&sc);

    let cb_rc = Rc::new(on_open_workflow);
    let lib_dir = library_dir.to_path_buf();
    let db_entries = store
        .and_then(|s| s.list_workflows().ok())
        .unwrap_or_default();

    let populate = {
        let list_box = list_box.clone();
        let cb_rc = Rc::clone(&cb_rc);
        let win_ref = win.clone();
        move |query: &str| {
            while let Some(c) = list_box.first_child() {
                list_box.remove(&c);
            }
            let q = query.trim().to_ascii_lowercase();

            // 1. Saved .flow files in user library directory + SQLite metadata
            let saved_hdr = Label::new(Some("SAVED USER WORKFLOWS"));
            saved_hdr.add_css_class("flow-section-title");
            saved_hdr.set_halign(Align::Start);
            list_box.append(&saved_hdr);

            let mut saved_files: Vec<PathBuf> = Vec::new();
            if let Ok(rd) = fs::read_dir(&lib_dir) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("flow") {
                        saved_files.push(p);
                    }
                }
            }
            for meta in &db_entries {
                let p = PathBuf::from(&meta.file_path);
                if p.is_file() && !saved_files.contains(&p) {
                    saved_files.push(p);
                }
            }
            saved_files.sort();

            let mut shown_saved = 0usize;
            for path in saved_files {
                if let Ok(doc) = WorkflowDocument::load_from_path(&path) {
                    if !q.is_empty()
                        && !doc.name.to_ascii_lowercase().contains(&q)
                        && !doc.category_group.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    shown_saved += 1;
                    let card = GtkBox::new(Orientation::Horizontal, 8);
                    card.add_css_class("flow-card");
                    let info = Label::new(Some(&format!(
                        "[{}] {} ({} nodes) · {}\n{}",
                        doc.category_group,
                        doc.name,
                        doc.nodes.len(),
                        if doc.enabled { "Enabled" } else { "Disabled" },
                        path.display()
                    )));
                    info.set_halign(Align::Start);
                    info.set_hexpand(true);
                    info.set_xalign(0.0);
                    card.append(&info);

                    let open_btn = Button::with_label("Open");
                    open_btn.add_css_class("flow-btn-primary");
                    {
                        let cb = Rc::clone(&cb_rc);
                        let doc_cl = doc.clone();
                        let path_cl = path.clone();
                        let w = win_ref.clone();
                        open_btn.connect_clicked(move |_| {
                            cb(doc_cl.clone(), Some(path_cl.clone()));
                            w.close();
                        });
                    }
                    card.append(&open_btn);

                    let dup_btn = Button::with_label("Duplicate");
                    {
                        let cb = Rc::clone(&cb_rc);
                        let mut dup_doc = doc.clone();
                        dup_doc.id = format!("{}_copy", doc.id);
                        dup_doc.name = format!("{} (Copy)", doc.name);
                        let w = win_ref.clone();
                        dup_btn.connect_clicked(move |_| {
                            cb(dup_doc.clone(), None);
                            w.close();
                        });
                    }
                    card.append(&dup_btn);
                    list_box.append(&card);
                }
            }
            if shown_saved == 0 {
                let none_lbl = Label::new(Some(
                    "No saved workflows matching filter in ~/.local/share/banyux-flow/workflows.",
                ));
                none_lbl.add_css_class("flow-muted");
                none_lbl.set_halign(Align::Start);
                list_box.append(&none_lbl);
            }

            // 2. Built-in Verified Example Templates
            let tpl_hdr = Label::new(Some("BUILT-IN WORKING TEMPLATES"));
            tpl_hdr.add_css_class("flow-section-title");
            tpl_hdr.set_halign(Align::Start);
            tpl_hdr.set_margin_top(10);
            list_box.append(&tpl_hdr);

            for tpl in all_example_workflows() {
                if !q.is_empty()
                    && !tpl.name.to_ascii_lowercase().contains(&q)
                    && !tpl.description.to_ascii_lowercase().contains(&q)
                    && !tpl.category_group.to_ascii_lowercase().contains(&q)
                {
                    continue;
                }
                let card = GtkBox::new(Orientation::Horizontal, 8);
                card.add_css_class("flow-card");
                let info = Label::new(Some(&format!(
                    "[{}] {} ({} nodes)\n{}",
                    tpl.category_group,
                    tpl.name,
                    tpl.nodes.len(),
                    tpl.description
                )));
                info.set_halign(Align::Start);
                info.set_hexpand(true);
                info.set_wrap(true);
                info.set_xalign(0.0);
                card.append(&info);

                let use_btn = Button::with_label("Load Template");
                use_btn.add_css_class("flow-btn-cyan");
                let cb = Rc::clone(&cb_rc);
                let w = win_ref.clone();
                use_btn.connect_clicked(move |_| {
                    cb(tpl.clone(), None);
                    w.close();
                });
                card.append(&use_btn);
                list_box.append(&card);
            }
        }
    };

    populate("");
    {
        let pop_fn = populate;
        search_entry.connect_changed(move |ent| {
            pop_fn(&ent.text());
        });
    }

    let close_btn = Button::with_label("Close");
    close_btn.set_halign(Align::End);
    let win_cl = win.clone();
    close_btn.connect_clicked(move |_| {
        win_cl.close();
    });
    root.append(&close_btn);

    win.set_child(Some(&root));
    win.present();
}

pub fn show_settings_dialog<F>(parent: &ApplicationWindow, current_cfg: &FlowAppConfig, on_saved: F)
where
    F: Fn(FlowAppConfig) + 'static,
{
    let win = Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("BANYUX Flow Settings")
        .default_width(480)
        .default_height(360)
        .build();

    let root = GtkBox::new(Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let snap_chk = CheckButton::with_label("Snap nodes to 16px canvas grid");
    snap_chk.set_active(current_cfg.snap_to_grid);
    root.append(&snap_chk);

    let map_chk = CheckButton::with_label("Show corner canvas Minimap");
    map_chk.set_active(current_cfg.show_minimap);
    root.append(&map_chk);

    let exec_chk = CheckButton::with_label("Show bottom Execution & Debugger panel on startup");
    exec_chk.set_active(current_cfg.show_execution_panel);
    root.append(&exec_chk);

    let t_row = GtkBox::new(Orientation::Horizontal, 8);
    let t_lbl = Label::new(Some("Default workflow timeout (seconds):"));
    t_lbl.set_hexpand(true);
    t_lbl.set_halign(Align::Start);
    let t_spin = SpinButton::with_range(5.0, 86_400.0, 5.0);
    t_spin.set_value(current_cfg.default_timeout_secs as f64);
    t_row.append(&t_lbl);
    t_row.append(&t_spin);
    root.append(&t_row);

    let p_lbl = Label::new(Some("External Plugin Directory:"));
    p_lbl.set_halign(Align::Start);
    root.append(&p_lbl);
    let p_entry = Entry::new();
    p_entry.set_text(&current_cfg.plugin_dir);
    root.append(&p_entry);

    let btn_row = GtkBox::new(Orientation::Horizontal, 8);
    btn_row.set_halign(Align::End);
    let save_btn = Button::with_label("Save Settings");
    save_btn.add_css_class("flow-btn-primary");
    let cancel_btn = Button::with_label("Cancel");
    btn_row.append(&cancel_btn);
    btn_row.append(&save_btn);
    root.append(&btn_row);

    let base = current_cfg.clone();
    let win_save = win.clone();
    save_btn.connect_clicked(move |_| {
        let mut next = base.clone();
        next.snap_to_grid = snap_chk.is_active();
        next.show_minimap = map_chk.is_active();
        next.show_execution_panel = exec_chk.is_active();
        next.default_timeout_secs = t_spin.value().max(5.0) as u64;
        next.plugin_dir = p_entry.text().trim().to_string();
        let _ = next.save_to_path(&default_config_path());
        on_saved(next);
        win_save.close();
    });

    let win_cancel = win.clone();
    cancel_btn.connect_clicked(move |_| {
        win_cancel.close();
    });

    win.set_child(Some(&root));
    win.present();
}

#[derive(Debug, Clone)]
pub struct TokenFieldSpec {
    pub var_name: String,
    pub description: String,
    pub current_value: String,
    pub is_telegram_token: bool,
}

pub fn show_workflow_tokens_dialog<F>(
    parent: &ApplicationWindow,
    workflow_name: &str,
    fields: &[TokenFieldSpec],
    initial_bg_opt_in: bool,
    show_bg_opt_in: bool,
    on_save: F,
) where
    F: Fn(BTreeMap<String, String>, bool) + 'static,
{
    let win = Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(format!("Configure Flow Tokens - {workflow_name}"))
        .default_width(520)
        .default_height(360)
        .build();

    let root = GtkBox::new(Orientation::Vertical, 10);
    root.set_margin_top(14);
    root.set_margin_bottom(14);
    root.set_margin_start(14);
    root.set_margin_end(14);

    let hdr = Label::new(Some("CONFIGURE FLOW TOKENS & SECRETS"));
    hdr.add_css_class("flow-section-title");
    hdr.set_halign(Align::Start);
    root.append(&hdr);

    let has_tg = fields.iter().any(|f| f.is_telegram_token);
    let hint_text = if has_tg {
        "Workflow ini memakai token rahasia. Untuk Bot Telegram, ambil token dari @BotFather di Telegram lalu paste di bawah. Token disimpan terpisah di local secret store (~/.local/share/banyux-flow/secrets.json, 0600) dan otomatis dibersihkan saat export .flow."
    } else {
        "Isi nilai token / secret variable yang dibutuhkan workflow ini. Nilai disimpan secara lokal di secrets.json (0600) dan tidak ditulis mentah ke file .flow saat export."
    };
    let desc = Label::new(Some(hint_text));
    desc.add_css_class("flow-muted");
    desc.set_wrap(true);
    desc.set_halign(Align::Start);
    desc.set_xalign(0.0);
    root.append(&desc);

    let scroll = ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hscrollbar_policy(gtk4::PolicyType::Never);
    let list_box = GtkBox::new(Orientation::Vertical, 10);

    let mut entries: Vec<(String, Entry)> = Vec::with_capacity(fields.len());
    for field in fields {
        let card = GtkBox::new(Orientation::Vertical, 5);
        card.add_css_class("flow-card");

        let lbl = Label::new(Some(&format!("vars.{}", field.var_name)));
        lbl.set_halign(Align::Start);
        card.append(&lbl);

        if !field.description.trim().is_empty() {
            let sub = Label::new(Some(&field.description));
            sub.add_css_class("flow-muted");
            sub.set_wrap(true);
            sub.set_halign(Align::Start);
            sub.set_xalign(0.0);
            card.append(&sub);
        }

        let row = GtkBox::new(Orientation::Horizontal, 6);
        let entry = Entry::new();
        entry.set_hexpand(true);
        entry.set_visibility(false);
        entry.set_input_purpose(gtk4::InputPurpose::Password);
        entry.set_placeholder_text(Some(if field.is_telegram_token {
            "123456789:AAH..."
        } else {
            "Masukkan token / secret..."
        }));
        if !field.current_value.is_empty() {
            entry.set_text(&field.current_value);
        }
        row.append(&entry);

        let show_btn = ToggleButton::with_label("Show");
        {
            let ent_cl = entry.clone();
            show_btn.connect_toggled(move |tb| {
                ent_cl.set_visibility(tb.is_active());
            });
        }
        row.append(&show_btn);

        let clear_btn = Button::with_label("Clear");
        {
            let ent_cl = entry.clone();
            clear_btn.connect_clicked(move |_| {
                ent_cl.set_text("");
            });
        }
        row.append(&clear_btn);

        card.append(&row);
        list_box.append(&card);
        entries.push((field.var_name.clone(), entry));
    }

    if fields.is_empty() {
        let none_lbl = Label::new(Some(
            "Workflow ini belum memiliki variable secret. Tambahkan Node Telegram atau variable bertipe secret untuk mengaturnya.",
        ));
        none_lbl.add_css_class("flow-muted");
        none_lbl.set_wrap(true);
        none_lbl.set_halign(Align::Start);
        list_box.append(&none_lbl);
    }

    scroll.set_child(Some(&list_box));
    root.append(&scroll);

    let bg_chk = CheckButton::with_label("Allow background triggers (banyux-flow watch-triggers)");
    bg_chk.set_active(initial_bg_opt_in);
    if show_bg_opt_in {
        root.append(&bg_chk);
    }

    let btn_row = GtkBox::new(Orientation::Horizontal, 8);
    btn_row.set_halign(Align::End);
    let later_btn = Button::with_label("Later");
    let save_btn = Button::with_label("Save Tokens");
    save_btn.add_css_class("flow-btn-primary");
    btn_row.append(&later_btn);
    btn_row.append(&save_btn);
    root.append(&btn_row);

    let win_later = win.clone();
    later_btn.connect_clicked(move |_| {
        win_later.close();
    });

    let win_save = win.clone();
    let entries_rc = Rc::new(entries);
    save_btn.connect_clicked(move |_| {
        let mut out = BTreeMap::new();
        for (k, e) in entries_rc.iter() {
            out.insert(k.clone(), e.text().trim().to_string());
        }
        let bg = bg_chk.is_active();
        on_save(out, bg);
        win_save.close();
    });

    win.set_child(Some(&root));
    win.present();
}
