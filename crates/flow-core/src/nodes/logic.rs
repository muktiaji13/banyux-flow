use crate::types::{FlowValueType, NodeCategory, NodeTypeSpec, ParamSpec, PortDef};

pub fn register(out: &mut Vec<NodeTypeSpec>) {
    out.extend([
        NodeTypeSpec {
            type_id: "logic.if".into(),
            display_name: "If".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Routes execution to `true_out` or `false_out` based on a condition."
                .into(),
            documentation: "Supports boolean port input or comparison operator against `expected`."
                .into(),
            mkti_mapping: "@python branch gate activating true_out / false_out".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![
                PortDef::input("value", "Value", FlowValueType::Any, true),
                PortDef::input("compare_to", "Compare To", FlowValueType::Any, false),
            ],
            outputs: vec![
                PortDef::output("true_out", "True", FlowValueType::Any),
                PortDef::output("false_out", "False", FlowValueType::Any),
            ],
            params: vec![
                ParamSpec::select(
                    "operator",
                    "Operator",
                    &["truthy", "eq", "ne", "gt", "gte", "lt", "lte", "contains"],
                    "truthy",
                    "Condition evaluation operator",
                ),
                ParamSpec::text(
                    "expected",
                    "Expected Value",
                    "",
                    false,
                    "Comparison target if `compare_to` port unconnected",
                ),
            ],
        },
        NodeTypeSpec {
            type_id: "logic.else".into(),
            display_name: "Else".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Fallback branch adapter paired with an `If` false branch.".into(),
            documentation: "Forwards payload along fallback branch.".into(),
            mkti_mapping: "@python fallback branch passthrough".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input(
                "in",
                "False Branch",
                FlowValueType::Any,
                true,
            )],
            outputs: vec![PortDef::output("out", "Else Out", FlowValueType::Any)],
            params: vec![],
        },
        NodeTypeSpec {
            type_id: "logic.switch".into(),
            display_name: "Switch".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Multi-way branch matching value against Case 1, Case 2, or Default."
                .into(),
            documentation: "Activates only the matching case output port.".into(),
            mkti_mapping: "@python multi-branch selector".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("value", "Value", FlowValueType::Any, true)],
            outputs: vec![
                PortDef::output("case_1", "Case 1", FlowValueType::Any),
                PortDef::output("case_2", "Case 2", FlowValueType::Any),
                PortDef::output("default", "Default", FlowValueType::Any),
            ],
            params: vec![
                ParamSpec::text(
                    "case_1_val",
                    "Case 1 Match",
                    "ok",
                    false,
                    "String/value for Case 1",
                ),
                ParamSpec::text(
                    "case_2_val",
                    "Case 2 Match",
                    "err",
                    false,
                    "String/value for Case 2",
                ),
            ],
        },
        NodeTypeSpec {
            type_id: "logic.compare".into(),
            display_name: "Compare".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Compares A and B and outputs a Boolean result.".into(),
            documentation: "Supports numeric and string comparisons.".into(),
            mkti_mapping: "@python typed comparator".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![
                PortDef::input("a", "Value A", FlowValueType::Any, true),
                PortDef::input("b", "Value B", FlowValueType::Any, false),
            ],
            outputs: vec![PortDef::output("result", "Result", FlowValueType::Boolean)],
            params: vec![
                ParamSpec::select(
                    "op",
                    "Operator",
                    &["eq", "ne", "gt", "gte", "lt", "lte", "contains"],
                    "eq",
                    "Comparison mode",
                ),
                ParamSpec::text(
                    "b_fallback",
                    "Fallback B",
                    "0",
                    false,
                    "Right-hand operand when port B unconnected",
                ),
            ],
        },
        bool_gate_spec("logic.and", "AND", "Logical conjunction (A AND B).", true),
        bool_gate_spec("logic.or", "OR", "Logical disjunction (A OR B).", true),
        bool_gate_spec("logic.not", "NOT", "Logical negation (!A).", false),
        NodeTypeSpec {
            type_id: "logic.loop".into(),
            display_name: "Loop".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description:
                "Generates an Array of `0..count` indices bounded by `max_loop_iterations`.".into(),
            documentation: "Bounded iteration generator preventing infinite loops.".into(),
            mkti_mapping: "@python bounded range generator".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("in", "Trigger", FlowValueType::Any, false)],
            outputs: vec![
                PortDef::output("items", "Indices", FlowValueType::Array),
                PortDef::output("done", "Completed", FlowValueType::Trigger),
            ],
            params: vec![ParamSpec::number(
                "count",
                "Iteration Count",
                5.0,
                true,
                "Number of loop iterations",
            )],
        },
        NodeTypeSpec {
            type_id: "logic.for_each".into(),
            display_name: "For Each".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Iterates safely over an Array with workflow `max_loop_iterations` guard."
                .into(),
            documentation: "Applies optional field extraction or passes bounded items downstream."
                .into(),
            mkti_mapping: "@python bounded array iterator".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("items", "Array", FlowValueType::Array, true)],
            outputs: vec![
                PortDef::output("items", "Processed Items", FlowValueType::Array),
                PortDef::output("count", "Item Count", FlowValueType::Number),
            ],
            params: vec![ParamSpec::text(
                "extract_key",
                "Extract Object Key (optional)",
                "",
                false,
                "Optional field to map from each element",
            )],
        },
        NodeTypeSpec {
            type_id: "logic.while".into(),
            display_name: "While".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Bounded `while` accumulator guarded by `max_loop_iterations`.".into(),
            documentation: "Guaranteed termination via hard iteration ceiling.".into(),
            mkti_mapping: "@python bounded while loop".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input(
                "seed",
                "Initial Value",
                FlowValueType::Number,
                false,
            )],
            outputs: vec![PortDef::output(
                "final",
                "Final Value",
                FlowValueType::Number,
            )],
            params: vec![
                ParamSpec::number("target", "Stop At Value", 10.0, true, "Upper bound"),
                ParamSpec::number(
                    "step",
                    "Increment Step",
                    1.0,
                    true,
                    "Step added per iteration",
                ),
            ],
        },
        NodeTypeSpec {
            type_id: "logic.delay".into(),
            display_name: "Delay".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Pauses workflow execution for N milliseconds (cancellable).".into(),
            documentation: "Runs inside MukutistSh worker process without blocking GTK UI.".into(),
            mkti_mapping: "@python time.sleep(ms / 1000)".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("in", "In", FlowValueType::Any, false)],
            outputs: vec![PortDef::output("out", "Out", FlowValueType::Any)],
            params: vec![ParamSpec::number(
                "delay_ms",
                "Delay (ms)",
                250.0,
                true,
                "Milliseconds to wait",
            )],
        },
        NodeTypeSpec {
            type_id: "logic.retry".into(),
            display_name: "Retry".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description:
                "Configures bounded retry policy and backoff metadata for downstream steps.".into(),
            documentation:
                "Annotates execution envelope and retries transient failures up to max attempts."
                    .into(),
            mkti_mapping: "@python retry policy wrapper".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("in", "In", FlowValueType::Any, true)],
            outputs: vec![PortDef::output("out", "Out", FlowValueType::Any)],
            params: vec![
                ParamSpec::number(
                    "max_attempts",
                    "Max Attempts",
                    3.0,
                    true,
                    "Maximum attempts (1..10)",
                ),
                ParamSpec::number(
                    "backoff_ms",
                    "Backoff (ms)",
                    200.0,
                    false,
                    "Wait time between attempts",
                ),
            ],
        },
        NodeTypeSpec {
            type_id: "logic.merge".into(),
            display_name: "Merge".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Combines two incoming branches into a unified value or tuple object."
                .into(),
            documentation: "Passes whichever branch executed (or both `{left, right}`).".into(),
            mkti_mapping: "@python branch coalescer".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![
                PortDef::input("left", "Branch A", FlowValueType::Any, false),
                PortDef::input("right", "Branch B", FlowValueType::Any, false),
            ],
            outputs: vec![PortDef::output("merged", "Merged", FlowValueType::Any)],
            params: vec![],
        },
        NodeTypeSpec {
            type_id: "logic.split".into(),
            display_name: "Split".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Fan-out node broadcasting one value to two parallel downstream branches."
                .into(),
            documentation: "Clones structured JSON reference cleanly to `out_a` and `out_b`."
                .into(),
            mkti_mapping: "@python dual fan-out".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("in", "In", FlowValueType::Any, true)],
            outputs: vec![
                PortDef::output("out_a", "Branch A", FlowValueType::Any),
                PortDef::output("out_b", "Branch B", FlowValueType::Any),
            ],
            params: vec![],
        },
        NodeTypeSpec {
            type_id: "logic.filter".into(),
            display_name: "Filter".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description:
                "Continues downstream only if condition holds; otherwise marks downstream Skipped."
                    .into(),
            documentation: "Clean inline guard node.".into(),
            mkti_mapping: "@python guard filter".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("in", "Value", FlowValueType::Any, true)],
            outputs: vec![PortDef::output("passed", "Passed", FlowValueType::Any)],
            params: vec![ParamSpec::text(
                "must_contain",
                "Must Contain Substring (empty = truthy)",
                "",
                false,
                "Required substring or truthy check",
            )],
        },
        NodeTypeSpec {
            type_id: "logic.stop".into(),
            display_name: "Stop Workflow".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description: "Halts remaining workflow steps cleanly with a custom status message."
                .into(),
            documentation: "Marks subsequent nodes Skipped and ends the run.".into(),
            mkti_mapping: "@python workflow halt flag".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input("in", "Trigger", FlowValueType::Any, true)],
            outputs: vec![],
            params: vec![ParamSpec::text(
                "reason",
                "Stop Message",
                "Stopped by workflow rule",
                false,
                "Completion message",
            )],
        },
        NodeTypeSpec {
            type_id: "logic.error_handler".into(),
            display_name: "Error Handler".into(),
            category: NodeCategory::Logic,
            version: "1.0".into(),
            description:
                "Captures errors from an upstream node's `error` port and produces recovery data."
                    .into(),
            documentation: "Prevents workflow abort when wired to a node's Error port.".into(),
            mkti_mapping: "@python error recovery handler".into(),
            destructive: false,
            plugin_source: None,
            inputs: vec![PortDef::input(
                "error",
                "Error Input",
                FlowValueType::Object,
                true,
            )],
            outputs: vec![
                PortDef::output("recovered", "Fallback Value", FlowValueType::Object),
                PortDef::output("message", "Error Message", FlowValueType::String),
            ],
            params: vec![ParamSpec::code(
                "fallback_json",
                "Fallback JSON",
                "{\"recovered\": true}",
                false,
                "Fallback object emitted on error",
            )],
        },
    ]);
}

fn bool_gate_spec(id: &str, name: &str, desc: &str, binary: bool) -> NodeTypeSpec {
    let mut inputs = vec![PortDef::input("a", "A", FlowValueType::Boolean, true)];
    if binary {
        inputs.push(PortDef::input("b", "B", FlowValueType::Boolean, true));
    }
    NodeTypeSpec {
        type_id: id.into(),
        display_name: name.into(),
        category: NodeCategory::Logic,
        version: "1.0".into(),
        description: desc.into(),
        documentation: "Boolean logic operator.".into(),
        mkti_mapping: "@python boolean evaluator".into(),
        destructive: false,
        plugin_source: None,
        inputs,
        outputs: vec![PortDef::output("result", "Result", FlowValueType::Boolean)],
        params: vec![],
    }
}
