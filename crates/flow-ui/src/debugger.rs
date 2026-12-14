use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Label, Notebook, Orientation, PolicyType, ScrolledWindow,
    TextView, WrapMode,
};

use flow_core::types::NodeExecStatus;
use flow_core::validator::{IssueSeverity, ValidationIssue, ValidationReport};
use flow_runtime::store::{ExecutionHistoryRecord, NodeRunSummary};

pub enum DebuggerAction {
    FocusNode(String),
    DebugResume,
    DebugStepNext,
    DebugPause,
    DebugStop,
    RerunWorkflow,
    ClearLog,
}

type DebuggerCallback = Box<dyn Fn(DebuggerAction)>;

pub struct ExecutionDebuggerPanel {
    root: GtkBox,
    notebook: Notebook,
    status_badge: Label,
    duration_lbl: Label,
    pause_btn: Button,
    resume_btn: Button,
    step_btn: Button,
    stop_btn: Button,
    rerun_btn: Button,
    log_view: TextView,
    io_view: TextView,
    validation_box: GtkBox,
    history_box: GtkBox,
    latest_summaries: Rc<RefCell<BTreeMap<String, NodeRunSummary>>>,
    latest_vars: Rc<RefCell<serde_json::Value>>,
    selected_node_id: Rc<RefCell<Option<String>>>,
    on_action: Rc<RefCell<Option<DebuggerCallback>>>,
}

impl ExecutionDebuggerPanel {
    pub fn new() -> Rc<Self> {
        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("flow-bottom-panel");
        root.set_height_request(120);

        let bar = GtkBox::new(Orientation::Horizontal, 6);
        bar.set_margin_top(5);
        bar.set_margin_bottom(5);
        bar.set_margin_start(8);
        bar.set_margin_end(8);

        let title = Label::new(Some("EXECUTION & DEBUGGER"));
        title.add_css_class("flow-section-title");
        bar.append(&title);

        let status_badge = Label::new(Some("Idle"));
        status_badge.add_css_class("flow-muted");
        bar.append(&status_badge);

        let duration_lbl = Label::new(Some("0 ms"));
        duration_lbl.add_css_class("flow-muted");
        duration_lbl.set_hexpand(true);
        duration_lbl.set_halign(Align::Start);
        bar.append(&duration_lbl);

        let pause_btn = Button::with_label("Pause");
        pause_btn.set_sensitive(false);
        let resume_btn = Button::with_label("Resume");
        resume_btn.add_css_class("flow-btn-primary");
        resume_btn.set_sensitive(false);
        let step_btn = Button::with_label("Step Next");
        step_btn.add_css_class("flow-btn-cyan");
        step_btn.set_sensitive(false);
        let stop_btn = Button::with_label("Stop");
        stop_btn.add_css_class("flow-btn-danger");
        stop_btn.set_sensitive(false);
        let rerun_btn = Button::with_label("Re-run");
        let clear_btn = Button::with_label("Clear Log");

        bar.append(&pause_btn);
        bar.append(&resume_btn);
        bar.append(&step_btn);
        bar.append(&stop_btn);
        bar.append(&rerun_btn);
        bar.append(&clear_btn);
        let bar_scroll = ScrolledWindow::new();
        bar_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
        bar_scroll.set_propagate_natural_width(false);
        bar_scroll.set_child(Some(&bar));
        root.append(&bar_scroll);

        let notebook = Notebook::new();
        notebook.set_vexpand(true);
        notebook.set_hexpand(true);

        // Tab 1: Execution Log
        let log_view = TextView::new();
        log_view.set_editable(false);
        log_view.set_monospace(true);
        log_view.set_wrap_mode(WrapMode::WordChar);
        log_view.add_css_class("flow-log-view");
        log_view.set_top_margin(6);
        log_view.set_bottom_margin(6);
        log_view.set_left_margin(8);
        log_view.set_right_margin(8);
        let log_scroll = ScrolledWindow::new();
        log_scroll.set_vexpand(true);
        log_scroll.set_child(Some(&log_view));
        notebook.append_page(&log_scroll, Some(&Label::new(Some("Execution Log"))));

        // Tab 2: Selected Node Input / Output & Variables
        let io_view = TextView::new();
        io_view.set_editable(false);
        io_view.set_monospace(true);
        io_view.set_wrap_mode(WrapMode::WordChar);
        io_view.add_css_class("flow-log-view");
        io_view.set_top_margin(6);
        io_view.set_bottom_margin(6);
        io_view.set_left_margin(8);
        io_view.set_right_margin(8);
        let io_scroll = ScrolledWindow::new();
        io_scroll.set_vexpand(true);
        io_scroll.set_child(Some(&io_view));
        notebook.append_page(&io_scroll, Some(&Label::new(Some("Node I/O & Variables"))));

        // Tab 3: Validation Issues (click to jump directly to offending node!)
        let validation_box = GtkBox::new(Orientation::Vertical, 4);
        validation_box.set_margin_top(6);
        validation_box.set_margin_bottom(6);
        validation_box.set_margin_start(8);
        validation_box.set_margin_end(8);
        let val_scroll = ScrolledWindow::new();
        val_scroll.set_vexpand(true);
        val_scroll.set_child(Some(&validation_box));
        notebook.append_page(&val_scroll, Some(&Label::new(Some("Validation"))));

        // Tab 4: SQLite Execution History
        let history_box = GtkBox::new(Orientation::Vertical, 4);
        history_box.set_margin_top(6);
        history_box.set_margin_bottom(6);
        history_box.set_margin_start(8);
        history_box.set_margin_end(8);
        let hist_scroll = ScrolledWindow::new();
        hist_scroll.set_vexpand(true);
        hist_scroll.set_child(Some(&history_box));
        notebook.append_page(&hist_scroll, Some(&Label::new(Some("Execution History"))));

        root.append(&notebook);

        let panel = Rc::new(Self {
            root,
            notebook,
            status_badge,
            duration_lbl,
            pause_btn,
            resume_btn,
            step_btn,
            stop_btn,
            rerun_btn,
            log_view,
            io_view,
            validation_box,
            history_box,
            latest_summaries: Rc::new(RefCell::new(BTreeMap::new())),
            latest_vars: Rc::new(RefCell::new(serde_json::json!({}))),
            selected_node_id: Rc::new(RefCell::new(None)),
            on_action: Rc::new(RefCell::new(None)),
        });

        {
            let p = Rc::clone(&panel);
            panel.pause_btn.connect_clicked(move |_| {
                p.emit(DebuggerAction::DebugPause);
            });
        }
        {
            let p = Rc::clone(&panel);
            panel.resume_btn.connect_clicked(move |_| {
                p.emit(DebuggerAction::DebugResume);
            });
        }
        {
            let p = Rc::clone(&panel);
            panel.step_btn.connect_clicked(move |_| {
                p.emit(DebuggerAction::DebugStepNext);
            });
        }
        {
            let p = Rc::clone(&panel);
            panel.stop_btn.connect_clicked(move |_| {
                p.emit(DebuggerAction::DebugStop);
            });
        }
        {
            let p = Rc::clone(&panel);
            panel.rerun_btn.connect_clicked(move |_| {
                p.emit(DebuggerAction::RerunWorkflow);
            });
        }
        {
            let p = Rc::clone(&panel);
            clear_btn.connect_clicked(move |_| {
                p.log_view.buffer().set_text("");
                p.emit(DebuggerAction::ClearLog);
            });
        }

        panel.refresh_io_inspector();
        panel
    }

    pub fn widget(&self) -> &GtkBox {
        &self.root
    }

    pub fn set_action_callback<F: Fn(DebuggerAction) + 'static>(&self, cb: F) {
        *self.on_action.borrow_mut() = Some(Box::new(cb));
    }

    fn emit(&self, action: DebuggerAction) {
        if let Some(ref cb) = *self.on_action.borrow() {
            cb(action);
        }
    }

    pub fn set_visible(&self, vis: bool) {
        self.root.set_visible(vis);
    }

    pub fn is_visible(&self) -> bool {
        self.root.is_visible()
    }

    pub fn show_tab(&self, page_idx: u32) {
        self.root.set_visible(true);
        self.notebook.set_current_page(Some(page_idx));
    }

    pub fn set_controls_state(
        &self,
        is_running: bool,
        is_debug_mode: bool,
        is_paused: bool,
        status_text: &str,
        duration_ms: u64,
    ) {
        self.status_badge.set_text(status_text);
        self.duration_lbl
            .set_text(&format!("Duration: {duration_ms} ms"));
        self.pause_btn
            .set_sensitive(is_running && is_debug_mode && !is_paused);
        self.resume_btn
            .set_sensitive(is_running && is_debug_mode && is_paused);
        self.step_btn
            .set_sensitive(is_running && is_debug_mode && is_paused);
        self.stop_btn.set_sensitive(is_running);
        self.rerun_btn.set_sensitive(!is_running);
    }

    pub fn set_logs(&self, lines: &[String]) {
        let joined = lines.join("\n");
        let buf = self.log_view.buffer();
        buf.set_text(&joined);
    }

    pub fn append_log_line(&self, line: &str) {
        let buf = self.log_view.buffer();
        let mut end = buf.end_iter();
        if buf.char_count() > 0 {
            buf.insert(&mut end, "\n");
        }
        buf.insert(&mut end, line);
    }

    pub fn update_run_snapshot(
        &self,
        summaries: BTreeMap<String, NodeRunSummary>,
        vars: serde_json::Value,
    ) {
        *self.latest_summaries.borrow_mut() = summaries;
        *self.latest_vars.borrow_mut() = vars;
        self.refresh_io_inspector();
    }

    pub fn set_selected_node(&self, node_id: Option<String>) {
        *self.selected_node_id.borrow_mut() = node_id;
        self.refresh_io_inspector();
    }

    fn refresh_io_inspector(&self) {
        let sel = self.selected_node_id.borrow().clone();
        let summaries = self.latest_summaries.borrow();
        let vars = self.latest_vars.borrow();
        let vars_pretty = serde_json::to_string_pretty(&*vars).unwrap_or_else(|_| "{}".to_string());

        let text = if let Some(nid) = sel {
            if let Some(s) = summaries.get(&nid) {
                format!(
                    "Node: {}\nStatus: {} ({} ms)\nError: {}\n\n--- INPUT DATA ---\n{}\n\n--- OUTPUT DATA ---\n{}\n\n--- WORKFLOW VARIABLES ---\n{}",
                    s.node_id,
                    s.status.label(),
                    s.duration_ms,
                    s.error.as_deref().unwrap_or("none"),
                    if s.input_json.is_empty() { "{}" } else { &s.input_json },
                    if s.output_json.is_empty() { "{}" } else { &s.output_json },
                    vars_pretty
                )
            } else {
                format!(
                    "Node `{nid}` selected (no execution data recorded yet).\n\n--- WORKFLOW VARIABLES ---\n{vars_pretty}"
                )
            }
        } else {
            format!(
                "Select a node on the canvas to inspect its last execution input, output, duration, and errors.\n\n--- WORKFLOW VARIABLES ---\n{vars_pretty}"
            )
        };
        self.io_view.buffer().set_text(&text);
    }

    pub fn show_validation_report(self: &Rc<Self>, report: &ValidationReport) {
        while let Some(c) = self.validation_box.first_child() {
            self.validation_box.remove(&c);
        }

        if report.issues.is_empty() {
            let ok_lbl = Label::new(Some(
                "Validation passed with 0 errors and 0 warnings. Workflow is ready for MukutistSh compilation.",
            ));
            ok_lbl.set_halign(Align::Start);
            self.validation_box.append(&ok_lbl);
            return;
        }

        for issue in &report.issues {
            let row = self.build_issue_row(issue);
            self.validation_box.append(&row);
        }
    }

    fn build_issue_row(self: &Rc<Self>, issue: &ValidationIssue) -> GtkBox {
        let row = GtkBox::new(Orientation::Horizontal, 8);
        row.add_css_class("flow-card");

        let sev = match issue.severity {
            IssueSeverity::Error => "ERROR",
            IssueSeverity::Warning => "WARN",
        };
        let txt = Label::new(Some(&format!("[{sev} · {}] {}", issue.code, issue.message)));
        txt.set_halign(Align::Start);
        txt.set_hexpand(true);
        txt.set_wrap(true);
        txt.set_xalign(0.0);
        row.append(&txt);

        if let Some(ref nid) = issue.node_id {
            let jump_btn = Button::with_label(&format!("Go to {nid}"));
            let p = Rc::clone(self);
            let nid_cl = nid.clone();
            jump_btn.connect_clicked(move |_| {
                p.emit(DebuggerAction::FocusNode(nid_cl.clone()));
            });
            row.append(&jump_btn);
        }
        row
    }

    pub fn populate_history(self: &Rc<Self>, runs: &[ExecutionHistoryRecord]) {
        while let Some(c) = self.history_box.first_child() {
            self.history_box.remove(&c);
        }

        if runs.is_empty() {
            let empty = Label::new(Some("No execution runs stored in SQLite history yet."));
            empty.add_css_class("flow-muted");
            empty.set_halign(Align::Start);
            self.history_box.append(&empty);
            return;
        }

        for rec in runs {
            let row = GtkBox::new(Orientation::Horizontal, 8);
            row.add_css_class("flow-card");

            let ok_count = rec
                .node_summaries
                .values()
                .filter(|n| n.status == NodeExecStatus::Success)
                .count();
            let summary = format!(
                "{} · [{}] mode={} · {} ms · {}/{} nodes succeeded{}",
                rec.workflow_name,
                rec.status.to_ascii_uppercase(),
                rec.mode,
                rec.duration_ms,
                ok_count,
                rec.node_summaries.len(),
                rec.error_summary
                    .as_ref()
                    .map(|e| format!(" · Error: {e}"))
                    .unwrap_or_default()
            );
            let lbl = Label::new(Some(&summary));
            lbl.set_halign(Align::Start);
            lbl.set_hexpand(true);
            lbl.set_wrap(true);
            lbl.set_xalign(0.0);
            row.append(&lbl);

            let inspect_btn = Button::with_label("Load Logs");
            let p = Rc::clone(self);
            let rec_cl = rec.clone();
            inspect_btn.connect_clicked(move |_| {
                p.set_logs(&rec_cl.logs);
                p.update_run_snapshot(rec_cl.node_summaries.clone(), serde_json::json!({}));
                p.show_tab(0);
            });
            row.append(&inspect_btn);

            self.history_box.append(&row);
        }
    }
}
