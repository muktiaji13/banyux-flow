use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, CheckButton, DropDown, Entry, Label, Orientation, ScrolledWindow,
    SpinButton, StringList, TextView, WrapMode,
};

use flow_core::registry::NodeRegistry;
use flow_core::schema::WorkflowDocument;
use flow_core::types::{ParamKind, ParamSpec};

pub enum InspectorAction {
    BeforeMutate(&'static str),
    DocumentMutated,
    PreviewCompiledMkti,
}

type InspectorCallback = Box<dyn Fn(InspectorAction)>;

pub struct NodeInspector {
    root: GtkBox,
    content_box: GtkBox,
    doc: Rc<RefCell<WorkflowDocument>>,
    registry: Rc<RefCell<NodeRegistry>>,
    current_node_id: Rc<RefCell<Option<String>>>,
    suppress_signals: Rc<Cell<bool>>,
    on_action: Rc<RefCell<Option<InspectorCallback>>>,
}

impl NodeInspector {
    pub fn new(
        doc: Rc<RefCell<WorkflowDocument>>,
        registry: Rc<RefCell<NodeRegistry>>,
    ) -> Rc<Self> {
        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("flow-inspector");
        root.set_width_request(236);

        let header = GtkBox::new(Orientation::Horizontal, 6);
        header.set_margin_top(8);
        header.set_margin_bottom(6);
        header.set_margin_start(10);
        header.set_margin_end(10);

        let title = Label::new(Some("INSPECTOR"));
        title.add_css_class("flow-section-title");
        title.set_halign(Align::Start);
        title.set_hexpand(true);
        header.append(&title);

        let mkti_btn = Button::with_label("View .mkti");
        mkti_btn.set_tooltip_text(Some("Preview generated MukutistSh .mkti code"));
        header.append(&mkti_btn);

        root.append(&header);

        let scroll = ScrolledWindow::new();
        scroll.set_vexpand(true);
        scroll.set_hexpand(true);
        scroll.set_hscrollbar_policy(gtk4::PolicyType::Never);
        scroll.set_propagate_natural_width(false);

        let content_box = GtkBox::new(Orientation::Vertical, 8);
        content_box.set_margin_top(4);
        content_box.set_margin_bottom(12);
        content_box.set_margin_start(10);
        content_box.set_margin_end(10);
        scroll.set_child(Some(&content_box));
        root.append(&scroll);

        let inspector = Rc::new(Self {
            root,
            content_box,
            doc,
            registry,
            current_node_id: Rc::new(RefCell::new(None)),
            suppress_signals: Rc::new(Cell::new(false)),
            on_action: Rc::new(RefCell::new(None)),
        });

        {
            let insp = Rc::clone(&inspector);
            mkti_btn.connect_clicked(move |_| {
                insp.emit(InspectorAction::PreviewCompiledMkti);
            });
        }

        inspector.show_node(None);
        inspector
    }

    pub fn widget(&self) -> &GtkBox {
        &self.root
    }

    pub fn set_action_callback<F: Fn(InspectorAction) + 'static>(&self, cb: F) {
        *self.on_action.borrow_mut() = Some(Box::new(cb));
    }

    fn emit(&self, action: InspectorAction) {
        if let Some(ref cb) = *self.on_action.borrow() {
            cb(action);
        }
    }

    pub fn current_node_id(&self) -> Option<String> {
        self.current_node_id.borrow().clone()
    }

    pub fn show_node(self: &Rc<Self>, node_id: Option<&str>) {
        *self.current_node_id.borrow_mut() = node_id.map(str::to_string);
        self.suppress_signals.set(true);

        while let Some(child) = self.content_box.first_child() {
            self.content_box.remove(&child);
        }

        let Some(nid) = node_id else {
            self.populate_workflow_overview();
            self.suppress_signals.set(false);
            return;
        };

        let snapshot = {
            let doc = self.doc.borrow();
            let reg = self.registry.borrow();
            doc.node_by_id(nid).cloned().map(|n| {
                let spec = reg.get(&n.type_id).cloned();
                (n, spec)
            })
        };

        let Some((node, spec_opt)) = snapshot else {
            self.populate_workflow_overview();
            self.suppress_signals.set(false);
            return;
        };

        // 1. Node Identity Card
        let id_card = GtkBox::new(Orientation::Vertical, 4);
        id_card.add_css_class("flow-card");

        let type_lbl = Label::new(Some(&format!(
            "{} · v{}",
            node.type_id,
            spec_opt
                .as_ref()
                .map(|s| s.version.as_str())
                .unwrap_or("1.0")
        )));
        type_lbl.add_css_class("flow-muted");
        type_lbl.set_halign(Align::Start);
        type_lbl.set_selectable(true);
        id_card.append(&type_lbl);

        let name_lbl = Label::new(Some("Display Name"));
        name_lbl.set_halign(Align::Start);
        id_card.append(&name_lbl);

        let name_entry = Entry::new();
        name_entry.set_text(&node.name);
        {
            let insp = Rc::clone(self);
            let nid_s = node.id.clone();
            name_entry.connect_changed(move |ent| {
                if insp.suppress_signals.get() {
                    return;
                }
                let txt = ent.text().to_string();
                insp.emit(InspectorAction::BeforeMutate("Rename Node"));
                if let Some(n) = insp.doc.borrow_mut().node_by_id_mut(&nid_s) {
                    n.name = txt;
                }
                insp.emit(InspectorAction::DocumentMutated);
            });
        }
        id_card.append(&name_entry);

        if let Some(ref spec) = spec_opt {
            let desc = Label::new(Some(&spec.description));
            desc.add_css_class("flow-muted");
            desc.set_wrap(true);
            desc.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
            desc.set_halign(Align::Start);
            desc.set_xalign(0.0);
            id_card.append(&desc);
        }
        self.content_box.append(&id_card);

        // 2. Dynamic Parameters Section
        if let Some(ref spec) = spec_opt {
            if !spec.params.is_empty() {
                let p_title = Label::new(Some("PARAMETERS"));
                p_title.add_css_class("flow-section-title");
                p_title.set_halign(Align::Start);
                self.content_box.append(&p_title);

                for p_spec in &spec.params {
                    let cur_val = node
                        .params
                        .get(&p_spec.key)
                        .cloned()
                        .unwrap_or_else(|| p_spec.default_value.clone());
                    let p_widget = self.build_param_control(&node.id, p_spec, &cur_val);
                    self.content_box.append(&p_widget);
                }
            }

            // 3. Ports Summary Card
            let ports_card = GtkBox::new(Orientation::Vertical, 4);
            ports_card.add_css_class("flow-card");
            let pt_title = Label::new(Some("INPUT & OUTPUT PORTS"));
            pt_title.add_css_class("flow-section-title");
            pt_title.set_halign(Align::Start);
            ports_card.append(&pt_title);

            let in_summary = if spec.inputs.is_empty() {
                "Inputs: none (Trigger root)".to_string()
            } else {
                let names: Vec<String> = spec
                    .inputs
                    .iter()
                    .map(|p| format!("{} ({})", p.name, p.data_type.label()))
                    .collect();
                format!("Inputs: {}", names.join(", "))
            };
            let in_lbl = Label::new(Some(&in_summary));
            in_lbl.add_css_class("flow-muted");
            in_lbl.set_wrap(true);
            in_lbl.set_halign(Align::Start);
            in_lbl.set_xalign(0.0);
            ports_card.append(&in_lbl);

            let out_names: Vec<String> = spec
                .outputs
                .iter()
                .map(|p| format!("{} ({})", p.name, p.data_type.label()))
                .collect();
            let out_lbl = Label::new(Some(&format!("Outputs: {}", out_names.join(", "))));
            out_lbl.add_css_class("flow-muted");
            out_lbl.set_wrap(true);
            out_lbl.set_halign(Align::Start);
            out_lbl.set_xalign(0.0);
            ports_card.append(&out_lbl);

            let map_lbl = Label::new(Some(&format!("MukutistSh: {}", spec.mkti_mapping)));
            map_lbl.add_css_class("flow-muted");
            map_lbl.set_wrap(true);
            map_lbl.set_halign(Align::Start);
            map_lbl.set_xalign(0.0);
            ports_card.append(&map_lbl);

            if !spec.documentation.is_empty() {
                let doc_lbl = Label::new(Some(&spec.documentation));
                doc_lbl.add_css_class("flow-muted");
                doc_lbl.set_wrap(true);
                doc_lbl.set_halign(Align::Start);
                doc_lbl.set_xalign(0.0);
                ports_card.append(&doc_lbl);
            }
            self.content_box.append(&ports_card);
        }

        // 4. Advanced Error & Retry Settings
        let adv_card = GtkBox::new(Orientation::Vertical, 5);
        adv_card.add_css_class("flow-card");
        let adv_title = Label::new(Some("ERROR HANDLING & RETRY"));
        adv_title.add_css_class("flow-section-title");
        adv_title.set_halign(Align::Start);
        adv_card.append(&adv_title);

        let cont_chk = CheckButton::with_label("Continue workflow on error");
        cont_chk.set_active(node.continue_on_error);
        {
            let insp = Rc::clone(self);
            let nid_s = node.id.clone();
            cont_chk.connect_toggled(move |chk| {
                if insp.suppress_signals.get() {
                    return;
                }
                insp.emit(InspectorAction::BeforeMutate("Toggle Continue On Error"));
                if let Some(n) = insp.doc.borrow_mut().node_by_id_mut(&nid_s) {
                    n.continue_on_error = chk.is_active();
                }
                insp.emit(InspectorAction::DocumentMutated);
            });
        }
        adv_card.append(&cont_chk);

        let retry_row = GtkBox::new(Orientation::Horizontal, 6);
        let retry_lbl = Label::new(Some("Auto-retries:"));
        retry_lbl.set_halign(Align::Start);
        retry_lbl.set_hexpand(true);
        let retry_spin = SpinButton::with_range(0.0, 10.0, 1.0);
        retry_spin.set_value(f64::from(node.retry_count));
        {
            let insp = Rc::clone(self);
            let nid_s = node.id.clone();
            retry_spin.connect_value_changed(move |sp| {
                if insp.suppress_signals.get() {
                    return;
                }
                insp.emit(InspectorAction::BeforeMutate("Set Retry Count"));
                if let Some(n) = insp.doc.borrow_mut().node_by_id_mut(&nid_s) {
                    n.retry_count = sp.value().max(0.0) as u32;
                }
                insp.emit(InspectorAction::DocumentMutated);
            });
        }
        retry_row.append(&retry_lbl);
        retry_row.append(&retry_spin);
        adv_card.append(&retry_row);

        let reset_btn = Button::with_label("Reset Node Parameters to Defaults");
        {
            let insp = Rc::clone(self);
            let nid_s = node.id.clone();
            let type_s = node.type_id.clone();
            reset_btn.connect_clicked(move |_| {
                let defaults = {
                    let reg = insp.registry.borrow();
                    reg.instantiate(&type_s, nid_s.clone())
                        .map(|inst| inst.params)
                };
                if let Some(def_params) = defaults {
                    insp.emit(InspectorAction::BeforeMutate("Reset Node Defaults"));
                    if let Some(n) = insp.doc.borrow_mut().node_by_id_mut(&nid_s) {
                        n.params = def_params;
                    }
                    insp.emit(InspectorAction::DocumentMutated);
                    insp.show_node(Some(&nid_s));
                }
            });
        }
        adv_card.append(&reset_btn);
        self.content_box.append(&adv_card);

        self.suppress_signals.set(false);
    }

    fn populate_workflow_overview(self: &Rc<Self>) {
        let doc_snap = self.doc.borrow().clone();
        let card = GtkBox::new(Orientation::Vertical, 6);
        card.add_css_class("flow-card");

        let sub = Label::new(Some("WORKFLOW PROPERTIES"));
        sub.add_css_class("flow-section-title");
        sub.set_halign(Align::Start);
        card.append(&sub);

        let name_lbl = Label::new(Some("Workflow Name"));
        name_lbl.set_halign(Align::Start);
        card.append(&name_lbl);

        let name_entry = Entry::new();
        name_entry.set_text(&doc_snap.name);
        {
            let insp = Rc::clone(self);
            name_entry.connect_changed(move |ent| {
                if insp.suppress_signals.get() {
                    return;
                }
                let val = ent.text().to_string();
                insp.emit(InspectorAction::BeforeMutate("Rename Workflow"));
                insp.doc.borrow_mut().name = val;
                insp.emit(InspectorAction::DocumentMutated);
            });
        }
        card.append(&name_entry);

        let grp_lbl = Label::new(Some("Library Group / Folder"));
        grp_lbl.set_halign(Align::Start);
        card.append(&grp_lbl);

        let grp_entry = Entry::new();
        grp_entry.set_text(&doc_snap.category_group);
        {
            let insp = Rc::clone(self);
            grp_entry.connect_changed(move |ent| {
                if insp.suppress_signals.get() {
                    return;
                }
                let val = ent.text().to_string();
                insp.doc.borrow_mut().category_group = val;
                insp.emit(InspectorAction::DocumentMutated);
            });
        }
        card.append(&grp_entry);

        let en_chk = CheckButton::with_label("Enable Triggers & Schedules");
        en_chk.set_active(doc_snap.enabled);
        {
            let insp = Rc::clone(self);
            en_chk.connect_toggled(move |chk| {
                if insp.suppress_signals.get() {
                    return;
                }
                insp.doc.borrow_mut().enabled = chk.is_active();
                insp.emit(InspectorAction::DocumentMutated);
            });
        }
        card.append(&en_chk);

        let bg_chk = CheckButton::with_label("Allow background run (`watch-triggers`)");
        bg_chk.set_active(doc_snap.settings.allow_background_execution);
        {
            let insp = Rc::clone(self);
            bg_chk.connect_toggled(move |chk| {
                if insp.suppress_signals.get() {
                    return;
                }
                insp.doc.borrow_mut().settings.allow_background_execution = chk.is_active();
                insp.emit(InspectorAction::DocumentMutated);
            });
        }
        card.append(&bg_chk);

        let stats = Label::new(Some(&format!(
            "Nodes: {} · Connections: {}\nTimeout: {}s · Loop cap: {}",
            doc_snap.nodes.len(),
            doc_snap.connections.len(),
            doc_snap.settings.timeout_secs,
            doc_snap.settings.max_loop_iterations
        )));
        stats.add_css_class("flow-muted");
        stats.set_halign(Align::Start);
        stats.set_xalign(0.0);
        card.append(&stats);

        let hint = Label::new(Some(
            "Select any node on the canvas to inspect and configure its parameters, ports, breakpoints, and MukutistSh mapping.",
        ));
        hint.add_css_class("flow-muted");
        hint.set_wrap(true);
        hint.set_halign(Align::Start);
        hint.set_xalign(0.0);
        card.append(&hint);

        self.content_box.append(&card);
    }

    fn build_param_control(
        self: &Rc<Self>,
        node_id: &str,
        p_spec: &ParamSpec,
        cur_val: &serde_json::Value,
    ) -> GtkBox {
        let card = GtkBox::new(Orientation::Vertical, 4);
        card.add_css_class("flow-card");

        let title_str = if p_spec.required {
            format!("{} *", p_spec.label)
        } else {
            p_spec.label.clone()
        };
        let lbl = Label::new(Some(&title_str));
        lbl.set_halign(Align::Start);
        card.append(&lbl);

        let nid = node_id.to_string();
        let key = p_spec.key.clone();

        match &p_spec.kind {
            ParamKind::Text | ParamKind::FilePath | ParamKind::Secret => {
                let entry = Entry::new();
                entry.set_text(cur_val.as_str().unwrap_or(""));
                if p_spec.kind == ParamKind::Secret {
                    entry.set_visibility(false);
                    entry.set_placeholder_text(Some("Secret (redacted from logs)"));
                }
                let insp = Rc::clone(self);
                entry.connect_changed(move |ent| {
                    if insp.suppress_signals.get() {
                        return;
                    }
                    let v = serde_json::Value::String(ent.text().to_string());
                    insp.update_node_param(&nid, &key, v);
                });
                card.append(&entry);
            }
            ParamKind::Number => {
                let spin = SpinButton::with_range(-1_000_000_000.0, 1_000_000_000.0, 1.0);
                spin.set_digits(2);
                spin.set_value(cur_val.as_f64().unwrap_or(0.0));
                let insp = Rc::clone(self);
                spin.connect_value_changed(move |sp| {
                    if insp.suppress_signals.get() {
                        return;
                    }
                    let v = serde_json::json!(sp.value());
                    insp.update_node_param(&nid, &key, v);
                });
                card.append(&spin);
            }
            ParamKind::Boolean => {
                let chk = CheckButton::with_label("Enabled");
                chk.set_active(cur_val.as_bool().unwrap_or(false));
                let insp = Rc::clone(self);
                chk.connect_toggled(move |c| {
                    if insp.suppress_signals.get() {
                        return;
                    }
                    insp.update_node_param(&nid, &key, serde_json::Value::Bool(c.is_active()));
                });
                card.append(&chk);
            }
            ParamKind::Select(options) => {
                let refs: Vec<&str> = options.iter().map(String::as_str).collect();
                let list = StringList::new(&refs);
                let dd = DropDown::new(Some(list), gtk4::Expression::NONE);
                let cur_s = cur_val.as_str().unwrap_or("");
                if let Some(pos) = options.iter().position(|o| o == cur_s) {
                    dd.set_selected(pos as u32);
                }
                let opts_cl = options.clone();
                let insp = Rc::clone(self);
                dd.connect_selected_notify(move |d| {
                    if insp.suppress_signals.get() {
                        return;
                    }
                    let idx = d.selected() as usize;
                    if let Some(chosen) = opts_cl.get(idx) {
                        insp.update_node_param(
                            &nid,
                            &key,
                            serde_json::Value::String(chosen.clone()),
                        );
                    }
                });
                card.append(&dd);
            }
            ParamKind::MultilineCode => {
                let tv = TextView::new();
                tv.set_monospace(true);
                tv.set_wrap_mode(WrapMode::WordChar);
                tv.set_top_margin(5);
                tv.set_bottom_margin(5);
                tv.set_left_margin(6);
                tv.set_right_margin(6);
                let buf = tv.buffer();
                buf.set_text(cur_val.as_str().unwrap_or(""));

                let sc = ScrolledWindow::new();
                sc.set_min_content_height(92);
                sc.set_max_content_height(160);
                sc.set_child(Some(&tv));

                let insp = Rc::clone(self);
                buf.connect_changed(move |b| {
                    if insp.suppress_signals.get() {
                        return;
                    }
                    let txt = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
                    insp.update_node_param(&nid, &key, serde_json::Value::String(txt));
                });
                card.append(&sc);
            }
        }

        if !p_spec.description.is_empty() {
            let desc = Label::new(Some(&p_spec.description));
            desc.add_css_class("flow-muted");
            desc.set_wrap(true);
            desc.set_halign(Align::Start);
            desc.set_xalign(0.0);
            card.append(&desc);
        }

        card
    }

    pub fn update_node_param(&self, node_id: &str, key: &str, val: serde_json::Value) {
        self.emit(InspectorAction::BeforeMutate("Edit Parameter"));
        if let Some(node) = self.doc.borrow_mut().node_by_id_mut(node_id) {
            node.params.insert(key.to_string(), val);
        }
        self.emit(InspectorAction::DocumentMutated);
    }
}
