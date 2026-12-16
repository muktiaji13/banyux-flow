use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gtk4::gdk::{self, Key, ModifierType};
use gtk4::glib::{self, Propagation};
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, DragSource, DropDown, Entry,
    EventControllerKey, FileDialog, HeaderBar, Label, Orientation, Paned, PolicyType,
    ScrolledWindow, Separator, StringList, ToggleButton,
};

use flow_compiler::compile_workflow;
use flow_core::config::{default_config_path, FlowAppConfig};
use flow_core::history_cmd::UndoRedoHistory;
use flow_core::plugins::discover_plugins_in_dir;
use flow_core::registry::NodeRegistry;
use flow_core::schema::{
    is_likely_secret_key, missing_required_secrets, strip_export_secrets, CanvasGroup, Connection,
    WorkflowDocument, WorkflowVariable,
};
use flow_core::templates::build_system_check;
use flow_core::types::{NodeCategory, NodeExecStatus};
use flow_core::validator::{validate_workflow, ValidationReport};
use flow_runtime::discovery::{discover_mukutistsh, RuntimeStatus};
use flow_runtime::runner::{
    now_epoch_ms, start_workflow_execution_with_secrets, ActiveRunHandle, ExecutionMode, FlowEvent,
    LiveRunAggregator,
};
use flow_runtime::secrets::FlowSecretStore;
use flow_runtime::store::FlowSqliteStore;
use flow_runtime::triggers::TriggerManager;

use crate::canvas::{node_height, CanvasAction, FlowCanvas, NODE_WIDTH};
use crate::debugger::{DebuggerAction, ExecutionDebuggerPanel};
use crate::dialogs::{
    show_mkti_preview_dialog, show_runtime_setup_dialog, show_settings_dialog,
    show_workflow_library_dialog, show_workflow_tokens_dialog, TokenFieldSpec,
};
use crate::inspector::{InspectorAction, NodeInspector};
use crate::style::install_app_css;

struct TabSession {
    doc: WorkflowDocument,
    file_path: Option<PathBuf>,
    dirty: bool,
    history: UndoRedoHistory,
    breakpoints: BTreeSet<String>,
}

struct ActiveRunContext {
    handle: ActiveRunHandle,
    aggregator: LiveRunAggregator,
}

pub struct FlowMainWindow {
    pub window: ApplicationWindow,
    is_test_app: bool,
    config: RefCell<FlowAppConfig>,
    registry: Rc<RefCell<NodeRegistry>>,
    runtime_status: RefCell<RuntimeStatus>,
    store: Option<FlowSqliteStore>,
    secret_store: FlowSecretStore,
    trigger_mgr: RefCell<Option<TriggerManager>>,

    active_doc: Rc<RefCell<WorkflowDocument>>,
    tabs: RefCell<Vec<TabSession>>,
    active_tab_idx: Cell<usize>,
    node_id_seq: Cell<u64>,
    guard_listen_toggle: Cell<bool>,

    title_lbl: Label,
    dirty_lbl: Label,
    runtime_btn: Button,
    bot_listen_btn: ToggleButton,
    bot_status_lbl: Label,
    tab_strip_box: GtkBox,
    undo_btn: Button,
    redo_btn: Button,
    run_btn: Button,
    debug_btn: Button,
    stop_btn: Button,
    lib_search_entry: Entry,
    lib_cat_dropdown: DropDown,
    lib_nodes_box: GtkBox,

    canvas: Rc<FlowCanvas>,
    inspector: Rc<NodeInspector>,
    debugger: Rc<ExecutionDebuggerPanel>,
    status_left_lbl: Label,
    status_right_lbl: Label,

    active_run: RefCell<Option<ActiveRunContext>>,
}

impl FlowMainWindow {
    pub fn build(app: &Application, initial_flow_file: Option<&Path>) -> Rc<Self> {
        install_app_css();

        let (cfg, cfg_warnings) = FlowAppConfig::load_default();
        let mut reg = NodeRegistry::with_builtins();

        // Load external plugins from configured user plugin directory and system package plugins dir
        let user_plug_dir = PathBuf::from(&cfg.plugin_dir);
        let (mut manifests, mut plug_warnings) = discover_plugins_in_dir(&user_plug_dir);
        let system_plugs = PathBuf::from("/usr/share/banyux-flow/plugins");
        if system_plugs.is_dir() && system_plugs != user_plug_dir {
            let (extra, w2) = discover_plugins_in_dir(&system_plugs);
            manifests.extend(extra);
            plug_warnings.extend(w2);
        }
        for m in manifests {
            if let Err(e) = reg.register_plugin(m) {
                plug_warnings.push(e);
            }
        }

        let rt_opt = if cfg.mukutistsh_path.trim().is_empty() {
            None
        } else {
            Some(cfg.mukutistsh_path.as_str())
        };
        let rt_status = discover_mukutistsh(rt_opt);

        let (initial_doc, initial_path) = if let Some(p) = initial_flow_file {
            match WorkflowDocument::load_from_path(p) {
                Ok(d) => (d, Some(p.to_path_buf())),
                Err(_) => (build_system_check(&reg), None),
            }
        } else {
            (build_system_check(&reg), None)
        };

        let store = FlowSqliteStore::open_default().ok();

        let (def_w, def_h) = gdk::Display::default()
            .and_then(|d| d.monitors().item(0))
            .and_downcast::<gdk::Monitor>()
            .map(|m| {
                let g = m.geometry();
                (
                    g.width().clamp(760, cfg.window_width.max(760)),
                    g.height().clamp(500, cfg.window_height.max(500)),
                )
            })
            .unwrap_or((cfg.window_width, cfg.window_height));

        let window = ApplicationWindow::builder()
            .application(app)
            .title("BANYUX Flow")
            .default_width(def_w)
            .default_height(def_h)
            .build();
        window.set_size_request(680, 460);
        window.add_css_class("flow-window");

        // HeaderBar
        let header = HeaderBar::new();
        header.set_show_title_buttons(true);
        header.add_css_class("flow-header");

        let brand = Label::new(Some("BANYUX FLOW"));
        brand.add_css_class("flow-brand-badge");
        header.pack_start(&brand);

        let title_lbl = Label::new(Some(&initial_doc.name));
        title_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        title_lbl.set_max_width_chars(32);
        title_lbl.set_margin_start(8);
        header.pack_start(&title_lbl);

        let dirty_lbl = Label::new(Some("Saved"));
        dirty_lbl.add_css_class("flow-muted");
        dirty_lbl.set_margin_start(6);
        header.pack_start(&dirty_lbl);

        let toggle_panel_btn = Button::with_label("Execution Panel");
        header.pack_end(&toggle_panel_btn);

        let runtime_btn = Button::with_label("Runtime");
        header.pack_end(&runtime_btn);
        window.set_titlebar(Some(&header));

        // Root Vertical Layout
        let root_vbox = GtkBox::new(Orientation::Vertical, 0);

        // 1. Workflow Tab Bar
        let tab_bar_outer = GtkBox::new(Orientation::Horizontal, 6);
        tab_bar_outer.add_css_class("flow-tabbar");
        let tab_strip_box = GtkBox::new(Orientation::Horizontal, 4);
        tab_strip_box.set_hexpand(true);
        let tab_scroll = ScrolledWindow::new();
        tab_scroll.set_hexpand(true);
        tab_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
        tab_scroll.set_propagate_natural_width(false);
        tab_scroll.set_child(Some(&tab_strip_box));
        let new_tab_btn = Button::with_label("+ Tab");
        tab_bar_outer.append(&tab_scroll);
        tab_bar_outer.append(&new_tab_btn);
        root_vbox.append(&tab_bar_outer);

        // 2. Main Toolbar
        let toolbar = GtkBox::new(Orientation::Horizontal, 5);
        toolbar.add_css_class("flow-toolbar");

        let new_btn = Button::with_label("New");
        let open_btn = Button::with_label("Open");
        let library_btn = Button::with_label("Library");
        let save_btn = Button::with_label("Save");
        let export_btn = Button::with_label("Export");
        export_btn.set_tooltip_text(Some("Export clean .flow file without stored secrets"));
        let tokens_btn = Button::with_label("Tokens");
        tokens_btn.set_tooltip_text(Some(
            "Configure workflow secret tokens (Telegram BotFather, API keys)",
        ));
        let undo_btn = Button::with_label("Undo");
        undo_btn.set_sensitive(false);
        let redo_btn = Button::with_label("Redo");
        redo_btn.set_sensitive(false);

        let run_btn = Button::with_label("Run");
        run_btn.add_css_class("flow-btn-primary");
        let debug_btn = Button::with_label("Debug");
        debug_btn.add_css_class("flow-btn-cyan");
        let stop_btn = Button::with_label("Stop");
        stop_btn.add_css_class("flow-btn-danger");
        stop_btn.set_sensitive(false);
        let validate_btn = Button::with_label("Validate");

        let bot_listen_btn = ToggleButton::with_label("Bot Listen");
        bot_listen_btn.set_tooltip_text(Some(
            "Listen for incoming Telegram bot chats via getUpdates",
        ));
        let bot_status_lbl = Label::new(Some("Bot: Off"));
        bot_status_lbl.add_css_class("flow-muted");
        bot_status_lbl.set_margin_start(4);

        let zoom_out_btn = Button::with_label("-");
        let zoom_reset_btn = Button::with_label("100%");
        let zoom_in_btn = Button::with_label("+");
        let settings_btn = Button::with_label("Settings");

        for w in [
            &new_btn,
            &open_btn,
            &library_btn,
            &save_btn,
            &export_btn,
            &tokens_btn,
            &undo_btn,
            &redo_btn,
        ] {
            toolbar.append(w);
        }
        toolbar.append(&Separator::new(Orientation::Vertical));
        for w in [&run_btn, &debug_btn, &stop_btn, &validate_btn] {
            toolbar.append(w);
        }
        toolbar.append(&Separator::new(Orientation::Vertical));
        toolbar.append(&bot_listen_btn);
        toolbar.append(&bot_status_lbl);
        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        toolbar.append(&spacer);
        for w in [&zoom_out_btn, &zoom_reset_btn, &zoom_in_btn, &settings_btn] {
            toolbar.append(w);
        }
        let toolbar_scroll = ScrolledWindow::new();
        toolbar_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
        toolbar_scroll.set_propagate_natural_width(false);
        toolbar_scroll.set_child(Some(&toolbar));
        root_vbox.append(&toolbar_scroll);

        // 3. Shared Document & Registry
        let registry_rc = Rc::new(RefCell::new(reg));
        let active_doc_rc = Rc::new(RefCell::new(initial_doc.clone()));

        // Left Sidebar: Node Library
        let left_sidebar = GtkBox::new(Orientation::Vertical, 6);
        left_sidebar.add_css_class("flow-sidebar");
        left_sidebar.set_width_request(196);

        let lib_hdr = Label::new(Some("NODE LIBRARY"));
        lib_hdr.add_css_class("flow-section-title");
        lib_hdr.set_halign(Align::Start);
        lib_hdr.set_margin_top(8);
        lib_hdr.set_margin_start(8);
        left_sidebar.append(&lib_hdr);

        let lib_search_entry = Entry::new();
        lib_search_entry.set_placeholder_text(Some("Search 100+ nodes..."));
        lib_search_entry.set_margin_start(8);
        lib_search_entry.set_margin_end(8);
        left_sidebar.append(&lib_search_entry);

        let mut cat_labels = vec!["All Categories"];
        for cat in NodeCategory::ALL {
            cat_labels.push(cat.label());
        }
        let cat_list = StringList::new(&cat_labels);
        let lib_cat_dropdown = DropDown::new(Some(cat_list), gtk4::Expression::NONE);
        lib_cat_dropdown.set_margin_start(8);
        lib_cat_dropdown.set_margin_end(8);
        left_sidebar.append(&lib_cat_dropdown);

        let lib_scroll = ScrolledWindow::new();
        lib_scroll.set_vexpand(true);
        lib_scroll.set_hscrollbar_policy(PolicyType::Never);
        lib_scroll.set_propagate_natural_width(false);
        let lib_nodes_box = GtkBox::new(Orientation::Vertical, 5);
        lib_nodes_box.set_margin_top(4);
        lib_nodes_box.set_margin_bottom(10);
        lib_nodes_box.set_margin_start(8);
        lib_nodes_box.set_margin_end(8);
        lib_scroll.set_child(Some(&lib_nodes_box));
        left_sidebar.append(&lib_scroll);

        // Center Canvas & Right Inspector
        let canvas = FlowCanvas::new(Rc::clone(&active_doc_rc), Rc::clone(&registry_rc));
        canvas.set_show_minimap(cfg.show_minimap);
        let inspector = NodeInspector::new(Rc::clone(&active_doc_rc), Rc::clone(&registry_rc));

        let right_paned = Paned::new(Orientation::Horizontal);
        right_paned.set_start_child(Some(canvas.widget()));
        right_paned.set_resize_start_child(true);
        right_paned.set_shrink_start_child(false);
        right_paned.set_end_child(Some(inspector.widget()));
        right_paned.set_resize_end_child(false);
        right_paned.set_shrink_end_child(false);
        right_paned.set_position((def_w - 450).max(340));

        let top_workspace_paned = Paned::new(Orientation::Horizontal);
        top_workspace_paned.set_start_child(Some(&left_sidebar));
        top_workspace_paned.set_resize_start_child(false);
        top_workspace_paned.set_shrink_start_child(false);
        top_workspace_paned.set_end_child(Some(&right_paned));
        top_workspace_paned.set_resize_end_child(true);
        top_workspace_paned.set_shrink_end_child(false);
        top_workspace_paned.set_position(200);

        // Bottom Execution & Debugger Panel
        let debugger = ExecutionDebuggerPanel::new();
        debugger.set_visible(cfg.show_execution_panel);
        if let Some(ref st) = store {
            if let Ok(runs) = st.recent_runs(30) {
                debugger.populate_history(&runs);
            }
        }

        let main_v_paned = Paned::new(Orientation::Vertical);
        main_v_paned.set_vexpand(true);
        main_v_paned.set_hexpand(true);
        main_v_paned.set_start_child(Some(&top_workspace_paned));
        main_v_paned.set_resize_start_child(true);
        main_v_paned.set_shrink_start_child(false);
        main_v_paned.set_end_child(Some(debugger.widget()));
        main_v_paned.set_resize_end_child(false);
        main_v_paned.set_shrink_end_child(false);
        main_v_paned.set_position((def_h - 240).max(240));
        root_vbox.append(&main_v_paned);

        // 4. Status Bar
        let statusbar = GtkBox::new(Orientation::Horizontal, 8);
        statusbar.add_css_class("flow-statusbar");
        let status_left_lbl = Label::new(Some("Ready"));
        status_left_lbl.set_halign(Align::Start);
        status_left_lbl.set_hexpand(true);
        status_left_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let status_right_lbl = Label::new(Some("Zoom: 100%"));
        status_right_lbl.set_halign(Align::End);
        statusbar.append(&status_left_lbl);
        statusbar.append(&status_right_lbl);
        root_vbox.append(&statusbar);

        window.set_child(Some(&root_vbox));

        let initial_tab = TabSession {
            doc: initial_doc,
            file_path: initial_path,
            dirty: false,
            history: UndoRedoHistory::new(),
            breakpoints: BTreeSet::new(),
        };

        let is_test_app = app
            .application_id()
            .is_some_and(|id| id.as_str().ends_with(".Test"));
        let secret_store = FlowSecretStore::open_default();

        let state = Rc::new(Self {
            window: window.clone(),
            is_test_app,
            config: RefCell::new(cfg),
            registry: registry_rc,
            runtime_status: RefCell::new(rt_status),
            store,
            secret_store,
            trigger_mgr: RefCell::new(None),
            active_doc: active_doc_rc,
            tabs: RefCell::new(vec![initial_tab]),
            active_tab_idx: Cell::new(0),
            node_id_seq: Cell::new(100),
            guard_listen_toggle: Cell::new(false),
            title_lbl,
            dirty_lbl,
            runtime_btn,
            bot_listen_btn,
            bot_status_lbl,
            tab_strip_box,
            undo_btn,
            redo_btn,
            run_btn,
            debug_btn,
            stop_btn,
            lib_search_entry,
            lib_cat_dropdown,
            lib_nodes_box,
            canvas,
            inspector,
            debugger,
            status_left_lbl,
            status_right_lbl,
            active_run: RefCell::new(None),
        });

        for w in cfg_warnings.into_iter().chain(plug_warnings) {
            state.debugger.append_log_line(&format!("[WARN] {w}"));
        }

        state.populate_node_library();
        state.refresh_runtime_badge();
        state.rebuild_tab_strip();
        state.refresh_header_and_status();
        state.start_or_sync_triggers();
        state.wire_signals(
            &new_tab_btn,
            &new_btn,
            &open_btn,
            &library_btn,
            &save_btn,
            &export_btn,
            &tokens_btn,
            &validate_btn,
            &zoom_out_btn,
            &zoom_reset_btn,
            &zoom_in_btn,
            &settings_btn,
            &toggle_panel_btn,
        );

        // Anchor Rc<FlowMainWindow> safely to ApplicationWindow lifecycle
        let keep_alive: Rc<Cell<Option<Rc<Self>>>> = Rc::new(Cell::new(Some(Rc::clone(&state))));
        {
            let ka_close = Rc::clone(&keep_alive);
            let st_weak = Rc::downgrade(&state);
            window.connect_close_request(move |_| {
                if let Some(st) = st_weak.upgrade() {
                    st.cancel_active_run();
                    if let Some(mut mgr) = st.trigger_mgr.borrow_mut().take() {
                        mgr.shutdown();
                    }
                }
                let ka_idle = Rc::clone(&ka_close);
                glib::idle_add_local_once(move || {
                    ka_idle.take();
                });
                Propagation::Proceed
            });
        }
        {
            let ka_destroy = Rc::clone(&keep_alive);
            window.connect_destroy(move |_| {
                ka_destroy.take();
            });
        }

        // If MukutistSh is missing on launch (and user did not choose Editor-Only mode),
        // automatically open the Setup Dialog so the user can install via Cargo (`crates.io`)
        // or switch to Editor-Only mode.
        if !state.is_test_app
            && !state.config.borrow().editor_only_mode
            && !state.runtime_status.borrow().is_ready()
        {
            let st_prompt = Rc::downgrade(&state);
            glib::idle_add_local_once(move || {
                let Some(st) = st_prompt.upgrade() else {
                    return;
                };
                let cfg_snap = st.config.borrow().clone();
                let rt_snap = st.runtime_status.borrow().clone();
                let st_cb = st_prompt.clone();
                show_runtime_setup_dialog(
                    &st.window,
                    &cfg_snap,
                    &rt_snap,
                    move |new_cfg, new_rt| {
                        if let Some(st_inner) = st_cb.upgrade() {
                            *st_inner.config.borrow_mut() = new_cfg;
                            *st_inner.runtime_status.borrow_mut() = new_rt;
                            st_inner.refresh_runtime_badge();
                            st_inner.refresh_header_and_status();
                            st_inner.start_or_sync_triggers();
                        }
                    },
                );
            });
        }

        state
    }

    pub fn canvas(&self) -> &Rc<FlowCanvas> {
        &self.canvas
    }

    pub fn inspector(&self) -> &Rc<NodeInspector> {
        &self.inspector
    }

    pub fn debugger(&self) -> &Rc<ExecutionDebuggerPanel> {
        &self.debugger
    }

    pub fn current_doc_clone(&self) -> WorkflowDocument {
        self.active_doc.borrow().clone()
    }

    pub fn is_run_active(&self) -> bool {
        self.active_run.borrow().is_some()
    }

    fn refresh_runtime_badge(&self) {
        let cfg = self.config.borrow();
        let st = self.runtime_status.borrow();
        self.runtime_btn.remove_css_class("flow-runtime-ready");
        self.runtime_btn.remove_css_class("flow-runtime-missing");
        if cfg.editor_only_mode {
            self.runtime_btn.set_label("Editor-Only Mode");
            self.runtime_btn.add_css_class("flow-runtime-missing");
        } else if let RuntimeStatus::Ready(ref info) = *st {
            self.runtime_btn
                .set_label(&format!("MukutistSh v{}", info.version));
            self.runtime_btn.add_css_class("flow-runtime-ready");
        } else {
            self.runtime_btn.set_label("Setup MukutistSh");
            self.runtime_btn.add_css_class("flow-runtime-missing");
        }
    }

    fn refresh_header_and_status(&self) {
        let doc = self.active_doc.borrow();
        let idx = self.active_tab_idx.get();
        let (dirty, can_undo, can_redo) = {
            let tabs = self.tabs.borrow();
            if let Some(t) = tabs.get(idx) {
                (t.dirty, t.history.can_undo(), t.history.can_redo())
            } else {
                (false, false, false)
            }
        };

        self.title_lbl.set_text(&doc.name);
        self.window
            .set_title(Some(&format!("{} - BANYUX Flow", doc.name)));
        self.dirty_lbl
            .set_text(if dirty { "Modified *" } else { "Saved" });
        self.undo_btn.set_sensitive(can_undo);
        self.redo_btn.set_sensitive(can_redo);

        let running = self.active_run.borrow().is_some();
        let can_exec = !self.config.borrow().editor_only_mode
            && self.runtime_status.borrow().is_ready()
            && !running;
        self.run_btn.set_sensitive(can_exec);
        self.debug_btn.set_sensitive(can_exec);
        self.stop_btn.set_sensitive(running);

        let zoom_pct = (doc.layout.zoom * 100.0).round() as i32;
        self.status_left_lbl.set_text(&format!(
            "Nodes: {} · Connections: {} · Group: {}",
            doc.nodes.len(),
            doc.connections.len(),
            doc.category_group
        ));
        self.status_right_lbl.set_text(&format!(
            "Zoom: {}% · {}",
            zoom_pct,
            self.runtime_status.borrow().summary_line()
        ));
    }

    fn sync_active_doc_into_tab(&self) {
        let idx = self.active_tab_idx.get();
        let doc_snap = self.active_doc.borrow().clone();
        let bps = self.canvas.breakpoints();
        if let Some(t) = self.tabs.borrow_mut().get_mut(idx) {
            t.doc = doc_snap;
            t.breakpoints = bps;
        }
    }

    pub fn record_undo_checkpoint(&self, label: &'static str) {
        let idx = self.active_tab_idx.get();
        let doc_snap = self.active_doc.borrow().clone();
        if let Some(t) = self.tabs.borrow_mut().get_mut(idx) {
            t.history.record_before_mutation(label, &doc_snap);
            t.dirty = true;
        }
    }

    pub fn notify_document_mutated(self: &Rc<Self>) {
        self.sync_active_doc_into_tab();
        let idx = self.active_tab_idx.get();
        if let Some(t) = self.tabs.borrow_mut().get_mut(idx) {
            t.dirty = true;
        }
        self.canvas.queue_redraw();
        self.rebuild_tab_strip();
        self.refresh_header_and_status();
    }

    pub fn undo(self: &Rc<Self>) -> bool {
        let idx = self.active_tab_idx.get();
        let cur = self.active_doc.borrow().clone();
        let prev_opt = {
            let mut tabs = self.tabs.borrow_mut();
            tabs.get_mut(idx).and_then(|t| t.history.undo(&cur))
        };
        if let Some((lbl, prev_doc)) = prev_opt {
            *self.active_doc.borrow_mut() = prev_doc;
            self.sync_active_doc_into_tab();
            let sel = self.canvas.selected_node_ids().first().cloned();
            self.inspector.show_node(sel.as_deref());
            self.canvas.queue_redraw();
            self.rebuild_tab_strip();
            self.refresh_header_and_status();
            self.status_left_lbl.set_text(&format!("Undid: {lbl}"));
            return true;
        }
        false
    }

    pub fn redo(self: &Rc<Self>) -> bool {
        let idx = self.active_tab_idx.get();
        let cur = self.active_doc.borrow().clone();
        let next_opt = {
            let mut tabs = self.tabs.borrow_mut();
            tabs.get_mut(idx).and_then(|t| t.history.redo(&cur))
        };
        if let Some((lbl, next_doc)) = next_opt {
            *self.active_doc.borrow_mut() = next_doc;
            self.sync_active_doc_into_tab();
            let sel = self.canvas.selected_node_ids().first().cloned();
            self.inspector.show_node(sel.as_deref());
            self.canvas.queue_redraw();
            self.rebuild_tab_strip();
            self.refresh_header_and_status();
            self.status_left_lbl.set_text(&format!("Redid: {lbl}"));
            return true;
        }
        false
    }

    pub fn add_node_type_at(
        self: &Rc<Self>,
        type_id: &str,
        world_x: f64,
        world_y: f64,
    ) -> Option<String> {
        let seq = self.node_id_seq.get() + 1;
        self.node_id_seq.set(seq);
        let nid = format!("n_{seq}");

        let inst = {
            let reg = self.registry.borrow();
            reg.instantiate(type_id, nid.clone())
        }?;

        self.record_undo_checkpoint("Add Node");
        {
            let mut doc = self.active_doc.borrow_mut();
            doc.nodes.push(inst);
            doc.set_position(&nid, world_x, world_y);
        }
        self.notify_document_mutated();
        self.canvas.select_single_node(Some(&nid), false);
        Some(nid)
    }

    pub fn move_node_to(self: &Rc<Self>, node_id: &str, world_x: f64, world_y: f64) {
        self.record_undo_checkpoint("Move Node");
        self.active_doc
            .borrow_mut()
            .set_position(node_id, world_x, world_y);
        self.notify_document_mutated();
    }

    pub fn connect_ports(
        self: &Rc<Self>,
        from_node: &str,
        from_port: &str,
        to_node: &str,
        to_port: &str,
    ) -> Result<String, String> {
        {
            let doc = self.active_doc.borrow();
            let reg = self.registry.borrow();
            let src_node = doc
                .node_by_id(from_node)
                .ok_or_else(|| format!("Unknown source node {from_node}"))?;
            let dst_node = doc
                .node_by_id(to_node)
                .ok_or_else(|| format!("Unknown target node {to_node}"))?;
            let src_spec = reg
                .get(&src_node.type_id)
                .ok_or_else(|| "Unknown source spec".to_string())?;
            let dst_spec = reg
                .get(&dst_node.type_id)
                .ok_or_else(|| "Unknown target spec".to_string())?;
            let src_p = src_spec
                .outputs
                .iter()
                .find(|p| p.name == from_port)
                .ok_or_else(|| format!("Unknown output port {from_port}"))?;
            let dst_p = dst_spec
                .inputs
                .iter()
                .find(|p| p.name == to_port)
                .ok_or_else(|| format!("Unknown input port {to_port}"))?;
            if !src_p.data_type.can_connect_to(dst_p.data_type) {
                return Err(format!(
                    "Incompatible types: {} -> {}",
                    src_p.data_type.label(),
                    dst_p.data_type.label()
                ));
            }
        }
        self.record_undo_checkpoint("Connect Ports");
        let cid = format!("conn_{from_node}_{from_port}_{to_node}_{to_port}");
        self.active_doc.borrow_mut().connections.push(Connection {
            id: cid.clone(),
            from_node: from_node.into(),
            from_port: from_port.into(),
            to_node: to_node.into(),
            to_port: to_port.into(),
        });
        self.notify_document_mutated();
        Ok(cid)
    }

    pub fn remove_connection(self: &Rc<Self>, conn_id: &str) {
        self.record_undo_checkpoint("Delete Connection");
        self.active_doc
            .borrow_mut()
            .connections
            .retain(|c| c.id != conn_id);
        self.notify_document_mutated();
    }

    pub fn duplicate_selected_nodes(self: &Rc<Self>) {
        let sel = self.canvas.selected_node_ids();
        if sel.is_empty() {
            return;
        }
        self.record_undo_checkpoint("Duplicate Nodes");
        let mut new_ids = Vec::new();
        {
            let mut doc = self.active_doc.borrow_mut();
            for old_id in &sel {
                if let Some(orig) = doc.node_by_id(old_id).cloned() {
                    let pos = doc.position_of(old_id);
                    let seq = self.node_id_seq.get() + 1;
                    self.node_id_seq.set(seq);
                    let nid = format!("n_{seq}");
                    let mut copy = orig;
                    copy.id = nid.clone();
                    copy.name = format!("{} Copy", copy.name);
                    doc.nodes.push(copy);
                    doc.set_position(&nid, pos.x + 32.0, pos.y + 32.0);
                    new_ids.push(nid);
                }
            }
        }
        self.notify_document_mutated();
        if let Some(first) = new_ids.first() {
            self.canvas.select_single_node(Some(first), false);
        }
    }

    pub fn group_selected_nodes(self: &Rc<Self>) {
        let sel = self.canvas.selected_node_ids();
        if sel.is_empty() {
            return;
        }
        self.record_undo_checkpoint("Group Selected Nodes");
        {
            let mut doc = self.active_doc.borrow_mut();
            let reg = self.registry.borrow();
            let mut min_x = f64::MAX;
            let mut min_y = f64::MAX;
            let mut max_x = f64::MIN;
            let mut max_y = f64::MIN;
            for id in &sel {
                let p = doc.position_of(id);
                let nh = doc
                    .node_by_id(id)
                    .and_then(|n| reg.get(&n.type_id))
                    .map(|s| node_height(Some(s)))
                    .unwrap_or(90.0);
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x + NODE_WIDTH);
                max_y = max_y.max(p.y + nh);
            }
            let next_num = doc.layout.groups.len() + 1;
            let gid = format!("grp_{next_num}");
            doc.layout.groups.push(CanvasGroup {
                id: gid,
                title: format!("Stage Group {next_num}"),
                x: min_x - 20.0,
                y: min_y - 32.0,
                width: (max_x - min_x) + 40.0,
                height: (max_y - min_y) + 48.0,
                color_hex: "#2563EB".into(),
            });
        }
        self.notify_document_mutated();
    }

    pub fn validate_current(self: &Rc<Self>) -> ValidationReport {
        let report = {
            let doc = self.active_doc.borrow();
            let reg = self.registry.borrow();
            validate_workflow(&doc, &reg)
        };
        self.debugger.show_validation_report(&report);
        self.debugger.show_tab(2);
        if report.is_valid() {
            self.status_left_lbl
                .set_text("Validation passed: workflow graph is valid.");
        } else {
            self.status_left_lbl.set_text(&format!(
                "Validation found {} issue(s). Click 'Go to' in Validation tab.",
                report.issues.len()
            ));
        }
        report
    }

    pub fn save_current_to(self: &Rc<Self>, path: &Path) -> Result<(), String> {
        self.sync_active_doc_into_tab();
        let raw_doc = self.active_doc.borrow().clone();
        let doc = strip_export_secrets(&raw_doc);
        doc.save_to_path(path)?;

        let idx = self.active_tab_idx.get();
        if let Some(t) = self.tabs.borrow_mut().get_mut(idx) {
            t.file_path = Some(path.to_path_buf());
            t.dirty = false;
        }
        if let Some(ref st) = self.store {
            let _ = st.upsert_workflow_meta(&doc, path, now_epoch_ms());
        }
        self.start_or_sync_triggers();
        self.rebuild_tab_strip();
        self.refresh_header_and_status();
        self.status_left_lbl
            .set_text(&format!("Saved workflow to {}", path.display()));
        Ok(())
    }

    pub fn load_workflow_from_path(self: &Rc<Self>, path: &Path) -> Result<(), String> {
        let doc = WorkflowDocument::load_from_path(path)?;
        self.open_workflow_in_new_tab(doc, Some(path.to_path_buf()));
        Ok(())
    }

    pub fn open_workflow_in_new_tab(
        self: &Rc<Self>,
        doc: WorkflowDocument,
        file_path: Option<PathBuf>,
    ) {
        self.sync_active_doc_into_tab();
        let check_doc = doc.clone();
        let new_idx = {
            let mut tabs = self.tabs.borrow_mut();
            tabs.push(TabSession {
                doc,
                file_path,
                dirty: false,
                history: UndoRedoHistory::new(),
                breakpoints: BTreeSet::new(),
            });
            tabs.len() - 1
        };
        self.switch_to_tab(new_idx);
        self.start_or_sync_triggers();
        if !self.is_test_app {
            let stored = self.secret_store.secrets_for_workflow(&check_doc.id);
            let missing = missing_required_secrets(&check_doc, &stored);
            if !missing.is_empty() {
                let st_w = Rc::downgrade(self);
                glib::idle_add_local_once(move || {
                    if let Some(st) = st_w.upgrade() {
                        st.open_tokens_dialog_for_doc(&check_doc, true, |_| {});
                    }
                });
            }
        }
    }

    fn switch_to_tab(self: &Rc<Self>, target_idx: usize) {
        self.sync_active_doc_into_tab();
        let snap = {
            let tabs = self.tabs.borrow();
            tabs.get(target_idx)
                .map(|t| (t.doc.clone(), t.breakpoints.clone()))
        };
        if let Some((doc, bps)) = snap {
            self.active_tab_idx.set(target_idx);
            *self.active_doc.borrow_mut() = doc;
            self.canvas.clear_node_statuses();
            // Restore tab breakpoints
            for cur_bp in self.canvas.breakpoints() {
                self.canvas.toggle_breakpoint_for(&cur_bp);
            }
            for bp in bps {
                self.canvas.toggle_breakpoint_for(&bp);
            }
            self.canvas.select_single_node(None, false);
            self.inspector.show_node(None);
            self.rebuild_tab_strip();
            self.refresh_header_and_status();
        }
    }

    fn close_tab(self: &Rc<Self>, idx: usize) {
        let count = self.tabs.borrow().len();
        if count <= 1 {
            let blank = WorkflowDocument::new_empty("Untitled Workflow");
            *self.active_doc.borrow_mut() = blank.clone();
            let mut tabs = self.tabs.borrow_mut();
            tabs[0] = TabSession {
                doc: blank,
                file_path: None,
                dirty: false,
                history: UndoRedoHistory::new(),
                breakpoints: BTreeSet::new(),
            };
            drop(tabs);
            self.canvas.clear_node_statuses();
            self.canvas.select_single_node(None, false);
            self.inspector.show_node(None);
            self.rebuild_tab_strip();
            self.refresh_header_and_status();
            return;
        }
        self.tabs.borrow_mut().remove(idx);
        let next_idx = idx.min(self.tabs.borrow().len().saturating_sub(1));
        self.active_tab_idx.set(next_idx);
        let doc = self.tabs.borrow()[next_idx].doc.clone();
        *self.active_doc.borrow_mut() = doc;
        self.canvas.clear_node_statuses();
        self.canvas.select_single_node(None, false);
        self.inspector.show_node(None);
        self.rebuild_tab_strip();
        self.refresh_header_and_status();
    }

    fn rebuild_tab_strip(self: &Rc<Self>) {
        while let Some(c) = self.tab_strip_box.first_child() {
            self.tab_strip_box.remove(&c);
        }
        let active_idx = self.active_tab_idx.get();
        let tab_infos: Vec<(usize, String, bool)> = self
            .tabs
            .borrow()
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.doc.name.clone(), t.dirty))
            .collect();

        for (idx, name, dirty) in tab_infos {
            let pill = GtkBox::new(Orientation::Horizontal, 4);
            let label_txt = if dirty { format!("{name} *") } else { name };
            let btn = Button::with_label(&label_txt);
            btn.add_css_class(if idx == active_idx {
                "flow-tab-active"
            } else {
                "flow-tab"
            });
            {
                let st_w = Rc::downgrade(self);
                btn.connect_clicked(move |_| {
                    if let Some(st) = st_w.upgrade() {
                        st.switch_to_tab(idx);
                    }
                });
            }
            let close_btn = Button::with_label("x");
            close_btn.add_css_class("flow-tab");
            {
                let st_w = Rc::downgrade(self);
                close_btn.connect_clicked(move |_| {
                    if let Some(st) = st_w.upgrade() {
                        st.close_tab(idx);
                    }
                });
            }
            pill.append(&btn);
            pill.append(&close_btn);
            self.tab_strip_box.append(&pill);
        }
    }

    fn populate_node_library(self: &Rc<Self>) {
        while let Some(c) = self.lib_nodes_box.first_child() {
            self.lib_nodes_box.remove(&c);
        }
        let query = self.lib_search_entry.text().to_string();
        let cat_idx = self.lib_cat_dropdown.selected() as usize;
        let selected_cat = if cat_idx == 0 {
            None
        } else {
            NodeCategory::ALL.get(cat_idx - 1).copied()
        };

        let specs = {
            let reg = self.registry.borrow();
            reg.search(&query)
                .into_iter()
                .filter(|s| selected_cat.map(|c| s.category == c).unwrap_or(true))
                .cloned()
                .collect::<Vec<_>>()
        };

        let mut last_cat: Option<NodeCategory> = None;
        for spec in specs {
            if last_cat != Some(spec.category) {
                last_cat = Some(spec.category);
                let ch = Label::new(Some(&spec.category.label().to_ascii_uppercase()));
                ch.add_css_class("flow-section-title");
                ch.set_halign(Align::Start);
                ch.set_margin_top(6);
                self.lib_nodes_box.append(&ch);
            }

            let row = GtkBox::new(Orientation::Horizontal, 6);
            row.add_css_class("flow-node-item");
            row.set_tooltip_text(Some(&format!(
                "{}\nMapping: {}",
                spec.description, spec.mkti_mapping
            )));

            let lbl_box = GtkBox::new(Orientation::Vertical, 1);
            lbl_box.set_hexpand(true);
            let n_lbl = Label::new(Some(&spec.display_name));
            n_lbl.set_halign(Align::Start);
            let d_lbl = Label::new(Some(&spec.type_id));
            d_lbl.add_css_class("flow-muted");
            d_lbl.set_halign(Align::Start);
            lbl_box.append(&n_lbl);
            lbl_box.append(&d_lbl);
            row.append(&lbl_box);

            let add_btn = Button::with_label("+");
            add_btn.set_tooltip_text(Some("Add node to canvas (or drag card onto canvas)"));
            {
                let st_w = Rc::downgrade(self);
                let tid = spec.type_id.clone();
                add_btn.connect_clicked(move |_| {
                    let Some(st) = st_w.upgrade() else {
                        return;
                    };
                    let cx = f64::from(st.canvas.widget().width().max(640)) * 0.42;
                    let cy = f64::from(st.canvas.widget().height().max(380)) * 0.38;
                    let (wx, wy) = st.canvas.screen_to_world(cx, cy);
                    let offset = (st.node_id_seq.get() % 5) as f64 * 20.0;
                    st.add_node_type_at(&tid, wx + offset, wy + offset);
                });
            }
            row.append(&add_btn);

            // Enable Drag-and-Drop directly onto FlowCanvas!
            let drag_src = DragSource::new();
            drag_src.set_actions(gdk::DragAction::COPY);
            let tid_drag = spec.type_id.clone();
            drag_src.connect_prepare(move |_, _, _| {
                let val = glib::Value::from(&tid_drag);
                Some(gdk::ContentProvider::for_value(&val))
            });
            row.add_controller(drag_src);

            self.lib_nodes_box.append(&row);
        }
    }

    pub fn start_run(self: &Rc<Self>, debug_mode: bool) -> Result<(), String> {
        if self.active_run.borrow().is_some() {
            return Err("A workflow execution is already running".into());
        }
        if self.config.borrow().editor_only_mode {
            return Err("Editor-Only mode is enabled in Runtime Settings".into());
        }
        let Some(rt_info) = self.runtime_status.borrow().ready_info().cloned() else {
            return Err("MukutistSh runtime is not configured or unavailable".into());
        };

        let report = self.validate_current();
        if !report.is_valid() {
            return Err("Workflow failed validation; resolve highlighted errors first".into());
        }

        let doc = self.active_doc.borrow().clone();
        let stored_vars = self.secret_store.secrets_for_workflow(&doc.id);
        let missing = missing_required_secrets(&doc, &stored_vars);
        if !missing.is_empty() {
            if self.is_test_app {
                return Err(format!(
                    "Workflow is missing required secret token `{}`",
                    missing[0].var_name
                ));
            }
            self.status_left_lbl
                .set_text("Configure required secret token(s) to continue Run");
            self.open_tokens_dialog_for_doc(&doc, true, move |st| {
                if let Err(err) = st.start_run(debug_mode) {
                    st.status_left_lbl.set_text(&err);
                }
            });
            return Ok(());
        }

        let bps = self.canvas.breakpoints();
        let mode = if debug_mode {
            ExecutionMode::Debug {
                start_paused: bps.is_empty(),
                breakpoints: bps,
            }
        } else {
            ExecutionMode::Manual
        };

        let artifacts_dir = PathBuf::from(&self.config.borrow().artifacts_dir);
        let drain_scheduled = Arc::new(AtomicBool::new(false));
        let drain_flag_cb = Arc::clone(&drain_scheduled);

        // Bridge background thread -> GTK4 main loop via glib::idle_add_once (zero idle polling!)
        let (ping_tx, ping_rx) = std::sync::mpsc::channel::<()>();
        let st_weak = Rc::downgrade(self);
        let drain_flag_poll = Arc::clone(&drain_scheduled);

        let wake_cb = Arc::new(move || {
            if !drain_flag_cb.swap(true, Ordering::SeqCst) {
                let _ = ping_tx.send(());
                glib::idle_add_once(|| {});
            }
        });

        let handle = {
            let reg = self.registry.borrow();
            start_workflow_execution_with_secrets(
                &doc,
                &reg,
                &rt_info,
                &artifacts_dir,
                mode,
                Some(wake_cb),
                Some(&self.secret_store),
            )?
        };

        let mut aggregator = LiveRunAggregator::new(
            &handle.run_id,
            &doc,
            handle.mode.label(),
            handle.started_at_epoch_ms,
        );
        aggregator.set_max_logs(self.config.borrow().max_log_entries);

        let mut init_statuses = BTreeMap::new();
        for n in &doc.nodes {
            init_statuses.insert(n.id.clone(), (NodeExecStatus::Ready, 0));
        }
        self.canvas.set_node_statuses(init_statuses);
        self.debugger.set_logs(&[]);
        self.debugger.show_tab(0);
        self.debugger
            .set_controls_state(true, debug_mode, false, "Running", 0);

        *self.active_run.borrow_mut() = Some(ActiveRunContext { handle, aggregator });
        self.refresh_header_and_status();

        // Attach lightweight GLib event pump active ONLY while this single run is alive
        glib::timeout_add_local(std::time::Duration::from_millis(25), move || {
            while ping_rx.try_recv().is_ok() {}
            drain_flag_poll.store(false, Ordering::SeqCst);
            if let Some(st) = st_weak.upgrade() {
                let keep_going = st.drain_active_run_events();
                if keep_going {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            } else {
                glib::ControlFlow::Break
            }
        });

        Ok(())
    }

    fn drain_active_run_events(self: &Rc<Self>) -> bool {
        let mut finished_record = None;
        let mut dialog_notices = Vec::new();
        let mut statuses_map = BTreeMap::new();
        let mut logs_snap = Vec::new();
        let mut summaries_snap = BTreeMap::new();
        let mut vars_snap = serde_json::json!({});
        let is_debug: bool;
        let paused_info: Option<(String, u64)>;
        let mut cur_status: String;
        let mut cur_dur: u64;
        let mut had_events = false;

        {
            let mut active_borrow = self.active_run.borrow_mut();
            let Some(ref mut ctx) = *active_borrow else {
                return false;
            };
            let events = ctx.handle.try_recv_events();
            if !events.is_empty() {
                had_events = true;
            }
            let mut saw_finish = false;
            for ev in &events {
                if let FlowEvent::UiDialog { title, body, .. } = ev {
                    dialog_notices.push((title.clone(), body.clone()));
                }
                if matches!(ev, FlowEvent::ProcessFinished { .. }) {
                    saw_finish = true;
                }
                ctx.aggregator.apply_event(ev);
            }

            is_debug = matches!(ctx.handle.mode, ExecutionMode::Debug { .. });
            paused_info = ctx.aggregator.paused_node().cloned();
            let rec = ctx.aggregator.record();
            cur_status = rec.status.clone();
            cur_dur = rec.duration_ms;
            for (nid, s) in &rec.node_summaries {
                statuses_map.insert(nid.clone(), (s.status, s.duration_ms));
            }
            if had_events {
                logs_snap = rec.logs.clone();
                summaries_snap = rec.node_summaries.clone();
                vars_snap = ctx.aggregator.last_vars().clone();
            }
            if saw_finish || ctx.handle.is_finished() {
                // Drain any trailing events
                for ev in ctx.handle.try_recv_events() {
                    ctx.aggregator.apply_event(&ev);
                }
                let final_rec = ctx.aggregator.record().clone();
                logs_snap = final_rec.logs.clone();
                summaries_snap = final_rec.node_summaries.clone();
                statuses_map.clear();
                for (nid, s) in &final_rec.node_summaries {
                    statuses_map.insert(nid.clone(), (s.status, s.duration_ms));
                }
                cur_status = final_rec.status.clone();
                cur_dur = final_rec.duration_ms;
                finished_record = Some((final_rec, ctx.handle.secrets().to_vec()));
            }
        }

        if had_events || finished_record.is_some() {
            self.canvas.set_node_statuses(statuses_map);
            self.debugger.set_logs(&logs_snap);
            self.debugger.update_run_snapshot(summaries_snap, vars_snap);
            if let Some((ref pnid, _seq)) = paused_info {
                self.canvas.select_single_node(Some(pnid), true);
            }
            self.debugger.set_controls_state(
                finished_record.is_none(),
                is_debug,
                paused_info.is_some(),
                &cur_status.to_ascii_uppercase(),
                cur_dur,
            );
        }

        for (title, body) in dialog_notices {
            self.status_left_lbl
                .set_text(&format!("Dialog [{title}]: {body}"));
        }

        if let Some((final_rec, secrets)) = finished_record {
            *self.active_run.borrow_mut() = None;
            if let Some(ref st) = self.store {
                let _ = st.record_execution_run(&final_rec, &secrets, 200);
                if let Ok(runs) = st.recent_runs(30) {
                    self.debugger.populate_history(&runs);
                }
            }
            self.refresh_header_and_status();
            self.status_left_lbl.set_text(&format!(
                "Execution finished: {} ({} ms)",
                final_rec.status, final_rec.duration_ms
            ));
            return false;
        }

        true
    }

    pub fn cancel_active_run(&self) {
        if let Some(ref ctx) = *self.active_run.borrow() {
            ctx.handle.cancel();
        }
    }

    fn start_or_sync_triggers(&self) {
        let cfg = self.config.borrow().clone();
        if cfg.editor_only_mode {
            if let Some(mut mgr) = self.trigger_mgr.borrow_mut().take() {
                mgr.shutdown();
            }
            self.refresh_bot_status_ui();
            return;
        }
        let rt_opt = self.runtime_status.borrow().ready_info().cloned();
        if self.trigger_mgr.borrow().is_none() {
            let reg = self.registry.borrow().clone();
            let art_dir = PathBuf::from(&cfg.artifacts_dir);
            let db_path = self.store.as_ref().map(|s| s.db_path().to_path_buf());
            if let Ok(mgr) = TriggerManager::start(
                reg,
                rt_opt,
                art_dir,
                2,
                Arc::new(move |ev| {
                    if let (Some(ref p), Some(Ok(ref rec))) = (&db_path, &ev.run_result) {
                        if let Ok(st) = FlowSqliteStore::open_at(p) {
                            let _ = st.record_execution_run(rec, &ev.secret_values, 200);
                        }
                    }
                }),
            ) {
                *self.trigger_mgr.borrow_mut() = Some(mgr);
            }
        }

        self.sync_active_doc_into_tab();
        let lib_dir = PathBuf::from(&cfg.library_dir);
        let open_docs: Vec<WorkflowDocument> =
            self.tabs.borrow().iter().map(|t| t.doc.clone()).collect();
        let enabled_wfs = collect_listen_workflows(&lib_dir, &open_docs);
        if let Some(ref mgr) = *self.trigger_mgr.borrow() {
            mgr.set_telegram_enabled(self.bot_listen_btn.is_active());
            mgr.sync_workflows(&enabled_wfs);
        }
        self.refresh_bot_status_ui();
    }

    fn refresh_bot_status_ui(&self) {
        if !self.bot_listen_btn.is_active() {
            self.bot_status_lbl.set_text("Bot: Off");
            return;
        }
        let st_opt = self
            .trigger_mgr
            .borrow()
            .as_ref()
            .map(|mgr| mgr.telegram_status());
        let Some(st) = st_opt else {
            self.bot_status_lbl.set_text("Bot: Inactive");
            return;
        };
        let label = if let Some(ref err) = st.last_error {
            format!("Bot Err: {}", err.chars().take(36).collect::<String>())
        } else if st.missing_token_workflows.is_empty() {
            format!("Bot Listen: {} active", st.active_pollers)
        } else {
            format!(
                "Bot Listen: {} active ({} need token)",
                st.active_pollers,
                st.missing_token_workflows.len()
            )
        };
        self.bot_status_lbl.set_text(&label);
    }

    fn open_tokens_dialog_for_doc<F>(
        self: &Rc<Self>,
        target_doc: &WorkflowDocument,
        only_missing: bool,
        after_save: F,
    ) where
        F: Fn(&Rc<Self>) + 'static,
    {
        let stored = self.secret_store.secrets_for_workflow(&target_doc.id);
        let missing = missing_required_secrets(target_doc, &stored);
        let has_tg =
            target_doc.nodes.iter().any(|n| {
                n.type_id == "trigger.telegram_message" || n.type_id.starts_with("telegram.")
            }) || missing.iter().any(|m| m.is_telegram_token);

        let mut fields: Vec<TokenFieldSpec> = Vec::new();
        let mut seen = BTreeSet::new();
        if only_missing {
            for m in missing {
                seen.insert(m.var_name.clone());
                fields.push(TokenFieldSpec {
                    current_value: stored.get(&m.var_name).cloned().unwrap_or_default(),
                    var_name: m.var_name,
                    description: m.description,
                    is_telegram_token: m.is_telegram_token,
                });
            }
        } else {
            for (k, v) in &target_doc.variables {
                if v.secret || is_likely_secret_key(k) {
                    let cur = stored
                        .get(k)
                        .cloned()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| v.value.as_str().unwrap_or("").to_string());
                    let is_tg = k.to_ascii_uppercase().contains("TELEGRAM")
                        || k.eq_ignore_ascii_case("BOT_TOKEN")
                        || has_tg;
                    seen.insert(k.clone());
                    fields.push(TokenFieldSpec {
                        var_name: k.clone(),
                        description: if v.description.is_empty() && is_tg {
                            "Telegram Bot Token dari @BotFather".into()
                        } else {
                            v.description.clone()
                        },
                        current_value: cur,
                        is_telegram_token: is_tg,
                    });
                }
            }
            for m in missing {
                if seen.insert(m.var_name.clone()) {
                    fields.push(TokenFieldSpec {
                        current_value: stored.get(&m.var_name).cloned().unwrap_or_default(),
                        var_name: m.var_name,
                        description: m.description,
                        is_telegram_token: m.is_telegram_token,
                    });
                }
            }
            if fields.is_empty() && has_tg {
                fields.push(TokenFieldSpec {
                    var_name: "telegram_bot_token".into(),
                    description: "Telegram Bot Token dari @BotFather".into(),
                    current_value: stored
                        .get("telegram_bot_token")
                        .cloned()
                        .unwrap_or_default(),
                    is_telegram_token: true,
                });
            }
        }

        let initial_bg = target_doc.settings.allow_background_execution;
        let doc_id = target_doc.id.clone();
        let st_w = Rc::downgrade(self);
        show_workflow_tokens_dialog(
            &self.window,
            &target_doc.name,
            &fields,
            initial_bg,
            has_tg,
            move |saved_map, bg_enabled| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                if let Err(e) = st.secret_store.set_workflow_secrets(&doc_id, &saved_map) {
                    st.status_left_lbl
                        .set_text(&format!("Failed saving tokens: {e}"));
                    return;
                }
                let update_doc = |d: &mut WorkflowDocument| {
                    for k in saved_map.keys() {
                        if !d.variables.contains_key(k) {
                            d.variables.insert(
                                k.clone(),
                                WorkflowVariable {
                                    value: serde_json::json!(""),
                                    secret: true,
                                    description: "Telegram Bot Token dari @BotFather".into(),
                                },
                            );
                        }
                    }
                    if has_tg {
                        d.settings.allow_background_execution = bg_enabled;
                        for n in &mut d.nodes {
                            if n.type_id == "trigger.telegram_message"
                                || n.type_id.starts_with("telegram.")
                            {
                                let cur = n
                                    .params
                                    .get("bot_token")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim();
                                if cur.is_empty() {
                                    let primary_var = saved_map
                                        .keys()
                                        .next()
                                        .map(String::as_str)
                                        .unwrap_or("telegram_bot_token");
                                    n.params.insert(
                                        "bot_token".into(),
                                        serde_json::json!(format!("{{{{vars.{primary_var}}}}}")),
                                    );
                                }
                            }
                        }
                    }
                };
                {
                    let mut active = st.active_doc.borrow_mut();
                    if active.id == doc_id {
                        update_doc(&mut active);
                    }
                }
                {
                    let mut tabs = st.tabs.borrow_mut();
                    for t in tabs.iter_mut() {
                        if t.doc.id == doc_id {
                            update_doc(&mut t.doc);
                            t.dirty = true;
                        }
                    }
                }
                st.refresh_header_and_status();
                st.start_or_sync_triggers();
                st.status_left_lbl
                    .set_text("Workflow token(s) saved locally in secrets.json (0600)");
                after_save(&st);
            },
        );
    }

    fn handle_bot_listen_toggled(self: &Rc<Self>) {
        if self.guard_listen_toggle.get() {
            return;
        }
        let active = self.bot_listen_btn.is_active();
        if !active {
            self.start_or_sync_triggers();
            self.status_left_lbl
                .set_text("Telegram Bot Listener stopped.");
            return;
        }

        self.sync_active_doc_into_tab();
        let lib_dir = PathBuf::from(&self.config.borrow().library_dir);
        let open_docs: Vec<WorkflowDocument> =
            self.tabs.borrow().iter().map(|t| t.doc.clone()).collect();
        let wfs = collect_listen_workflows(&lib_dir, &open_docs);

        let mut ready_count = 0usize;
        let mut first_missing: Option<WorkflowDocument> = None;
        for wf in &wfs {
            let has_tg = wf
                .nodes
                .iter()
                .any(|n| n.type_id == "trigger.telegram_message");
            if !wf.enabled || !has_tg {
                continue;
            }
            let stored = self.secret_store.secrets_for_workflow(&wf.id);
            let miss = missing_required_secrets(wf, &stored);
            if miss.is_empty() {
                ready_count += 1;
            } else if first_missing.is_none() {
                first_missing = Some(wf.clone());
            }
        }

        if ready_count == 0 {
            if let Some(target) = first_missing {
                self.guard_listen_toggle.set(true);
                self.bot_listen_btn.set_active(false);
                self.guard_listen_toggle.set(false);
                self.refresh_bot_status_ui();
                self.open_tokens_dialog_for_doc(&target, true, |st| {
                    st.bot_listen_btn.set_active(true);
                });
                return;
            }
            self.guard_listen_toggle.set(true);
            self.bot_listen_btn.set_active(false);
            self.guard_listen_toggle.set(false);
            self.refresh_bot_status_ui();
            self.status_left_lbl
                .set_text("No enabled Telegram Bot workflows found.");
            return;
        }

        self.start_or_sync_triggers();
        let st_weak = Rc::downgrade(self);
        glib::timeout_add_local(std::time::Duration::from_millis(600), move || {
            if let Some(st) = st_weak.upgrade() {
                if st.bot_listen_btn.is_active() {
                    st.refresh_bot_status_ui();
                    glib::ControlFlow::Continue
                } else {
                    st.refresh_bot_status_ui();
                    glib::ControlFlow::Break
                }
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn wire_signals(
        self: &Rc<Self>,
        new_tab_btn: &Button,
        new_btn: &Button,
        open_btn: &Button,
        library_btn: &Button,
        save_btn: &Button,
        export_btn: &Button,
        tokens_btn: &Button,
        validate_btn: &Button,
        zoom_out_btn: &Button,
        zoom_reset_btn: &Button,
        zoom_in_btn: &Button,
        settings_btn: &Button,
        toggle_panel_btn: &Button,
    ) {
        // Canvas callbacks
        {
            let st_w = Rc::downgrade(self);
            self.canvas.set_action_callback(move |act| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                match act {
                    CanvasAction::SelectionChanged(ids) => {
                        let first = ids.first().cloned();
                        st.inspector.show_node(first.as_deref());
                        st.debugger.set_selected_node(first);
                    }
                    CanvasAction::BeforeMutate(lbl) => {
                        st.record_undo_checkpoint(lbl);
                    }
                    CanvasAction::DocumentMutated => {
                        st.notify_document_mutated();
                    }
                    CanvasAction::AddNodeAt {
                        type_id,
                        world_x,
                        world_y,
                    } => {
                        st.add_node_type_at(&type_id, world_x, world_y);
                    }
                    CanvasAction::ToggleBreakpoint(nid) => {
                        st.sync_active_doc_into_tab();
                        let bps = st.canvas.breakpoints();
                        if let Some(ref ctx) = *st.active_run.borrow() {
                            let _ = ctx.handle.update_breakpoints(bps, "run");
                        }
                        st.status_left_lbl
                            .set_text(&format!("Toggled debug breakpoint on `{nid}`"));
                    }
                    CanvasAction::DuplicateSelected => {
                        st.duplicate_selected_nodes();
                    }
                    CanvasAction::DeleteSelected => {
                        st.canvas.delete_selection();
                    }
                    CanvasAction::GroupSelected => {
                        st.group_selected_nodes();
                    }
                    CanvasAction::StatusHint(msg) => {
                        st.status_left_lbl.set_text(&msg);
                    }
                }
            });
        }

        // Inspector callbacks
        {
            let st_w = Rc::downgrade(self);
            self.inspector.set_action_callback(move |act| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                match act {
                    InspectorAction::BeforeMutate(lbl) => {
                        st.record_undo_checkpoint(lbl);
                    }
                    InspectorAction::DocumentMutated => {
                        st.notify_document_mutated();
                    }
                    InspectorAction::PreviewCompiledMkti => {
                        let res = {
                            let doc = st.active_doc.borrow();
                            let reg = st.registry.borrow();
                            compile_workflow(&doc, &reg)
                        };
                        match res {
                            Ok(compiled) => {
                                show_mkti_preview_dialog(
                                    &st.window,
                                    &compiled.workflow_name,
                                    &compiled.mkti_source,
                                );
                            }
                            Err(err) => {
                                st.validate_current();
                                st.status_left_lbl
                                    .set_text(&format!("Cannot compile .mkti yet: {err}"));
                            }
                        }
                    }
                }
            });
        }

        // Debugger callbacks
        {
            let st_w = Rc::downgrade(self);
            self.debugger.set_action_callback(move |act| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                match act {
                    DebuggerAction::FocusNode(nid) => {
                        st.canvas.select_single_node(Some(&nid), true);
                        st.inspector.show_node(Some(&nid));
                    }
                    DebuggerAction::DebugPause => {
                        if let Some(ref ctx) = *st.active_run.borrow() {
                            let _ = ctx.handle.debug_request_pause();
                        }
                    }
                    DebuggerAction::DebugResume => {
                        let seq_opt = st
                            .active_run
                            .borrow()
                            .as_ref()
                            .and_then(|c| c.aggregator.paused_node().map(|(_, s)| *s));
                        if let (Some(seq), Some(ref ctx)) = (seq_opt, &*st.active_run.borrow()) {
                            let _ = ctx.handle.debug_resume(seq);
                        }
                    }
                    DebuggerAction::DebugStepNext => {
                        let seq_opt = st
                            .active_run
                            .borrow()
                            .as_ref()
                            .and_then(|c| c.aggregator.paused_node().map(|(_, s)| *s));
                        if let (Some(seq), Some(ref ctx)) = (seq_opt, &*st.active_run.borrow()) {
                            let _ = ctx.handle.debug_step_next(seq);
                        }
                    }
                    DebuggerAction::DebugStop => {
                        let seq_opt = st
                            .active_run
                            .borrow()
                            .as_ref()
                            .and_then(|c| c.aggregator.paused_node().map(|(_, s)| *s));
                        if let Some(ref ctx) = *st.active_run.borrow() {
                            if let Some(seq) = seq_opt {
                                let _ = ctx.handle.debug_stop(seq);
                            } else {
                                ctx.handle.cancel();
                            }
                        }
                    }
                    DebuggerAction::RerunWorkflow => {
                        if let Err(e) = st.start_run(false) {
                            st.status_left_lbl.set_text(&e);
                        }
                    }
                    DebuggerAction::ClearLog => {}
                }
            });
        }

        // Node library search & filter
        {
            let st_w = Rc::downgrade(self);
            self.lib_search_entry.connect_changed(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.populate_node_library();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            self.lib_cat_dropdown.connect_selected_notify(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.populate_node_library();
                }
            });
        }

        // Toolbar buttons
        {
            let st_w = Rc::downgrade(self);
            let create_new = move || {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                let mut doc = WorkflowDocument::new_empty("New Workflow");
                let trig = {
                    let reg = st.registry.borrow();
                    reg.instantiate("trigger.manual", "t_start".into())
                };
                if let Some(t) = trig {
                    doc.nodes.push(t);
                    doc.set_position("t_start", 64.0, 128.0);
                }
                st.open_workflow_in_new_tab(doc, None);
            };
            let cn1 = create_new.clone();
            new_btn.connect_clicked(move |_| cn1());
            new_tab_btn.connect_clicked(move |_| create_new());
        }

        {
            let st_w = Rc::downgrade(self);
            open_btn.connect_clicked(move |_| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                let dlg = FileDialog::builder().title("Open .flow Workflow").build();
                let st_cl = st_w.clone();
                dlg.open(Some(&st.window), gio::Cancellable::NONE, move |res| {
                    if let (Some(st_inner), Ok(file)) = (st_cl.upgrade(), res) {
                        if let Some(path) = file.path() {
                            if let Err(e) = st_inner.load_workflow_from_path(&path) {
                                st_inner.status_left_lbl.set_text(&e);
                            }
                        }
                    }
                });
            });
        }

        {
            let st_w = Rc::downgrade(self);
            library_btn.connect_clicked(move |_| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                let lib_dir = PathBuf::from(&st.config.borrow().library_dir);
                let _ = fs::create_dir_all(&lib_dir);
                let st_cb = st_w.clone();
                show_workflow_library_dialog(
                    &st.window,
                    &lib_dir,
                    st.store.as_ref(),
                    move |mut doc, path_opt| {
                        if let Some(st_inner) = st_cb.upgrade() {
                            if path_opt.is_none() {
                                let base_id = doc.id.clone();
                                let mut idx = 2usize;
                                while st_inner.tabs.borrow().iter().any(|t| t.doc.id == doc.id) {
                                    doc.id = format!("{base_id}_{idx}");
                                    idx += 1;
                                }
                            }
                            st_inner.open_workflow_in_new_tab(doc, path_opt);
                        }
                    },
                );
            });
        }

        {
            let st_w = Rc::downgrade(self);
            save_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.trigger_save_action();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            export_btn.connect_clicked(move |_| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                let dlg = FileDialog::builder()
                    .title("Export Clean .flow (Secrets Stripped)")
                    .initial_name(format!("{}.flow", st.active_doc.borrow().id))
                    .build();
                let st_cl = st_w.clone();
                dlg.save(Some(&st.window), gio::Cancellable::NONE, move |res| {
                    if let (Some(st_inner), Ok(file)) = (st_cl.upgrade(), res) {
                        if let Some(path) = file.path() {
                            st_inner.sync_active_doc_into_tab();
                            let clean = strip_export_secrets(&st_inner.active_doc.borrow());
                            match clean.save_to_path(&path) {
                                Ok(()) => st_inner.status_left_lbl.set_text(&format!(
                                    "Exported clean .flow (secrets stripped) to {}",
                                    path.display()
                                )),
                                Err(e) => st_inner.status_left_lbl.set_text(&e),
                            }
                        }
                    }
                });
            });
        }
        {
            let st_w = Rc::downgrade(self);
            tokens_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    let doc = st.active_doc.borrow().clone();
                    st.open_tokens_dialog_for_doc(&doc, false, |_| {});
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            self.bot_listen_btn.connect_toggled(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.handle_bot_listen_toggled();
                }
            });
        }

        {
            let st_w = Rc::downgrade(self);
            self.undo_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.undo();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            self.redo_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.redo();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            self.run_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    if let Err(e) = st.start_run(false) {
                        st.status_left_lbl.set_text(&e);
                    }
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            self.debug_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    if let Err(e) = st.start_run(true) {
                        st.status_left_lbl.set_text(&e);
                    }
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            self.stop_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.cancel_active_run();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            validate_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.validate_current();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            zoom_out_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    let z = st.active_doc.borrow().layout.zoom;
                    st.canvas.set_zoom(z / 1.15);
                    st.refresh_header_and_status();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            zoom_reset_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    st.canvas.reset_view();
                    st.refresh_header_and_status();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            zoom_in_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    let z = st.active_doc.borrow().layout.zoom;
                    st.canvas.set_zoom(z * 1.15);
                    st.refresh_header_and_status();
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            toggle_panel_btn.connect_clicked(move |_| {
                if let Some(st) = st_w.upgrade() {
                    let next = !st.debugger.is_visible();
                    st.debugger.set_visible(next);
                }
            });
        }
        {
            let st_w = Rc::downgrade(self);
            self.runtime_btn.connect_clicked(move |_| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                let cfg_snap = st.config.borrow().clone();
                let rt_snap = st.runtime_status.borrow().clone();
                let st_cb = st_w.clone();
                show_runtime_setup_dialog(
                    &st.window,
                    &cfg_snap,
                    &rt_snap,
                    move |new_cfg, new_rt| {
                        if let Some(st_inner) = st_cb.upgrade() {
                            *st_inner.config.borrow_mut() = new_cfg;
                            *st_inner.runtime_status.borrow_mut() = new_rt;
                            st_inner.refresh_runtime_badge();
                            st_inner.refresh_header_and_status();
                            st_inner.start_or_sync_triggers();
                        }
                    },
                );
            });
        }
        {
            let st_w = Rc::downgrade(self);
            settings_btn.connect_clicked(move |_| {
                let Some(st) = st_w.upgrade() else {
                    return;
                };
                let cfg_snap = st.config.borrow().clone();
                let st_cb = st_w.clone();
                show_settings_dialog(&st.window, &cfg_snap, move |new_cfg| {
                    if let Some(st_inner) = st_cb.upgrade() {
                        st_inner.canvas.set_show_minimap(new_cfg.show_minimap);
                        st_inner.active_doc.borrow_mut().layout.snap_to_grid = new_cfg.snap_to_grid;
                        *st_inner.config.borrow_mut() = new_cfg;
                        let _ = st_inner
                            .config
                            .borrow()
                            .save_to_path(&default_config_path());
                    }
                });
            });
        }

        // Window-wide keyboard shortcuts (Ctrl+S, Ctrl+Z, Ctrl+Y / Ctrl+Shift+Z, F5 Run, F6 Debug)
        let win_keys = EventControllerKey::new();
        {
            let st_w = Rc::downgrade(self);
            win_keys.connect_key_pressed(move |_ctrl, key, _code, mods| {
                let Some(st) = st_w.upgrade() else {
                    return Propagation::Proceed;
                };
                if key == Key::F5 {
                    let _ = st.start_run(false);
                    return Propagation::Stop;
                }
                if key == Key::F6 {
                    let _ = st.start_run(true);
                    return Propagation::Stop;
                }
                if key == Key::F11 {
                    if st.window.is_fullscreen() {
                        st.window.unfullscreen();
                    } else {
                        st.window.fullscreen();
                    }
                    return Propagation::Stop;
                }
                if mods.contains(ModifierType::CONTROL_MASK) {
                    let shift = mods.contains(ModifierType::SHIFT_MASK);
                    match key {
                        Key::s | Key::S => {
                            st.trigger_save_action();
                            return Propagation::Stop;
                        }
                        Key::z | Key::Z => {
                            if shift {
                                st.redo();
                            } else {
                                st.undo();
                            }
                            return Propagation::Stop;
                        }
                        Key::y | Key::Y => {
                            st.redo();
                            return Propagation::Stop;
                        }
                        _ => {}
                    }
                }
                Propagation::Proceed
            });
        }
        self.window.add_controller(win_keys);
    }

    fn trigger_save_action(self: &Rc<Self>) {
        let existing_path = {
            let idx = self.active_tab_idx.get();
            self.tabs
                .borrow()
                .get(idx)
                .and_then(|t| t.file_path.clone())
        };
        if let Some(path) = existing_path {
            if let Err(e) = self.save_current_to(&path) {
                self.status_left_lbl.set_text(&e);
            }
            return;
        }

        let lib_dir = PathBuf::from(&self.config.borrow().library_dir);
        let _ = fs::create_dir_all(&lib_dir);
        let slug: String = self
            .active_doc
            .borrow()
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let default_target = lib_dir.join(format!("{slug}.flow"));
        if let Err(e) = self.save_current_to(&default_target) {
            self.status_left_lbl.set_text(&e);
        }
    }
}

pub fn collect_listen_workflows(
    library_dir: &Path,
    open_tabs: &[WorkflowDocument],
) -> Vec<WorkflowDocument> {
    let mut map: BTreeMap<String, WorkflowDocument> = BTreeMap::new();
    if let Ok(rd) = fs::read_dir(library_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) == Some("flow") {
                if let Ok(doc) = WorkflowDocument::load_from_path(&p) {
                    if doc.enabled {
                        map.insert(doc.id.clone(), doc);
                    }
                }
            }
        }
    }
    for tab in open_tabs {
        if tab.enabled {
            map.insert(tab.id.clone(), tab.clone());
        } else {
            map.remove(&tab.id);
        }
    }
    map.into_values().collect()
}
