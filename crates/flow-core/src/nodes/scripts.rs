use crate::types::{FlowValueType, NodeCategory, NodeTypeSpec, ParamSpec, PortDef};

pub fn register(out: &mut Vec<NodeTypeSpec>) {
    out.extend([
        polyglot_script_spec(
            "script.python",
            "Python Script",
            "python",
            "Executes a Python block natively inside MukutistSh (`@python ... @end`).",
            "# `flow_in` holds input port data, `flow_vars` holds workflow variables.\n# Assign `flow_out` to emit structured JSON to downstream nodes.\nflow_out = {\"received\": flow_in, \"ok\": True}\n",
        ),
        polyglot_script_spec(
            "script.bash",
            "Bash Script",
            "sh",
            "Executes a POSIX/Bash block natively inside MukutistSh (`@sh ... @end`).",
            "# Read upstream JSON via `$FLOW_NODE_INPUT_JSON` and emit via `flow_emit_json`.\necho \"Running Bash step in $(pwd)\"\nflow_emit_json '{\"shell_ok\": true}'\n",
        ),
        polyglot_script_spec(
            "script.node",
            "Node.js Script",
            "node",
            "Executes a JavaScript block natively inside MukutistSh (`@node ... @end`).",
            "// `flowIn` holds upstream JSON; call `flowEmit(value)` to pass output downstream.\nconsole.log('Node step input:', JSON.stringify(flowIn));\nflowEmit({ processedBy: 'node', input: flowIn });\n",
        ),
        polyglot_script_spec(
            "script.sql",
            "SQLite Query",
            "sql",
            "Executes an embedded SQLite query block inside MukutistSh (`@sql ... @end`).",
            "SELECT 'banyux-flow' AS engine, datetime('now') AS queried_at;\n",
        ),
        polyglot_script_spec(
            "script.rust",
            "Rust Block",
            "rust",
            "Compiles and runs a cached Rust block inside MukutistSh (`@rust ... @end`).",
            "println!(\"Compiled Rust step active\");\nflow_emit_raw(r#\"{\"rust_ok\": true}\"#);\n",
        ),
        NodeTypeSpec {
            type_id: "script.exec_binary".into(),
            display_name: "Run Executable".into(),
            category: NodeCategory::Scripts,
            version: "1.0".into(),
            description: "Executes a user-selected binary directly with explicit arguments (zero shell eval).".into(),
            documentation: "Spawns executable directly via argv vector with timeout, working directory, stdout/stderr, and exit code capture.".into(),
            mkti_mapping: "@python subprocess.run([executable, *args], shell=False)".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![
                PortDef::input("in", "Trigger / Stdin", FlowValueType::Any, false),
            ],
            outputs: vec![
                PortDef::output("stdout", "Stdout", FlowValueType::String),
                PortDef::output("stderr", "Stderr", FlowValueType::String),
                PortDef::output("exit_code", "Exit Code", FlowValueType::Number),
                PortDef::output("result", "Result Object", FlowValueType::Object),
                PortDef::error_output(),
            ],
            params: vec![
                ParamSpec::path("executable", "Executable Path / Name", "/usr/bin/uname", true, "Program executed directly without shell interpolation"),
                ParamSpec::text("args_json", "Arguments (JSON Array)", "[\"-srm\"]", false, "JSON array of string arguments, e.g. [\"--version\"]"),
                ParamSpec::path("working_dir", "Working Directory", "", false, "Optional working directory"),
                ParamSpec::number("timeout_secs", "Timeout (seconds)", 30.0, false, "Process execution timeout"),
                ParamSpec::boolean("fail_on_nonzero", "Fail on Non-Zero Exit", false, "Emit error if exit_code != 0"),
            ],
        },
        NodeTypeSpec {
            type_id: "script.mkti_raw".into(),
            display_name: "Advanced .mkti Block".into(),
            category: NodeCategory::Scripts,
            version: "1.0".into(),
            description: "Secondary advanced extension embedding user-authored MukutistSh block code.".into(),
            documentation: "Executes inside the same generated MukutistSh pipeline with full `mukti` SDK access.".into(),
            mkti_mapping: "Direct @<language> ... @end block in generated .mkti".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("in", "Input", FlowValueType::Any, false)],
            outputs: vec![
                PortDef::output("out", "Emitted JSON", FlowValueType::Any),
                PortDef::error_output(),
            ],
            params: vec![
                ParamSpec::select(
                    "language",
                    "MukutistSh Language",
                    &["python", "sh", "node", "ts", "lua", "sql", "rust", "c", "cpp", "go"],
                    "python",
                    "Target MukutistSh language adapter",
                ),
                ParamSpec::code("code", "Block Code", "mukti.emit({\"custom\": True})", true, "Raw block source (without @lang / @end wrappers)"),
            ],
        },
    ]);
}

fn polyglot_script_spec(
    type_id: &str,
    display_name: &str,
    lang_tag: &str,
    desc: &str,
    default_code: &str,
) -> NodeTypeSpec {
    NodeTypeSpec {
        type_id: type_id.into(),
        display_name: display_name.into(),
        category: NodeCategory::Scripts,
        version: "1.0".into(),
        description: desc.into(),
        documentation: format!(
            "Compiles to a dedicated `@{lang_tag} ... @end` block in the generated `.mkti` script and exchanges JSON via MukutistSh IPC."
        ),
        mkti_mapping: format!("@{lang_tag} ... @end"),
        destructive: false,
        plugin_source: None,
        inputs: vec![PortDef::input("in", "JSON Input", FlowValueType::Any, false)],
        outputs: vec![
            PortDef::output("out", "JSON Output", FlowValueType::Any),
            PortDef::output("stdout", "Stdout", FlowValueType::String),
            PortDef::error_output(),
        ],
        params: vec![
            ParamSpec::code("code", "Script Source", default_code, true, "Code executed by MukutistSh"),
            ParamSpec::path("working_dir", "Working Directory", "", false, "Optional working directory"),
        ],
    }
}
