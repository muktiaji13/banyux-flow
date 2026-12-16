pub mod canvas;
pub mod debugger;
pub mod dialogs;
pub mod inspector;
pub mod style;
pub mod window;

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gtk4::cairo;
    use gtk4::glib;
    use gtk4::prelude::*;
    use gtk4::Application;

    use crate::window::FlowMainWindow;

    fn pump_gtk_for(duration: Duration) {
        let ctx = glib::MainContext::default();
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            while ctx.iteration(false) {}
            std::thread::sleep(Duration::from_millis(12));
        }
    }

    #[test]
    fn gtk4_ui_canvas_editing_undo_redo_save_load_and_live_mukutistsh_run() {
        if std::env::var("DISPLAY").is_err() && std::env::var("WAYLAND_DISPLAY").is_err() {
            // Headless CI without Xvfb/Wayland display server
            return;
        }
        if gtk4::init().is_err() {
            return;
        }

        let app = Application::builder()
            .application_id("org.banyux.Flow.Test")
            .build();
        let _ = app.register(gio::Cancellable::NONE);

        let Ok(tmp) = tempfile::tempdir() else {
            panic!("tempdir failed");
        };

        let win_state = FlowMainWindow::build(&app, None);
        win_state.window.present();
        pump_gtk_for(Duration::from_millis(80));

        // 1. Live execution of default System Check workflow via MukutistSh
        let run_res = win_state.start_run(false);
        assert!(run_res.is_ok(), "UI start_run failed: {:?}", run_res.err());
        let wait_start = Instant::now();
        while win_state.is_run_active() && wait_start.elapsed() < Duration::from_secs(10) {
            pump_gtk_for(Duration::from_millis(40));
        }
        assert!(
            !win_state.is_run_active(),
            "Workflow run did not complete within 10s"
        );

        // Render canvas with live status pills onto Cairo ImageSurface
        let Ok(surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, 900, 520) else {
            panic!("cairo surface failed");
        };
        let Ok(cr) = cairo::Context::new(&surface) else {
            panic!("cairo context failed");
        };
        win_state.canvas().render_to_cairo(&cr, 900.0, 520.0);

        // 2. Build a new graph interactively: Add nodes, move, connect, edit param, undo/redo, save/load
        win_state.open_workflow_in_new_tab(
            flow_core::schema::WorkflowDocument::new_empty("UI Interactive Test"),
            None,
        );
        let t_id = win_state
            .add_node_type_at("trigger.manual", 64.0, 96.0)
            .unwrap_or_else(|| panic!("add trigger failed"));
        let py_id = win_state
            .add_node_type_at("script.python", 336.0, 96.0)
            .unwrap_or_else(|| panic!("add python failed"));

        let conn_id = win_state
            .connect_ports(&t_id, "trigger", &py_id, "in")
            .unwrap_or_else(|e| panic!("connect failed: {e}"));
        assert_eq!(win_state.current_doc_clone().connections.len(), 1);

        // Moving node must NOT change semantic fingerprint
        let fp1 = win_state.current_doc_clone().semantic_fingerprint();
        win_state.move_node_to(&py_id, 480.0, 160.0);
        let fp2 = win_state.current_doc_clone().semantic_fingerprint();
        assert_eq!(fp1, fp2);

        // Edit parameter through Inspector
        win_state.inspector().show_node(Some(&py_id));
        win_state.inspector().update_node_param(
            &py_id,
            "code",
            serde_json::json!("flow_out = {'ui_edited': True}"),
        );
        assert_ne!(win_state.current_doc_clone().semantic_fingerprint(), fp2);

        // Undo & Redo
        assert!(win_state.undo());
        assert_eq!(win_state.current_doc_clone().semantic_fingerprint(), fp2);
        assert!(win_state.redo());
        assert_ne!(win_state.current_doc_clone().semantic_fingerprint(), fp2);

        // Remove & Undo connection deletion
        win_state.remove_connection(&conn_id);
        assert!(win_state.current_doc_clone().connections.is_empty());
        assert!(win_state.undo());
        assert_eq!(win_state.current_doc_clone().connections.len(), 1);

        // Validate & Save / Reload
        assert!(win_state.validate_current().is_valid());
        let saved_flow = tmp.path().join("interactive_ui.flow");
        assert!(win_state.save_current_to(&saved_flow).is_ok());
        assert!(win_state.load_workflow_from_path(&saved_flow).is_ok());
        assert_eq!(win_state.current_doc_clone().name, "UI Interactive Test");

        // Verify clean lifecycle drop on window.close() without reference leaks
        let weak = Rc::downgrade(&win_state);
        let gtk_win = win_state.window.clone();
        drop(win_state);
        gtk_win.close();
        pump_gtk_for(Duration::from_millis(120));
        assert!(
            weak.upgrade().is_none(),
            "FlowMainWindow leaked after window.close()"
        );
    }

    #[test]
    fn open_tabs_override_library_workflows_without_duplicates_and_strip_on_save() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let lib_dir = tmp.path().join("library");
        std::fs::create_dir_all(&lib_dir).unwrap();

        let reg = flow_core::registry::NodeRegistry::with_builtins();
        let mut disk_wf = flow_core::templates::build_telegram_bot_example(&reg);
        disk_wf.name = "Disk Stale Copy".into();
        let disk_path = lib_dir.join("bot.flow");
        disk_wf.save_to_path(&disk_path).expect("save disk copy");

        let mut edited_tab = disk_wf.clone();
        edited_tab.name = "Edited Active Tab".into();
        edited_tab.enabled = true;

        let mut second_unsaved = flow_core::schema::WorkflowDocument::new_empty("Unsaved Bot");
        second_unsaved.id = "wf_unsaved_bot".into();
        let combined = crate::window::collect_listen_workflows(
            &lib_dir,
            &[edited_tab.clone(), second_unsaved],
        );
        assert_eq!(combined.len(), 2);
        let found = combined
            .iter()
            .find(|w| w.id == "wf_example_telegram_bot")
            .expect("missing overridden bot workflow");
        assert_eq!(found.name, "Edited Active Tab");

        // Saving with strip_export_secrets keeps stored secret values out of disk .flow JSON
        let mut leaky = edited_tab;
        if let Some(v) = leaky.variables.get_mut("telegram_bot_token") {
            v.value = serde_json::json!("111222:SHOULD_NOT_BE_ON_DISK");
        }
        let clean = flow_core::schema::strip_export_secrets(&leaky);
        clean.save_to_path(&disk_path).expect("save clean");
        let reloaded = flow_core::schema::WorkflowDocument::load_from_path(&disk_path).unwrap();
        assert_eq!(
            reloaded.variables["telegram_bot_token"].value,
            serde_json::json!("")
        );
    }
}
