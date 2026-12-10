use gtk4::gdk::Display;
use gtk4::{CssProvider, STYLE_PROVIDER_PRIORITY_APPLICATION};

pub const BANYUX_FLOW_CSS: &str = r#"
window, .flow-window {
    background-color: #0B0F17;
    color: #F1F5F9;
    font-family: "Inter", "Cantarell", "Noto Sans", sans-serif;
    font-size: 13px;
}

headerbar, .flow-header {
    background-color: #0E1420;
    background-image: none;
    color: #F1F5F9;
    border-bottom: 1px solid #1E293B;
    min-height: 40px;
    padding: 2px 8px;
    box-shadow: none;
}

.flow-brand-badge {
    background-color: #172554;
    background-image: none;
    color: #38BDF8;
    border: 1px solid #1D4ED8;
    border-radius: 6px;
    padding: 3px 9px;
    font-weight: 700;
    font-size: 11px;
    letter-spacing: 0.6px;
}

.flow-runtime-ready {
    background-color: rgba(16, 185, 129, 0.14);
    color: #34D399;
    border: 1px solid rgba(16, 185, 129, 0.38);
    border-radius: 6px;
    padding: 2px 8px;
    font-size: 11px;
    font-weight: 600;
}

.flow-runtime-missing {
    background-color: rgba(245, 158, 11, 0.15);
    color: #FBBF24;
    border: 1px solid rgba(245, 158, 11, 0.40);
    border-radius: 6px;
    padding: 2px 8px;
    font-size: 11px;
    font-weight: 600;
}

.flow-tabbar {
    background-color: #0D131F;
    border-bottom: 1px solid #1E293B;
    padding: 3px 8px;
}

.flow-tab {
    background-color: #131B2B;
    background-image: none;
    color: #94A3B8;
    border: 1px solid #1E293B;
    border-radius: 6px;
    padding: 3px 10px;
    min-height: 24px;
}

.flow-tab-active {
    background-color: #1E293B;
    background-image: none;
    color: #F8FAFC;
    border: 1px solid #2563EB;
    border-radius: 6px;
    padding: 3px 10px;
    font-weight: 600;
    min-height: 24px;
}

.flow-toolbar {
    background-color: #111827;
    border-bottom: 1px solid #1E293B;
    padding: 4px 8px;
}

button, .flow-btn {
    background-color: #182235;
    background-image: none;
    color: #E2E8F0;
    border: 1px solid #28354C;
    border-radius: 6px;
    padding: 3px 9px;
    min-height: 26px;
    box-shadow: none;
}

button:hover, .flow-btn:hover {
    background-color: #1F2D46;
    background-image: none;
    border-color: #3B82F6;
}

button:disabled, .flow-btn:disabled {
    background-color: #111827;
    background-image: none;
    color: #475569;
    border-color: #1E293B;
}

.flow-btn-primary {
    background-color: #2563EB;
    background-image: none;
    color: #FFFFFF;
    border: 1px solid #3B82F6;
    font-weight: 600;
}

.flow-btn-primary:hover {
    background-color: #1D4ED8;
    background-image: none;
}

.flow-btn-cyan {
    background-color: #0891B2;
    background-image: none;
    color: #FFFFFF;
    border: 1px solid #06B6D4;
    font-weight: 600;
}

.flow-btn-cyan:hover {
    background-color: #0E7490;
    background-image: none;
}

.flow-btn-danger {
    background-color: #991B1B;
    background-image: none;
    color: #FEE2E2;
    border: 1px solid #DC2626;
    font-weight: 600;
}

.flow-btn-danger:hover {
    background-color: #B91C1C;
    background-image: none;
}

.flow-sidebar, .flow-inspector, .flow-bottom-panel {
    background-color: #111827;
    color: #E2E8F0;
}

.flow-sidebar {
    border-right: 1px solid #1E293B;
}

.flow-inspector {
    border-left: 1px solid #1E293B;
}

.flow-bottom-panel {
    border-top: 1px solid #1E293B;
}

.flow-section-title {
    color: #38BDF8;
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.7px;
}

.flow-muted {
    color: #94A3B8;
    font-size: 12px;
}

.flow-card {
    background-color: #162032;
    border: 1px solid #24324A;
    border-radius: 7px;
    padding: 7px 9px;
}

.flow-node-item {
    background-color: #151F30;
    background-image: none;
    border: 1px solid #223049;
    border-radius: 6px;
    padding: 5px 8px;
}

.flow-node-item:hover {
    background-color: #1C2940;
    border-color: #2563EB;
}

entry, spinbutton, dropdown, textview {
    background-color: #0B101B;
    color: #F1F5F9;
    border: 1px solid #293548;
    border-radius: 6px;
    padding: 3px 7px;
}

entry:focus, textview:focus {
    border-color: #2563EB;
}

textview text {
    background-color: #0B101B;
    color: #E2E8F0;
    font-family: "JetBrains Mono", "Fira Code", "Monospace", monospace;
    font-size: 12px;
}

.flow-log-view, .flow-log-view text {
    background-color: #090D14;
    color: #CBD5E1;
    font-family: "JetBrains Mono", "Monospace", monospace;
    font-size: 12px;
}

.flow-statusbar {
    background-color: #0D131F;
    color: #94A3B8;
    border-top: 1px solid #1E293B;
    padding: 3px 10px;
    font-size: 11px;
}

notebook > header {
    background-color: #0E1420;
    border-bottom: 1px solid #1E293B;
}

notebook > header tab {
    background-color: transparent;
    color: #94A3B8;
    padding: 4px 10px;
    border: none;
}

notebook > header tab:checked {
    color: #38BDF8;
    border-bottom: 2px solid #2563EB;
    font-weight: 600;
}

scrollbar {
    background-color: #0D131F;
}

scrollbar slider {
    background-color: rgba(37, 99, 235, 0.75);
    border-radius: 6px;
    min-width: 7px;
    min-height: 7px;
}

scrollbar slider:hover {
    background-color: rgba(6, 182, 212, 0.92);
}

paned > separator {
    background-color: #1E293B;
    min-width: 2px;
    min-height: 2px;
}
"#;

pub fn install_app_css() {
    if let Some(display) = Display::default() {
        let provider = CssProvider::new();
        #[allow(deprecated)]
        provider.load_from_data(BANYUX_FLOW_CSS);
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
