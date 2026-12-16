use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowValueType {
    Any,
    Trigger,
    String,
    Number,
    Boolean,
    Null,
    Array,
    Object,
    FileRef,
    BinaryRef,
}

impl FlowValueType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "Any",
            Self::Trigger => "Trigger",
            Self::String => "String",
            Self::Number => "Number",
            Self::Boolean => "Boolean",
            Self::Null => "Null",
            Self::Array => "Array",
            Self::Object => "Object",
            Self::FileRef => "FileRef",
            Self::BinaryRef => "BinaryRef",
        }
    }

    /// Checks whether an output of type `self` may connect to an input expecting `target`.
    pub fn can_connect_to(self, target: Self) -> bool {
        if self == target || target == Self::Any || self == Self::Any {
            return true;
        }
        // Trigger outputs can trigger any downstream trigger input or start an Object/Any chain
        if self == Self::Trigger && matches!(target, Self::Trigger | Self::Object) {
            return true;
        }
        // FileRef carries a canonical path + metadata object, compatible with String path or Object inputs
        if self == Self::FileRef && matches!(target, Self::String | Self::Object) {
            return true;
        }
        if self == Self::String && target == Self::FileRef {
            return true;
        }
        false
    }

    pub fn accent_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Trigger => (0x38, 0xBD, 0xF8),   // Cyan
            Self::FileRef => (0x3B, 0x82, 0xF6),   // Cobalt Blue
            Self::BinaryRef => (0x63, 0x66, 0xF1), // Indigo
            Self::String => (0x10, 0xB9, 0x81),    // Emerald
            Self::Number => (0xF5, 0x9E, 0x0B),    // Amber
            Self::Boolean => (0xA8, 0x55, 0xF7),   // Violet
            Self::Array => (0x06, 0xB6, 0xD4),     // Teal-Cyan
            Self::Object => (0x60, 0xA5, 0xFA),    // Sky Blue
            Self::Null => (0x64, 0x74, 0x8B),      // Slate
            Self::Any => (0x94, 0xA3, 0xB8),       // Light Slate
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategory {
    Triggers,
    Files,
    Logic,
    Data,
    Scripts,
    Desktop,
    System,
    Notifications,
    Telegram,
    Plugins,
}

impl NodeCategory {
    pub const ALL: [NodeCategory; 10] = [
        Self::Triggers,
        Self::Files,
        Self::Logic,
        Self::Data,
        Self::Scripts,
        Self::Desktop,
        Self::System,
        Self::Notifications,
        Self::Telegram,
        Self::Plugins,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Triggers => "Triggers",
            Self::Files => "Files",
            Self::Logic => "Logic",
            Self::Data => "Data",
            Self::Scripts => "Scripts",
            Self::Desktop => "Desktop",
            Self::System => "System",
            Self::Notifications => "Notifications",
            Self::Telegram => "Telegram",
            Self::Plugins => "Plugins",
        }
    }

    pub fn header_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Triggers => (0x08, 0x91, 0xB2),      // Cyan
            Self::Files => (0x25, 0x63, 0xEB),         // Cobalt Blue
            Self::Logic => (0x7C, 0x3A, 0xED),         // Violet
            Self::Data => (0x0D, 0x94, 0x88),          // Teal
            Self::Scripts => (0xD9, 0x77, 0x06),       // Amber
            Self::Desktop => (0x1D, 0x4E, 0xD8),       // Royal Blue
            Self::System => (0x47, 0x55, 0x69),        // Steel Slate
            Self::Notifications => (0x02, 0x84, 0xC7), // Sky
            Self::Telegram => (0x22, 0x9E, 0xD9),      // Telegram Blue
            Self::Plugins => (0x4F, 0x46, 0xE5),       // Indigo
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortDef {
    pub name: String,
    pub label: String,
    pub data_type: FlowValueType,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub is_error_port: bool,
}

impl PortDef {
    pub fn input(name: &str, label: &str, data_type: FlowValueType, required: bool) -> Self {
        Self {
            name: name.to_string(),
            label: label.to_string(),
            data_type,
            required,
            is_error_port: false,
        }
    }

    pub fn output(name: &str, label: &str, data_type: FlowValueType) -> Self {
        Self {
            name: name.to_string(),
            label: label.to_string(),
            data_type,
            required: false,
            is_error_port: false,
        }
    }

    pub fn error_output() -> Self {
        Self {
            name: "error".to_string(),
            label: "Error".to_string(),
            data_type: FlowValueType::Object,
            required: false,
            is_error_port: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "options", rename_all = "snake_case")]
pub enum ParamKind {
    Text,
    MultilineCode,
    Number,
    Boolean,
    Select(Vec<String>),
    FilePath,
    Secret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
    pub key: String,
    pub label: String,
    pub description: String,
    pub kind: ParamKind,
    pub default_value: serde_json::Value,
    pub required: bool,
}

impl ParamSpec {
    pub fn text(key: &str, label: &str, default_str: &str, required: bool, desc: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::Text,
            default_value: serde_json::Value::String(default_str.into()),
            required,
        }
    }

    pub fn path(key: &str, label: &str, default_str: &str, required: bool, desc: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::FilePath,
            default_value: serde_json::Value::String(default_str.into()),
            required,
        }
    }

    pub fn code(key: &str, label: &str, default_code: &str, required: bool, desc: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::MultilineCode,
            default_value: serde_json::Value::String(default_code.into()),
            required,
        }
    }

    pub fn number(key: &str, label: &str, default_num: f64, required: bool, desc: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::Number,
            default_value: serde_json::json!(default_num),
            required,
        }
    }

    pub fn boolean(key: &str, label: &str, default_bool: bool, desc: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::Boolean,
            default_value: serde_json::Value::Bool(default_bool),
            required: false,
        }
    }

    pub fn select(
        key: &str,
        label: &str,
        choices: &[&str],
        default_choice: &str,
        desc: &str,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::Select(choices.iter().map(|s| (*s).to_string()).collect()),
            default_value: serde_json::Value::String(default_choice.into()),
            required: true,
        }
    }

    pub fn secret(key: &str, label: &str, desc: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::Secret,
            default_value: serde_json::Value::String(String::new()),
            required: false,
        }
    }

    pub fn secret_required(
        key: &str,
        label: &str,
        default_str: &str,
        desc: &str,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: desc.into(),
            kind: ParamKind::Secret,
            default_value: serde_json::Value::String(default_str.into()),
            required: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeTypeSpec {
    pub type_id: String,
    pub display_name: String,
    pub category: NodeCategory,
    pub version: String,
    pub description: String,
    pub documentation: String,
    pub mkti_mapping: String,
    pub destructive: bool,
    pub plugin_source: Option<String>,
    pub inputs: Vec<PortDef>,
    pub outputs: Vec<PortDef>,
    pub params: Vec<ParamSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeExecStatus {
    #[default]
    Idle,
    Ready,
    Running,
    Paused,
    Success,
    Failed,
    Skipped,
    Cancelled,
}

impl NodeExecStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Ready => "Ready",
            Self::Running => "Running",
            Self::Paused => "Paused",
            Self::Success => "Success",
            Self::Failed => "Failed",
            Self::Skipped => "Skipped",
            Self::Cancelled => "Cancelled",
        }
    }

    pub fn badge_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Idle => (0x47, 0x55, 0x69),
            Self::Ready => (0x3B, 0x82, 0xF6),
            Self::Running => (0x06, 0xB6, 0xD4),
            Self::Paused => (0xF5, 0x9E, 0x0B),
            Self::Success => (0x10, 0xB9, 0x81),
            Self::Failed => (0xEF, 0x44, 0x44),
            Self::Skipped => (0x64, 0x74, 0x8B),
            Self::Cancelled => (0xF9, 0x73, 0x16),
        }
    }
}
