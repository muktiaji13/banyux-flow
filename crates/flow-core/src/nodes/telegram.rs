use crate::types::{FlowValueType, NodeCategory, NodeTypeSpec, ParamSpec, PortDef};

pub fn telegram_nodes() -> Vec<NodeTypeSpec> {
    let mut parse_mode_param = ParamSpec::select(
        "parse_mode",
        "Parse Mode",
        &["", "Markdown", "HTML"],
        "",
        "Formatting mode (optional)",
    );
    parse_mode_param.required = false;

    vec![
        NodeTypeSpec {
            type_id: "trigger.telegram_message".into(),
            display_name: "Telegram Bot Message".into(),
            category: NodeCategory::Triggers,
            version: "1.0".into(),
            description: "Listens for incoming Telegram bot chat messages via lightweight getUpdates long-polling."
                .into(),
            documentation: "Receives incoming chat messages/commands when Bot Listen or watch-triggers is active. Supports manual test runs via sample_text/sample_chat_id."
                .into(),
            mkti_mapping: "Flow Telegram Poller -> mukutistsh run -- <telegram_update_json>".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![],
            outputs: vec![
                PortDef::output("trigger", "Trigger", FlowValueType::Trigger),
                PortDef::output("text", "Message Text", FlowValueType::String),
                PortDef::output("command", "Command", FlowValueType::String),
                PortDef::output("args", "Command Args", FlowValueType::String),
                PortDef::output("chat_id", "Chat ID", FlowValueType::String),
                PortDef::output("user_id", "User ID", FlowValueType::String),
                PortDef::output("username", "Username", FlowValueType::String),
                PortDef::output("first_name", "First Name", FlowValueType::String),
                PortDef::output("message_id", "Message ID", FlowValueType::Number),
                PortDef::output("message", "Message Object", FlowValueType::Object),
            ],
            params: vec![
                ParamSpec::secret_required(
                    "bot_token",
                    "Bot Token",
                    "{{vars.telegram_bot_token}}",
                    "Telegram bot token from @BotFather or {{vars.telegram_bot_token}}",
                ),
                ParamSpec::text(
                    "command_filter",
                    "Command Filter",
                    "",
                    false,
                    "Optional comma-separated commands/prefixes (e.g. /start,/status). Empty accepts all text chats.",
                ),
                ParamSpec::text(
                    "allowed_chat_ids",
                    "Allowed Chat IDs",
                    "",
                    false,
                    "Optional comma-separated chat ID allowlist. Empty accepts any chat.",
                ),
                ParamSpec::text(
                    "sample_text",
                    "Sample Text (Manual Run)",
                    "/status",
                    false,
                    "Fallback text when manually clicking Run in the editor.",
                ),
                ParamSpec::text(
                    "sample_chat_id",
                    "Sample Chat ID (Manual Run)",
                    "",
                    false,
                    "Optional fallback chat ID when manually testing sends in the editor.",
                ),
            ],
        },
        NodeTypeSpec {
            type_id: "telegram.send_message".into(),
            display_name: "Telegram Send Message".into(),
            category: NodeCategory::Telegram,
            version: "1.0".into(),
            description: "Sends a text message or reply through the Telegram Bot API."
                .into(),
            documentation: "Posts to sendMessage with {{node.field}} and {{vars.key}} template substitution. Fails cleanly on empty chat_id or non-2xx/ok=false API responses."
                .into(),
            mkti_mapping: "@python Telegram Bot API sendMessage".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![
                PortDef::input("in", "Trigger", FlowValueType::Any, false),
                PortDef::input("chat_id", "Chat ID", FlowValueType::Any, false),
                PortDef::input("text", "Text", FlowValueType::Any, false),
            ],
            outputs: vec![
                PortDef::output("message_id", "Message ID", FlowValueType::Number),
                PortDef::output("ok", "OK", FlowValueType::Boolean),
                PortDef::output("response", "API Response", FlowValueType::Object),
                PortDef::error_output(),
            ],
            params: vec![
                ParamSpec::secret_required(
                    "bot_token",
                    "Bot Token",
                    "{{vars.telegram_bot_token}}",
                    "Telegram bot token or {{vars.telegram_bot_token}}",
                ),
                ParamSpec::text(
                    "chat_id",
                    "Chat ID",
                    "{{n1.chat_id}}",
                    false,
                    "Target Telegram chat_id or expression (falls back to connected chat_id port)",
                ),
                ParamSpec::code(
                    "text",
                    "Message Text",
                    "{{n1.text}}",
                    false,
                    "Message body or template (falls back to connected text port)",
                ),
                ParamSpec::text(
                    "reply_to_message_id",
                    "Reply To Message ID",
                    "",
                    false,
                    "Optional message_id to reply to",
                ),
                parse_mode_param,
            ],
        },
        NodeTypeSpec {
            type_id: "telegram.send_document".into(),
            display_name: "Telegram Send Document".into(),
            category: NodeCategory::Telegram,
            version: "1.0".into(),
            description: "Uploads and sends a local file as a Telegram document."
                .into(),
            documentation: "Posts multipart/form-data to sendDocument. Accepts a path parameter or upstream file port."
                .into(),
            mkti_mapping: "@python Telegram Bot API sendDocument".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![
                PortDef::input("in", "Trigger", FlowValueType::Any, false),
                PortDef::input("file", "File", FlowValueType::FileRef, false),
            ],
            outputs: vec![
                PortDef::output("message_id", "Message ID", FlowValueType::Number),
                PortDef::output("ok", "OK", FlowValueType::Boolean),
                PortDef::output("response", "API Response", FlowValueType::Object),
                PortDef::error_output(),
            ],
            params: vec![
                ParamSpec::secret_required(
                    "bot_token",
                    "Bot Token",
                    "{{vars.telegram_bot_token}}",
                    "Telegram bot token or {{vars.telegram_bot_token}}",
                ),
                ParamSpec::text(
                    "chat_id",
                    "Chat ID",
                    "{{n1.chat_id}}",
                    false,
                    "Target Telegram chat_id or expression",
                ),
                ParamSpec::path(
                    "file_path",
                    "File Path",
                    "",
                    false,
                    "Local file path to send (falls back to upstream file port)",
                ),
                ParamSpec::text(
                    "caption",
                    "Caption",
                    "",
                    false,
                    "Optional file caption",
                ),
            ],
        },
    ]
}

pub fn register(out: &mut Vec<NodeTypeSpec>) {
    out.extend(telegram_nodes());
}
