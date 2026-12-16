pub mod data;
pub mod desktop_system_notify;
pub mod files;
pub mod logic;
pub mod scripts;
pub mod telegram;
pub mod triggers;

use crate::types::NodeTypeSpec;

pub fn all_builtin_node_specs() -> Vec<NodeTypeSpec> {
    let mut specs = Vec::with_capacity(100);
    triggers::register(&mut specs);
    files::register(&mut specs);
    logic::register(&mut specs);
    data::register(&mut specs);
    scripts::register(&mut specs);
    desktop_system_notify::register(&mut specs);
    telegram::register(&mut specs);
    specs
}
