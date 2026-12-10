use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::rc::Rc;

use gtk4::cairo;
use gtk4::gdk::{self, Key, ModifierType};
use gtk4::glib::{self, Propagation};
use gtk4::prelude::*;
use gtk4::{
    DrawingArea, DropTarget, EventControllerKey, EventControllerMotion, EventControllerScroll,
    EventControllerScrollFlags, GestureClick, GestureDrag, Popover,
};

use flow_core::registry::NodeRegistry;
use flow_core::schema::{CanvasGroup, Connection, NodePosition, WorkflowDocument};
use flow_core::types::{FlowValueType, NodeCategory, NodeExecStatus};

pub const NODE_WIDTH: f64 = 216.0;
pub const HEADER_HEIGHT: f64 = 28.0;
pub const PORT_ROW_HEIGHT: f64 = 21.0;
pub const FOOTER_HEIGHT: f64 = 22.0;
pub const PORT_HIT_RADIUS: f64 = 10.0;

#[derive(Debug, Clone)]
pub enum CanvasAction {
    SelectionChanged(Vec<String>),
    BeforeMutate(&'static str),
    DocumentMutated,
    AddNodeAt {
        type_id: String,
        world_x: f64,
        world_y: f64,
    },
    ToggleBreakpoint(String),
    DuplicateSelected,
    DeleteSelected,
    GroupSelected,
    StatusHint(String),
}

#[derive(Debug, Clone, PartialEq)]
enum DragOperation {
    None,
    MoveNodes {
        initial_positions: Vec<(String, NodePosition)>,
        recorded_undo: bool,
    },
    ConnectWire {
        from_node: String,
        from_port: String,
        from_type: FlowValueType,
        start_x: f64,
        start_y: f64,
        cur_x: f64,
        cur_y: f64,
    },
    PanCanvas {
        orig_pan_x: f64,
        orig_pan_y: f64,
    },
    RubberBand {
        start_world_x: f64,
        start_world_y: f64,
        cur_world_x: f64,
        cur_world_y: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortAnchor {
    pub node_id: String,
    pub port_name: String,
    pub is_output: bool,
    pub data_type: FlowValueType,
}

type CanvasCallback = Box<dyn Fn(CanvasAction)>;

pub struct FlowCanvas {
    area: DrawingArea,
    doc: Rc<RefCell<WorkflowDocument>>,
    registry: Rc<RefCell<NodeRegistry>>,
    selected_nodes: Rc<RefCell<BTreeSet<String>>>,
    selected_connection: Rc<RefCell<Option<String>>>,
    node_statuses: Rc<RefCell<BTreeMap<String, (NodeExecStatus, u64)>>>,
    breakpoints: Rc<RefCell<BTreeSet<String>>>,
    show_minimap: Rc<Cell<bool>>,
    space_held: Rc<Cell<bool>>,
    hover_port: Rc<RefCell<Option<PortAnchor>>>,
    drag_op: Rc<RefCell<DragOperation>>,
    on_action: Rc<RefCell<Option<CanvasCallback>>>,
}

impl FlowCanvas {
    pub fn new(
        doc: Rc<RefCell<WorkflowDocument>>,
        registry: Rc<RefCell<NodeRegistry>>,
    ) -> Rc<Self> {
        let area = DrawingArea::new();
        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_focusable(true);
        area.set_can_focus(true);
        area.set_content_width(640);
        area.set_content_height(420);

        let canvas = Rc::new(Self {
            area,
            doc,
            registry,
            selected_nodes: Rc::new(RefCell::new(BTreeSet::new())),
            selected_connection: Rc::new(RefCell::new(None)),
            node_statuses: Rc::new(RefCell::new(BTreeMap::new())),
            breakpoints: Rc::new(RefCell::new(BTreeSet::new())),
            show_minimap: Rc::new(Cell::new(true)),
            space_held: Rc::new(Cell::new(false)),
            hover_port: Rc::new(RefCell::new(None)),
            drag_op: Rc::new(RefCell::new(DragOperation::None)),
            on_action: Rc::new(RefCell::new(None)),
        });

        canvas.setup_drawing();
        canvas.setup_controllers();
        canvas
    }

    pub fn widget(&self) -> &DrawingArea {
        &self.area
    }

    pub fn set_action_callback<F: Fn(CanvasAction) + 'static>(&self, cb: F) {
        *self.on_action.borrow_mut() = Some(Box::new(cb));
    }

    fn emit(&self, action: CanvasAction) {
        let cb_opt = self.on_action.borrow();
        if let Some(ref cb) = *cb_opt {
            cb(action);
        }
    }

    pub fn queue_redraw(&self) {
        self.area.queue_draw();
    }

    pub fn set_show_minimap(&self, show: bool) {
        self.show_minimap.set(show);
        self.area.queue_draw();
    }

    pub fn selected_node_ids(&self) -> Vec<String> {
        self.selected_nodes.borrow().iter().cloned().collect()
    }

    pub fn select_single_node(&self, node_id: Option<&str>, center_view: bool) {
        {
            let mut sel = self.selected_nodes.borrow_mut();
            sel.clear();
            if let Some(id) = node_id {
                sel.insert(id.to_string());
            }
            *self.selected_connection.borrow_mut() = None;
        }
        if center_view {
            if let Some(id) = node_id {
                self.center_on_node(id);
            }
        }
        let ids = self.selected_node_ids();
        self.area.queue_draw();
        self.emit(CanvasAction::SelectionChanged(ids));
    }

    pub fn center_on_node(&self, node_id: &str) {
        let mut doc = self.doc.borrow_mut();
        let pos = doc.position_of(node_id);
        let w = f64::from(self.area.width().max(640));
        let h = f64::from(self.area.height().max(400));
        let zoom = doc.layout.zoom;
        doc.layout.pan_x = w * 0.5 - (pos.x + NODE_WIDTH * 0.5) * zoom;
        doc.layout.pan_y = h * 0.5 - (pos.y + 60.0) * zoom;
    }

    pub fn set_node_statuses(&self, statuses: BTreeMap<String, (NodeExecStatus, u64)>) {
        *self.node_statuses.borrow_mut() = statuses;
        self.area.queue_draw();
    }

    pub fn clear_node_statuses(&self) {
        self.node_statuses.borrow_mut().clear();
        self.area.queue_draw();
    }

    pub fn breakpoints(&self) -> BTreeSet<String> {
        self.breakpoints.borrow().clone()
    }

    pub fn toggle_breakpoint_for(&self, node_id: &str) -> bool {
        let mut bps = self.breakpoints.borrow_mut();
        let added = if bps.contains(node_id) {
            bps.remove(node_id);
            false
        } else {
            bps.insert(node_id.to_string());
            true
        };
        drop(bps);
        self.area.queue_draw();
        added
    }

    pub fn set_zoom(&self, new_zoom: f64) {
        let clamped = new_zoom.clamp(0.25, 2.50);
        let w = f64::from(self.area.width().max(640)) * 0.5;
        let h = f64::from(self.area.height().max(400)) * 0.5;
        self.zoom_around_screen_point(clamped, w, h);
    }

    fn zoom_around_screen_point(&self, new_zoom: f64, sx: f64, sy: f64) {
        let clamped = new_zoom.clamp(0.25, 2.50);
        {
            let mut doc = self.doc.borrow_mut();
            let old_zoom = doc.layout.zoom;
            let wx = (sx - doc.layout.pan_x) / old_zoom;
            let wy = (sy - doc.layout.pan_y) / old_zoom;
            doc.layout.zoom = clamped;
            doc.layout.pan_x = sx - wx * clamped;
            doc.layout.pan_y = sy - wy * clamped;
        }
        self.area.queue_draw();
    }

    pub fn reset_view(&self) {
        {
            let mut doc = self.doc.borrow_mut();
            doc.layout.pan_x = 40.0;
            doc.layout.pan_y = 32.0;
            doc.layout.zoom = 1.0;
        }
        self.area.queue_draw();
    }

    pub fn screen_to_world(&self, sx: f64, sy: f64) -> (f64, f64) {
        let doc = self.doc.borrow();
        let z = doc.layout.zoom.max(0.1);
        ((sx - doc.layout.pan_x) / z, (sy - doc.layout.pan_y) / z)
    }

    /// Renders the entire canvas onto any Cairo context (used both by live GTK4 `DrawingArea`
    /// and by headless Xvfb/Cairo PNG snapshot verification).
    pub fn render_to_cairo(&self, cr: &cairo::Context, width: f64, height: f64) {
        // 1. Deep Dark Slate Canvas Background
        cr.set_source_rgb(0.043, 0.059, 0.090); // #0B0F17
        let _ = cr.paint();

        let doc = self.doc.borrow();
        let reg = self.registry.borrow();
        let sel_nodes = self.selected_nodes.borrow();
        let sel_conn = self.selected_connection.borrow();
        let statuses = self.node_statuses.borrow();
        let bps = self.breakpoints.borrow();
        let hover_p = self.hover_port.borrow();
        let drag = self.drag_op.borrow();

        let zoom = doc.layout.zoom.clamp(0.25, 2.50);
        let pan_x = doc.layout.pan_x;
        let pan_y = doc.layout.pan_y;

        // 2. Subtle Infinite Grid
        draw_canvas_grid(cr, width, height, pan_x, pan_y, zoom);

        let _ = cr.save();
        cr.translate(pan_x, pan_y);
        cr.scale(zoom, zoom);

        // 3. Visual Node Groups
        for grp in &doc.layout.groups {
            draw_group_frame(cr, grp);
        }

        // 4. Connection Bezier Wires
        for conn in &doc.connections {
            if let (Some((x0, y0, out_type)), Some((x1, y1, _in_type))) = (
                port_world_coords(&doc, &reg, &conn.from_node, &conn.from_port, true),
                port_world_coords(&doc, &reg, &conn.to_node, &conn.to_port, false),
            ) {
                let is_selected = sel_conn.as_deref() == Some(conn.id.as_str());
                let (r, g, b) = if conn.from_port == "error" {
                    (0xEF, 0x44, 0x44)
                } else {
                    out_type.accent_rgb()
                };
                draw_bezier_wire(cr, (x0, y0), (x1, y1), (r, g, b), is_selected, false);
            }
        }

        // 5. Active in-progress wire drag
        if let DragOperation::ConnectWire {
            from_type,
            start_x,
            start_y,
            cur_x,
            cur_y,
            ..
        } = *drag
        {
            draw_bezier_wire(
                cr,
                (start_x, start_y),
                (cur_x, cur_y),
                from_type.accent_rgb(),
                true,
                true,
            );
        }

        // 6. Nodes (with viewport culling for large workflows)
        let view_min_x = (-pan_x) / zoom - 60.0;
        let view_min_y = (-pan_y) / zoom - 60.0;
        let view_max_x = (width - pan_x) / zoom + 60.0;
        let view_max_y = (height - pan_y) / zoom + 60.0;

        for node in &doc.nodes {
            let pos = doc.position_of(&node.id);
            let spec_opt = reg.get(&node.type_id);
            let nh = node_height(spec_opt);
            if pos.x + NODE_WIDTH < view_min_x
                || pos.x > view_max_x
                || pos.y + nh < view_min_y
                || pos.y > view_max_y
            {
                continue;
            }
            let is_sel = sel_nodes.contains(&node.id);
            let has_bp = bps.contains(&node.id);
            let status_pair = statuses
                .get(&node.id)
                .copied()
                .unwrap_or((NodeExecStatus::Idle, 0));

            draw_node_card(
                cr,
                node,
                pos,
                spec_opt,
                is_sel,
                has_bp,
                status_pair,
                hover_p.as_ref(),
            );
        }

        // 7. Rubber-band multi-selection box
        if let DragOperation::RubberBand {
            start_world_x,
            start_world_y,
            cur_world_x,
            cur_world_y,
        } = *drag
        {
            let rx = start_world_x.min(cur_world_x);
            let ry = start_world_y.min(cur_world_y);
            let rw = (cur_world_x - start_world_x).abs();
            let rh = (cur_world_y - start_world_y).abs();
            cr.set_source_rgba(0.145, 0.388, 0.922, 0.16);
            cr.rectangle(rx, ry, rw, rh);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.231, 0.510, 0.965, 0.85);
            cr.set_line_width(1.2 / zoom);
            let _ = cr.stroke();
        }

        let _ = cr.restore();

        // 8. Empty Canvas Guidance Banner
        if doc.nodes.is_empty() {
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(15.0);
            cr.set_source_rgba(0.58, 0.64, 0.72, 0.85);
            cr.move_to(width * 0.5 - 165.0, height * 0.5 - 8.0);
            let _ = cr.show_text("Drag or click nodes from the left Node Library");
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
            cr.set_font_size(12.0);
            cr.set_source_rgba(0.39, 0.45, 0.55, 0.85);
            cr.move_to(width * 0.5 - 155.0, height * 0.5 + 14.0);
            let _ = cr.show_text("or open a working template from Library / Examples");
        }

        // 9. Corner Minimap
        if self.show_minimap.get() && !doc.nodes.is_empty() && width >= 360.0 && height >= 240.0 {
            draw_minimap(cr, &doc, &reg, &statuses, width, height);
        }
    }

    fn setup_drawing(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.area.set_draw_func(move |_area, cr, w, h| {
            if let Some(canvas) = weak.upgrade() {
                canvas.render_to_cairo(cr, f64::from(w), f64::from(h));
            }
        });
    }

    fn setup_controllers(self: &Rc<Self>) {
        // 1. Motion controller for port hover feedback
        let motion = EventControllerMotion::new();
        {
            let c = Rc::clone(self);
            motion.connect_motion(move |_ctrl, sx, sy| {
                let (wx, wy) = c.screen_to_world(sx, sy);
                let hit = {
                    let doc = c.doc.borrow();
                    let reg = c.registry.borrow();
                    hit_test_port(&doc, &reg, wx, wy)
                };
                let changed = *c.hover_port.borrow() != hit;
                if changed {
                    *c.hover_port.borrow_mut() = hit;
                    c.area.queue_draw();
                }
            });
        }
        self.area.add_controller(motion);

        // 2. Primary Left-Button Drag (Port wire, Node move, Space-Pan, or Rubber-band)
        let drag = GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        {
            let c = Rc::clone(self);
            drag.connect_drag_begin(move |gesture, sx, sy| {
                c.area.grab_focus();
                let mods = gesture.current_event_state();
                let shift = mods.contains(ModifierType::SHIFT_MASK);
                let (wx, wy) = c.screen_to_world(sx, sy);

                if c.space_held.get() {
                    let doc = c.doc.borrow();
                    *c.drag_op.borrow_mut() = DragOperation::PanCanvas {
                        orig_pan_x: doc.layout.pan_x,
                        orig_pan_y: doc.layout.pan_y,
                    };
                    return;
                }

                // Check port hit first (output port starts a new wire; input port detaches & re-drags existing wire!)
                let port_hit = {
                    let doc = c.doc.borrow();
                    let reg = c.registry.borrow();
                    hit_test_port(&doc, &reg, wx, wy)
                };
                if let Some(anchor) = port_hit {
                    if anchor.is_output {
                        let coords = {
                            let doc = c.doc.borrow();
                            let reg = c.registry.borrow();
                            port_world_coords(&doc, &reg, &anchor.node_id, &anchor.port_name, true)
                        };
                        if let Some((px, py, ptype)) = coords {
                            *c.drag_op.borrow_mut() = DragOperation::ConnectWire {
                                from_node: anchor.node_id,
                                from_port: anchor.port_name,
                                from_type: ptype,
                                start_x: px,
                                start_y: py,
                                cur_x: wx,
                                cur_y: wy,
                            };
                            return;
                        }
                    } else {
                        // Detach existing incoming connection on this input port if present
                        let detached = {
                            let doc = c.doc.borrow();
                            doc.connections
                                .iter()
                                .find(|cn| {
                                    cn.to_node == anchor.node_id && cn.to_port == anchor.port_name
                                })
                                .cloned()
                        };
                        if let Some(existing) = detached {
                            c.emit(CanvasAction::BeforeMutate("Reconnect Wire"));
                            let src_coords = {
                                let mut doc = c.doc.borrow_mut();
                                doc.connections.retain(|cn| cn.id != existing.id);
                                let reg = c.registry.borrow();
                                port_world_coords(
                                    &doc,
                                    &reg,
                                    &existing.from_node,
                                    &existing.from_port,
                                    true,
                                )
                            };
                            c.emit(CanvasAction::DocumentMutated);
                            if let Some((px, py, ptype)) = src_coords {
                                *c.drag_op.borrow_mut() = DragOperation::ConnectWire {
                                    from_node: existing.from_node,
                                    from_port: existing.from_port,
                                    from_type: ptype,
                                    start_x: px,
                                    start_y: py,
                                    cur_x: wx,
                                    cur_y: wy,
                                };
                                c.area.queue_draw();
                                return;
                            }
                        }
                    }
                }

                // Check node card hit
                let node_hit = {
                    let doc = c.doc.borrow();
                    let reg = c.registry.borrow();
                    hit_test_node(&doc, &reg, wx, wy)
                };
                if let Some(nid) = node_hit {
                    {
                        let mut sel = c.selected_nodes.borrow_mut();
                        if shift {
                            if sel.contains(&nid) {
                                sel.remove(&nid);
                            } else {
                                sel.insert(nid.clone());
                            }
                        } else if !sel.contains(&nid) {
                            sel.clear();
                            sel.insert(nid.clone());
                        }
                        *c.selected_connection.borrow_mut() = None;
                    }
                    let ids = c.selected_node_ids();
                    c.emit(CanvasAction::SelectionChanged(ids.clone()));

                    let initial_positions: Vec<(String, NodePosition)> = {
                        let doc = c.doc.borrow();
                        ids.iter()
                            .map(|id| (id.clone(), doc.position_of(id)))
                            .collect()
                    };
                    *c.drag_op.borrow_mut() = DragOperation::MoveNodes {
                        initial_positions,
                        recorded_undo: false,
                    };
                    c.area.queue_draw();
                    return;
                }

                // Check connection wire hit
                let wire_hit = {
                    let doc = c.doc.borrow();
                    let reg = c.registry.borrow();
                    let tol = 9.0 / doc.layout.zoom.max(0.25);
                    hit_test_connection(&doc, &reg, wx, wy, tol)
                };
                if let Some(cid) = wire_hit {
                    c.selected_nodes.borrow_mut().clear();
                    *c.selected_connection.borrow_mut() = Some(cid);
                    c.emit(CanvasAction::SelectionChanged(Vec::new()));
                    *c.drag_op.borrow_mut() = DragOperation::None;
                    c.area.queue_draw();
                    return;
                }

                // Empty canvas: begin rubber-band selection
                if !shift {
                    c.selected_nodes.borrow_mut().clear();
                }
                *c.selected_connection.borrow_mut() = None;
                c.emit(CanvasAction::SelectionChanged(c.selected_node_ids()));
                *c.drag_op.borrow_mut() = DragOperation::RubberBand {
                    start_world_x: wx,
                    start_world_y: wy,
                    cur_world_x: wx,
                    cur_world_y: wy,
                };
                c.area.queue_draw();
            });
        }
        {
            let c = Rc::clone(self);
            drag.connect_drag_update(move |gesture, dx, dy| {
                let Some((start_sx, start_sy)) = gesture.start_point() else {
                    return;
                };
                let cur_sx = start_sx + dx;
                let cur_sy = start_sy + dy;

                let current_op = c.drag_op.borrow().clone();
                match current_op {
                    DragOperation::PanCanvas {
                        orig_pan_x,
                        orig_pan_y,
                    } => {
                        let mut doc = c.doc.borrow_mut();
                        doc.layout.pan_x = orig_pan_x + dx;
                        doc.layout.pan_y = orig_pan_y + dy;
                        drop(doc);
                        c.area.queue_draw();
                    }
                    DragOperation::MoveNodes {
                        initial_positions,
                        mut recorded_undo,
                    } => {
                        if (dx.abs() > 2.0 || dy.abs() > 2.0) && !recorded_undo {
                            c.emit(CanvasAction::BeforeMutate("Move Nodes"));
                            recorded_undo = true;
                            *c.drag_op.borrow_mut() = DragOperation::MoveNodes {
                                initial_positions: initial_positions.clone(),
                                recorded_undo: true,
                            };
                        }
                        if recorded_undo {
                            let mut doc = c.doc.borrow_mut();
                            let zoom = doc.layout.zoom.max(0.1);
                            let wdx = dx / zoom;
                            let wdy = dy / zoom;
                            for (nid, orig) in &initial_positions {
                                doc.set_position(nid, orig.x + wdx, orig.y + wdy);
                            }
                            drop(doc);
                            c.area.queue_draw();
                        }
                    }
                    DragOperation::ConnectWire {
                        from_node,
                        from_port,
                        from_type,
                        start_x,
                        start_y,
                        ..
                    } => {
                        let (wx, wy) = c.screen_to_world(cur_sx, cur_sy);
                        *c.drag_op.borrow_mut() = DragOperation::ConnectWire {
                            from_node,
                            from_port,
                            from_type,
                            start_x,
                            start_y,
                            cur_x: wx,
                            cur_y: wy,
                        };
                        c.area.queue_draw();
                    }
                    DragOperation::RubberBand {
                        start_world_x,
                        start_world_y,
                        ..
                    } => {
                        let (wx, wy) = c.screen_to_world(cur_sx, cur_sy);
                        let min_x = start_world_x.min(wx);
                        let max_x = start_world_x.max(wx);
                        let min_y = start_world_y.min(wy);
                        let max_y = start_world_y.max(wy);
                        {
                            let doc = c.doc.borrow();
                            let reg = c.registry.borrow();
                            let mut sel = c.selected_nodes.borrow_mut();
                            sel.clear();
                            for n in &doc.nodes {
                                let pos = doc.position_of(&n.id);
                                let nh = node_height(reg.get(&n.type_id));
                                if pos.x + NODE_WIDTH >= min_x
                                    && pos.x <= max_x
                                    && pos.y + nh >= min_y
                                    && pos.y <= max_y
                                {
                                    sel.insert(n.id.clone());
                                }
                            }
                        }
                        *c.drag_op.borrow_mut() = DragOperation::RubberBand {
                            start_world_x,
                            start_world_y,
                            cur_world_x: wx,
                            cur_world_y: wy,
                        };
                        c.area.queue_draw();
                    }
                    DragOperation::None => {}
                }
            });
        }
        {
            let c = Rc::clone(self);
            drag.connect_drag_end(move |_gesture, _dx, _dy| {
                let finished_op =
                    std::mem::replace(&mut *c.drag_op.borrow_mut(), DragOperation::None);
                match finished_op {
                    DragOperation::MoveNodes { recorded_undo, .. } => {
                        if recorded_undo {
                            c.emit(CanvasAction::DocumentMutated);
                        }
                    }
                    DragOperation::ConnectWire {
                        from_node,
                        from_port,
                        from_type,
                        cur_x,
                        cur_y,
                        ..
                    } => {
                        let target_hit = {
                            let doc = c.doc.borrow();
                            let reg = c.registry.borrow();
                            hit_test_port(&doc, &reg, cur_x, cur_y)
                        };
                        if let Some(target) = target_hit {
                            if !target.is_output && target.node_id != from_node {
                                if from_type.can_connect_to(target.data_type) {
                                    let already_exists = {
                                        let doc = c.doc.borrow();
                                        doc.connections.iter().any(|cn| {
                                            cn.from_node == from_node
                                                && cn.from_port == from_port
                                                && cn.to_node == target.node_id
                                                && cn.to_port == target.port_name
                                        })
                                    };
                                    if !already_exists {
                                        c.emit(CanvasAction::BeforeMutate("Connect Nodes"));
                                        {
                                            let mut doc = c.doc.borrow_mut();
                                            let cid = format!(
                                                "conn_{}_{}_{}_{}",
                                                from_node,
                                                from_port,
                                                target.node_id,
                                                target.port_name
                                            );
                                            doc.connections.push(Connection {
                                                id: cid,
                                                from_node,
                                                from_port,
                                                to_node: target.node_id,
                                                to_port: target.port_name,
                                            });
                                        }
                                        c.emit(CanvasAction::DocumentMutated);
                                    }
                                } else {
                                    c.emit(CanvasAction::StatusHint(format!(
                                        "Incompatible port types: {} cannot connect to {}",
                                        from_type.label(),
                                        target.data_type.label()
                                    )));
                                }
                            }
                        }
                    }
                    DragOperation::RubberBand { .. } => {
                        c.emit(CanvasAction::SelectionChanged(c.selected_node_ids()));
                    }
                    _ => {}
                }
                c.area.queue_draw();
            });
        }
        self.area.add_controller(drag);

        // 3. Middle-Mouse Drag for direct canvas panning
        let mid_drag = GestureDrag::new();
        mid_drag.set_button(gdk::BUTTON_MIDDLE);
        {
            let c = Rc::clone(self);
            let orig = Rc::new(Cell::new((0.0, 0.0)));
            let orig_up = Rc::clone(&orig);
            mid_drag.connect_drag_begin(move |_, _, _| {
                let doc = c.doc.borrow();
                orig.set((doc.layout.pan_x, doc.layout.pan_y));
            });
            let c2 = Rc::clone(self);
            mid_drag.connect_drag_update(move |_, dx, dy| {
                let (ox, oy) = orig_up.get();
                let mut doc = c2.doc.borrow_mut();
                doc.layout.pan_x = ox + dx;
                doc.layout.pan_y = oy + dy;
                drop(doc);
                c2.area.queue_draw();
            });
        }
        self.area.add_controller(mid_drag);

        // 4. Right-Click Context Menu on Node / Wire / Canvas
        let right_click = GestureClick::new();
        right_click.set_button(gdk::BUTTON_SECONDARY);
        {
            let c = Rc::clone(self);
            right_click.connect_pressed(move |_gesture, _n_press, sx, sy| {
                c.show_context_menu_at(sx, sy);
            });
        }
        self.area.add_controller(right_click);

        // 5. Scroll / Ctrl+Scroll Zoom
        let scroll = EventControllerScroll::new(EventControllerScrollFlags::BOTH_AXES);
        {
            let c = Rc::clone(self);
            scroll.connect_scroll(move |ctrl, dx, dy| {
                let mods = ctrl.current_event_state();
                if mods.contains(ModifierType::CONTROL_MASK) {
                    let cur_zoom = c.doc.borrow().layout.zoom;
                    let factor = if dy < 0.0 { 1.12 } else { 1.0 / 1.12 };
                    let w = f64::from(c.area.width().max(640)) * 0.5;
                    let h = f64::from(c.area.height().max(400)) * 0.5;
                    c.zoom_around_screen_point(cur_zoom * factor, w, h);
                } else {
                    let mut doc = c.doc.borrow_mut();
                    doc.layout.pan_x -= dx * 28.0;
                    doc.layout.pan_y -= dy * 28.0;
                    drop(doc);
                    c.area.queue_draw();
                }
                Propagation::Stop
            });
        }
        self.area.add_controller(scroll);

        // 6. Keyboard shortcuts inside Canvas
        let key_ctrl = EventControllerKey::new();
        {
            let c = Rc::clone(self);
            key_ctrl.connect_key_pressed(move |_ctrl, key, _code, mods| {
                if key == Key::space {
                    c.space_held.set(true);
                    return Propagation::Stop;
                }
                if matches!(key, Key::Delete | Key::BackSpace) {
                    c.delete_selection();
                    return Propagation::Stop;
                }
                if mods.contains(ModifierType::CONTROL_MASK) {
                    match key {
                        Key::d | Key::D => {
                            c.emit(CanvasAction::DuplicateSelected);
                            return Propagation::Stop;
                        }
                        Key::g | Key::G => {
                            c.emit(CanvasAction::GroupSelected);
                            return Propagation::Stop;
                        }
                        Key::a | Key::A => {
                            let all_ids: BTreeSet<String> = {
                                let doc = c.doc.borrow();
                                doc.nodes.iter().map(|n| n.id.clone()).collect()
                            };
                            *c.selected_nodes.borrow_mut() = all_ids;
                            c.area.queue_draw();
                            c.emit(CanvasAction::SelectionChanged(c.selected_node_ids()));
                            return Propagation::Stop;
                        }
                        _ => {}
                    }
                }
                if matches!(key, Key::b | Key::B) && !mods.contains(ModifierType::CONTROL_MASK) {
                    if let Some(first) = c.selected_node_ids().first().cloned() {
                        c.toggle_breakpoint_for(&first);
                        c.emit(CanvasAction::ToggleBreakpoint(first));
                        return Propagation::Stop;
                    }
                }
                Propagation::Proceed
            });
        }
        {
            let c = Rc::clone(self);
            key_ctrl.connect_key_released(move |_ctrl, key, _code, _mods| {
                if key == Key::space {
                    c.space_held.set(false);
                }
            });
        }
        self.area.add_controller(key_ctrl);

        // 7. Drag-and-Drop target from Node Library (`type_id` string)
        let drop_target = DropTarget::new(glib::Type::STRING, gdk::DragAction::COPY);
        {
            let c = Rc::clone(self);
            drop_target.connect_drop(move |_target, val, sx, sy| {
                if let Ok(type_id) = val.get::<String>() {
                    let (wx, wy) = c.screen_to_world(sx, sy);
                    c.emit(CanvasAction::AddNodeAt {
                        type_id,
                        world_x: wx - NODE_WIDTH * 0.5,
                        world_y: wy - 20.0,
                    });
                    return true;
                }
                false
            });
        }
        self.area.add_controller(drop_target);
    }

    pub fn delete_selection(&self) {
        let sel_nodes: BTreeSet<String> = self.selected_nodes.borrow().clone();
        let sel_conn = self.selected_connection.borrow().clone();
        if sel_nodes.is_empty() && sel_conn.is_none() {
            return;
        }
        self.emit(CanvasAction::BeforeMutate("Delete Selection"));
        {
            let mut doc = self.doc.borrow_mut();
            if !sel_nodes.is_empty() {
                doc.nodes.retain(|n| !sel_nodes.contains(&n.id));
                doc.connections.retain(|cn| {
                    !sel_nodes.contains(&cn.from_node) && !sel_nodes.contains(&cn.to_node)
                });
                for id in &sel_nodes {
                    doc.layout.positions.remove(id);
                }
            }
            if let Some(cid) = sel_conn {
                doc.connections.retain(|cn| cn.id != cid);
            }
        }
        self.selected_nodes.borrow_mut().clear();
        *self.selected_connection.borrow_mut() = None;
        self.area.queue_draw();
        self.emit(CanvasAction::SelectionChanged(Vec::new()));
        self.emit(CanvasAction::DocumentMutated);
    }

    fn show_context_menu_at(self: &Rc<Self>, sx: f64, sy: f64) {
        let (wx, wy) = self.screen_to_world(sx, sy);
        let hit_node = {
            let doc = self.doc.borrow();
            let reg = self.registry.borrow();
            hit_test_node(&doc, &reg, wx, wy)
        };
        let hit_wire = if hit_node.is_none() {
            let doc = self.doc.borrow();
            let reg = self.registry.borrow();
            let tol = 9.0 / doc.layout.zoom.max(0.25);
            hit_test_connection(&doc, &reg, wx, wy, tol)
        } else {
            None
        };

        if let Some(ref nid) = hit_node {
            let mut sel = self.selected_nodes.borrow_mut();
            if !sel.contains(nid) {
                sel.clear();
                sel.insert(nid.clone());
            }
            drop(sel);
            self.emit(CanvasAction::SelectionChanged(self.selected_node_ids()));
            self.area.queue_draw();
        } else if let Some(ref cid) = hit_wire {
            self.selected_nodes.borrow_mut().clear();
            *self.selected_connection.borrow_mut() = Some(cid.clone());
            self.area.queue_draw();
        }

        let pop = Popover::new();
        pop.set_parent(&self.area);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(sx as i32, sy as i32, 1, 1)));
        pop.set_has_arrow(false);

        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        vbox.set_margin_top(6);
        vbox.set_margin_bottom(6);
        vbox.set_margin_start(6);
        vbox.set_margin_end(6);

        if let Some(nid) = hit_node {
            let bp_btn = gtk4::Button::with_label(if self.breakpoints.borrow().contains(&nid) {
                "Remove Debug Breakpoint (B)"
            } else {
                "Set Debug Breakpoint (B)"
            });
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                let nid_cl = nid.clone();
                bp_btn.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.toggle_breakpoint_for(&nid_cl);
                    c.emit(CanvasAction::ToggleBreakpoint(nid_cl.clone()));
                });
            }
            vbox.append(&bp_btn);

            let dup_btn = gtk4::Button::with_label("Duplicate Selected (Ctrl+D)");
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                dup_btn.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.emit(CanvasAction::DuplicateSelected);
                });
            }
            vbox.append(&dup_btn);

            let grp_btn = gtk4::Button::with_label("Group Selected Nodes (Ctrl+G)");
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                grp_btn.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.emit(CanvasAction::GroupSelected);
                });
            }
            vbox.append(&grp_btn);

            let del_btn = gtk4::Button::with_label("Delete Node (Del)");
            del_btn.add_css_class("flow-btn-danger");
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                del_btn.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.emit(CanvasAction::DeleteSelected);
                });
            }
            vbox.append(&del_btn);
        } else if hit_wire.is_some() {
            let del_w = gtk4::Button::with_label("Delete Connection Wire");
            del_w.add_css_class("flow-btn-danger");
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                del_w.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.delete_selection();
                });
            }
            vbox.append(&del_w);
        } else {
            let add_trig = gtk4::Button::with_label("+ Add Manual Trigger Here");
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                add_trig.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.emit(CanvasAction::AddNodeAt {
                        type_id: "trigger.manual".into(),
                        world_x: wx,
                        world_y: wy,
                    });
                });
            }
            vbox.append(&add_trig);

            let add_py = gtk4::Button::with_label("+ Add Python Script Node Here");
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                add_py.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.emit(CanvasAction::AddNodeAt {
                        type_id: "script.python".into(),
                        world_x: wx,
                        world_y: wy,
                    });
                });
            }
            vbox.append(&add_py);

            let reset_btn = gtk4::Button::with_label("Reset Zoom & Pan (100%)");
            {
                let c = Rc::clone(self);
                let pop_cl = pop.clone();
                reset_btn.connect_clicked(move |_| {
                    pop_cl.popdown();
                    c.reset_view();
                });
            }
            vbox.append(&reset_btn);
        }

        pop.set_child(Some(&vbox));
        pop.connect_closed(|p| {
            p.unparent();
        });
        pop.popup();
    }
}

pub fn node_height(spec: Option<&flow_core::types::NodeTypeSpec>) -> f64 {
    let rows = spec
        .map(|s| s.inputs.len().max(s.outputs.len()).max(1))
        .unwrap_or(1);
    HEADER_HEIGHT + 12.0 + (rows as f64) * PORT_ROW_HEIGHT + FOOTER_HEIGHT
}

fn port_world_coords(
    doc: &WorkflowDocument,
    reg: &NodeRegistry,
    node_id: &str,
    port_name: &str,
    is_output: bool,
) -> Option<(f64, f64, FlowValueType)> {
    let node = doc.node_by_id(node_id)?;
    let spec = reg.get(&node.type_id)?;
    let pos = doc.position_of(node_id);
    if is_output {
        let idx = spec.outputs.iter().position(|p| p.name == port_name)?;
        let ptype = spec.outputs[idx].data_type;
        Some((
            pos.x + NODE_WIDTH,
            pos.y + HEADER_HEIGHT + 15.0 + (idx as f64) * PORT_ROW_HEIGHT,
            ptype,
        ))
    } else {
        let idx = spec.inputs.iter().position(|p| p.name == port_name)?;
        let ptype = spec.inputs[idx].data_type;
        Some((
            pos.x,
            pos.y + HEADER_HEIGHT + 15.0 + (idx as f64) * PORT_ROW_HEIGHT,
            ptype,
        ))
    }
}

pub fn hit_test_port(
    doc: &WorkflowDocument,
    reg: &NodeRegistry,
    wx: f64,
    wy: f64,
) -> Option<PortAnchor> {
    for node in doc.nodes.iter().rev() {
        let Some(spec) = reg.get(&node.type_id) else {
            continue;
        };
        let pos = doc.position_of(&node.id);
        for (idx, p) in spec.outputs.iter().enumerate() {
            let px = pos.x + NODE_WIDTH;
            let py = pos.y + HEADER_HEIGHT + 15.0 + (idx as f64) * PORT_ROW_HEIGHT;
            if (wx - px).hypot(wy - py) <= PORT_HIT_RADIUS {
                return Some(PortAnchor {
                    node_id: node.id.clone(),
                    port_name: p.name.clone(),
                    is_output: true,
                    data_type: p.data_type,
                });
            }
        }
        for (idx, p) in spec.inputs.iter().enumerate() {
            let px = pos.x;
            let py = pos.y + HEADER_HEIGHT + 15.0 + (idx as f64) * PORT_ROW_HEIGHT;
            if (wx - px).hypot(wy - py) <= PORT_HIT_RADIUS {
                return Some(PortAnchor {
                    node_id: node.id.clone(),
                    port_name: p.name.clone(),
                    is_output: false,
                    data_type: p.data_type,
                });
            }
        }
    }
    None
}

pub fn hit_test_node(
    doc: &WorkflowDocument,
    reg: &NodeRegistry,
    wx: f64,
    wy: f64,
) -> Option<String> {
    for node in doc.nodes.iter().rev() {
        let pos = doc.position_of(&node.id);
        let nh = node_height(reg.get(&node.type_id));
        if wx >= pos.x && wx <= pos.x + NODE_WIDTH && wy >= pos.y && wy <= pos.y + nh {
            return Some(node.id.clone());
        }
    }
    None
}

pub fn hit_test_connection(
    doc: &WorkflowDocument,
    reg: &NodeRegistry,
    wx: f64,
    wy: f64,
    tolerance: f64,
) -> Option<String> {
    for conn in doc.connections.iter().rev() {
        let Some((x0, y0, _)) = port_world_coords(doc, reg, &conn.from_node, &conn.from_port, true)
        else {
            continue;
        };
        let Some((x1, y1, _)) = port_world_coords(doc, reg, &conn.to_node, &conn.to_port, false)
        else {
            continue;
        };
        let dx = ((x1 - x0).abs() * 0.5).clamp(48.0, 180.0);
        let c1x = x0 + dx;
        let c1y = y0;
        let c2x = x1 - dx;
        let c2y = y1;
        let mut prev = (x0, y0);
        for step in 1..=18 {
            let t = f64::from(step) / 18.0;
            let pt = eval_cubic_bezier((x0, y0), (c1x, c1y), (c2x, c2y), (x1, y1), t);
            if dist_point_to_segment((wx, wy), prev, pt) <= tolerance {
                return Some(conn.id.clone());
            }
            prev = pt;
        }
    }
    None
}

fn eval_cubic_bezier(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    t: f64,
) -> (f64, f64) {
    let mt = 1.0 - t;
    let x =
        mt * mt * mt * p0.0 + 3.0 * mt * mt * t * p1.0 + 3.0 * mt * t * t * p2.0 + t * t * t * p3.0;
    let y =
        mt * mt * mt * p0.1 + 3.0 * mt * mt * t * p1.1 + 3.0 * mt * t * t * p2.1 + t * t * t * p3.1;
    (x, y)
}

fn dist_point_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let len2 = vx * vx + vy * vy;
    if len2 <= 1e-6 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / len2).clamp(0.0, 1.0);
    let proj_x = a.0 + t * vx;
    let proj_y = a.1 + t * vy;
    (p.0 - proj_x).hypot(p.1 - proj_y)
}

fn draw_canvas_grid(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
) {
    let step = (32.0 * zoom).max(12.0);
    let start_x = pan_x.rem_euclid(step);
    let start_y = pan_y.rem_euclid(step);

    cr.set_source_rgba(0.14, 0.19, 0.28, 0.42);
    cr.set_line_width(1.0);
    let mut x = start_x;
    while x < width {
        cr.move_to(x, 0.0);
        cr.line_to(x, height);
        x += step;
    }
    let mut y = start_y;
    while y < height {
        cr.move_to(0.0, y);
        cr.line_to(width, y);
        y += step;
    }
    let _ = cr.stroke();
}

fn draw_group_frame(cr: &cairo::Context, grp: &CanvasGroup) {
    let (r, g, b) = parse_hex_rgb(&grp.color_hex).unwrap_or((0x25, 0x63, 0xEB));
    rounded_rect(cr, grp.x, grp.y, grp.width, grp.height, 10.0);
    cr.set_source_rgba(
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
        0.08,
    );
    let _ = cr.fill_preserve();
    cr.set_source_rgba(
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
        0.45,
    );
    cr.set_line_width(1.3);
    let _ = cr.stroke();

    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(11.5);
    cr.set_source_rgba(0.75, 0.84, 0.96, 0.88);
    cr.move_to(grp.x + 12.0, grp.y + 18.0);
    let _ = cr.show_text(&grp.title);
}

fn draw_bezier_wire(
    cr: &cairo::Context,
    from: (f64, f64),
    to: (f64, f64),
    rgb: (u8, u8, u8),
    selected: bool,
    dashed: bool,
) {
    let (x0, y0) = from;
    let (x1, y1) = to;
    let dx = ((x1 - x0).abs() * 0.5).clamp(48.0, 180.0);
    let rf = f64::from(rgb.0) / 255.0;
    let gf = f64::from(rgb.1) / 255.0;
    let bf = f64::from(rgb.2) / 255.0;

    if selected {
        cr.set_source_rgba(rf, gf, bf, 0.30);
        cr.set_line_width(6.0);
        cr.move_to(x0, y0);
        cr.curve_to(x0 + dx, y0, x1 - dx, y1, x1, y1);
        let _ = cr.stroke();
    }

    if dashed {
        cr.set_dash(&[6.0, 4.0], 0.0);
    }
    cr.set_source_rgba(rf, gf, bf, if selected { 1.0 } else { 0.86 });
    cr.set_line_width(if selected { 2.8 } else { 2.1 });
    cr.move_to(x0, y0);
    cr.curve_to(x0 + dx, y0, x1 - dx, y1, x1, y1);
    let _ = cr.stroke();
    if dashed {
        cr.set_dash(&[], 0.0);
    }

    // Small directional arrowhead at target port
    cr.move_to(x1 - 2.0, y1);
    cr.line_to(x1 - 8.5, y1 - 3.8);
    cr.line_to(x1 - 8.5, y1 + 3.8);
    cr.close_path();
    let _ = cr.fill();
}

#[allow(clippy::too_many_arguments)]
fn draw_node_card(
    cr: &cairo::Context,
    node: &flow_core::schema::NodeInstance,
    pos: NodePosition,
    spec_opt: Option<&flow_core::types::NodeTypeSpec>,
    selected: bool,
    has_breakpoint: bool,
    status_pair: (NodeExecStatus, u64),
    hover_port: Option<&PortAnchor>,
) {
    let nh = node_height(spec_opt);
    let cat = spec_opt
        .map(|s| s.category)
        .unwrap_or(NodeCategory::Scripts);
    let (hr, hg, hb) = cat.header_rgb();

    // Subtle drop shadow
    rounded_rect(cr, pos.x + 2.0, pos.y + 3.0, NODE_WIDTH, nh, 8.0);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.38);
    let _ = cr.fill();

    // Card surface (#131B2B Graphite Slate)
    rounded_rect(cr, pos.x, pos.y, NODE_WIDTH, nh, 8.0);
    cr.set_source_rgb(0.075, 0.106, 0.169);
    let _ = cr.fill();

    // Top category header band
    let _ = cr.save();
    rounded_rect(cr, pos.x, pos.y, NODE_WIDTH, nh, 8.0);
    cr.clip();
    cr.rectangle(pos.x, pos.y, NODE_WIDTH, HEADER_HEIGHT);
    cr.set_source_rgba(
        f64::from(hr) / 255.0,
        f64::from(hg) / 255.0,
        f64::from(hb) / 255.0,
        0.92,
    );
    let _ = cr.fill();

    // Footer strip
    cr.rectangle(pos.x, pos.y + nh - FOOTER_HEIGHT, NODE_WIDTH, FOOTER_HEIGHT);
    cr.set_source_rgb(0.055, 0.078, 0.125);
    let _ = cr.fill();
    let _ = cr.restore();

    // Card border (highlighted Cobalt/Cyan when selected or active status)
    rounded_rect(cr, pos.x, pos.y, NODE_WIDTH, nh, 8.0);
    if selected {
        cr.set_source_rgb(0.22, 0.74, 0.97); // #38BDF8
        cr.set_line_width(2.2);
    } else if status_pair.0 != NodeExecStatus::Idle {
        let (sr, sg, sb) = status_pair.0.badge_rgb();
        cr.set_source_rgba(
            f64::from(sr) / 255.0,
            f64::from(sg) / 255.0,
            f64::from(sb) / 255.0,
            0.80,
        );
        cr.set_line_width(1.6);
    } else {
        cr.set_source_rgb(0.16, 0.22, 0.32);
        cr.set_line_width(1.1);
    }
    let _ = cr.stroke();

    // Breakpoint indicator dot in header
    let mut title_x = pos.x + 10.0;
    if has_breakpoint {
        cr.new_sub_path();
        cr.arc(
            pos.x + 12.0,
            pos.y + HEADER_HEIGHT * 0.5,
            5.0,
            0.0,
            2.0 * PI,
        );
        cr.set_source_rgb(0.95, 0.24, 0.24);
        let _ = cr.fill_preserve();
        cr.set_source_rgb(1.0, 0.85, 0.85);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        title_x += 12.0;
    }

    // Node Title
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(12.0);
    cr.set_source_rgb(0.98, 0.99, 1.0);
    cr.move_to(title_x, pos.y + 18.5);
    let _ = cr.show_text(&truncate_label(&node.name, 24));

    // Ports
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(10.8);
    if let Some(spec) = spec_opt {
        for (idx, p) in spec.inputs.iter().enumerate() {
            let px = pos.x;
            let py = pos.y + HEADER_HEIGHT + 15.0 + (idx as f64) * PORT_ROW_HEIGHT;
            let hovered = hover_port
                .is_some_and(|hp| !hp.is_output && hp.node_id == node.id && hp.port_name == p.name);
            draw_port_socket(cr, px, py, p.data_type.accent_rgb(), hovered);
            cr.set_source_rgb(0.78, 0.84, 0.92);
            cr.move_to(pos.x + 10.0, py + 3.8);
            let _ = cr.show_text(&truncate_label(&p.label, 13));
        }

        for (idx, p) in spec.outputs.iter().enumerate() {
            let px = pos.x + NODE_WIDTH;
            let py = pos.y + HEADER_HEIGHT + 15.0 + (idx as f64) * PORT_ROW_HEIGHT;
            let hovered = hover_port
                .is_some_and(|hp| hp.is_output && hp.node_id == node.id && hp.port_name == p.name);
            let rgb = if p.is_error_port {
                (0xEF, 0x44, 0x44)
            } else {
                p.data_type.accent_rgb()
            };
            draw_port_socket(cr, px, py, rgb, hovered);
            let lbl = truncate_label(&p.label, 13);
            let approx_w = (lbl.len() as f64) * 6.0;
            cr.set_source_rgb(0.78, 0.84, 0.92);
            cr.move_to(pos.x + NODE_WIDTH - 11.0 - approx_w, py + 3.8);
            let _ = cr.show_text(&lbl);
        }
    }

    // Footer: node ID + live execution status badge
    cr.set_font_size(9.8);
    cr.set_source_rgb(0.45, 0.53, 0.65);
    cr.move_to(pos.x + 9.0, pos.y + nh - 7.0);
    let _ = cr.show_text(&truncate_label(&node.id, 14));

    let (st, dur_ms) = status_pair;
    let (sr, sg, sb) = st.badge_rgb();
    let status_txt = if st == NodeExecStatus::Success && dur_ms > 0 {
        format!("OK {dur_ms}ms")
    } else {
        st.label().to_string()
    };
    let pill_w = (status_txt.len() as f64 * 5.8 + 12.0).clamp(44.0, 92.0);
    let pill_x = pos.x + NODE_WIDTH - pill_w - 7.0;
    let pill_y = pos.y + nh - FOOTER_HEIGHT + 3.5;
    rounded_rect(cr, pill_x, pill_y, pill_w, 15.0, 4.0);
    cr.set_source_rgba(
        f64::from(sr) / 255.0,
        f64::from(sg) / 255.0,
        f64::from(sb) / 255.0,
        0.26,
    );
    let _ = cr.fill_preserve();
    cr.set_source_rgba(
        f64::from(sr) / 255.0,
        f64::from(sg) / 255.0,
        f64::from(sb) / 255.0,
        0.92,
    );
    cr.set_line_width(0.9);
    let _ = cr.stroke();

    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(9.2);
    cr.set_source_rgb(0.91, 0.95, 0.99);
    cr.move_to(pill_x + 6.0, pill_y + 10.8);
    let _ = cr.show_text(&status_txt);
    cr.new_path();
}

fn draw_port_socket(cr: &cairo::Context, x: f64, y: f64, rgb: (u8, u8, u8), hovered: bool) {
    let radius = if hovered { 6.6 } else { 5.0 };
    cr.new_sub_path();
    cr.arc(x, y, radius, 0.0, 2.0 * PI);
    cr.set_source_rgb(
        f64::from(rgb.0) / 255.0,
        f64::from(rgb.1) / 255.0,
        f64::from(rgb.2) / 255.0,
    );
    let _ = cr.fill_preserve();
    cr.set_source_rgb(0.05, 0.07, 0.11);
    cr.set_line_width(1.4);
    let _ = cr.stroke();
}

fn draw_minimap(
    cr: &cairo::Context,
    doc: &WorkflowDocument,
    reg: &NodeRegistry,
    statuses: &BTreeMap<String, (NodeExecStatus, u64)>,
    width: f64,
    height: f64,
) {
    let map_w = 148.0;
    let map_h = 94.0;
    let map_x = width - map_w - 12.0;
    let map_y = height - map_h - 12.0;

    rounded_rect(cr, map_x, map_y, map_w, map_h, 7.0);
    cr.set_source_rgba(0.06, 0.09, 0.14, 0.88);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.18, 0.26, 0.38, 0.90);
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    let mut min_x = f64::MAX;
    let mut min_y = f64::MAX;
    let mut max_x = f64::MIN;
    let mut max_y = f64::MIN;
    for n in &doc.nodes {
        let p = doc.position_of(&n.id);
        let nh = node_height(reg.get(&n.type_id));
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x + NODE_WIDTH);
        max_y = max_y.max(p.y + nh);
    }
    min_x -= 80.0;
    min_y -= 80.0;
    max_x += 80.0;
    max_y += 80.0;
    let span_x = (max_x - min_x).max(400.0);
    let span_y = (max_y - min_y).max(300.0);
    let scale = ((map_w - 12.0) / span_x).min((map_h - 12.0) / span_y);

    for n in &doc.nodes {
        let p = doc.position_of(&n.id);
        let nh = node_height(reg.get(&n.type_id));
        let rx = map_x + 6.0 + (p.x - min_x) * scale;
        let ry = map_y + 6.0 + (p.y - min_y) * scale;
        let rw = (NODE_WIDTH * scale).max(4.0);
        let rh = (nh * scale).max(3.0);
        let (r, g, b) = statuses
            .get(&n.id)
            .filter(|(st, _)| *st != NodeExecStatus::Idle)
            .map(|(st, _)| st.badge_rgb())
            .or_else(|| reg.get(&n.type_id).map(|s| s.category.header_rgb()))
            .unwrap_or((0x3B, 0x82, 0xF6));
        cr.set_source_rgba(
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0,
            0.88,
        );
        cr.rectangle(rx, ry, rw, rh);
        let _ = cr.fill();
    }

    // Current viewport indicator inside minimap
    let zoom = doc.layout.zoom.max(0.1);
    let vx = (-doc.layout.pan_x) / zoom;
    let vy = (-doc.layout.pan_y) / zoom;
    let vw = width / zoom;
    let vh = height / zoom;
    let mvx = (map_x + 6.0 + (vx - min_x) * scale).clamp(map_x + 2.0, map_x + map_w - 6.0);
    let mvy = (map_y + 6.0 + (vy - min_y) * scale).clamp(map_y + 2.0, map_y + map_h - 6.0);
    let mvw = (vw * scale).min(map_x + map_w - mvx - 2.0).max(6.0);
    let mvh = (vh * scale).min(map_y + map_h - mvy - 2.0).max(6.0);
    cr.set_source_rgba(0.22, 0.74, 0.97, 0.75);
    cr.set_line_width(1.0);
    cr.rectangle(mvx, mvy, mvw, mvh);
    let _ = cr.stroke();
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let rad = r.min(w * 0.5).min(h * 0.5);
    cr.new_sub_path();
    cr.arc(x + w - rad, y + rad, rad, -0.5 * PI, 0.0);
    cr.arc(x + w - rad, y + h - rad, rad, 0.0, 0.5 * PI);
    cr.arc(x + rad, y + h - rad, rad, 0.5 * PI, PI);
    cr.arc(x + rad, y + rad, rad, PI, 1.5 * PI);
    cr.close_path();
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(2)).collect();
    out.push_str("..");
    out
}

fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}
