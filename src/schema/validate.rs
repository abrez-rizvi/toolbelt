// shortcut: pre-flight validator checks required/type/enum only, upgrade: full draft-2020-12 schema check if false negatives surface
use crate::error::McpaxError;
use crate::model::ToolDef;
use serde_json::Value;

pub fn validate_args(tool: &ToolDef, args: &Value) -> Result<(), McpaxError> {
    let hint = Some(format!("mcpax schema {}.{}", tool.server, tool.name));
    let Some(obj) = args.as_object() else {
        return Err(McpaxError::validation(
            format!("arguments for {}.{} must be a JSON object", tool.server, tool.name),
            hint,
        ));
    };

    if let Some(req_arr) = tool.input_schema.get("required").and_then(|v| v.as_array()) {
        for req in req_arr {
            if let Some(key) = req.as_str() {
                match obj.get(key) {
                    None | Some(Value::Null) => {
                        return Err(McpaxError::validation(
                            format!("missing required arg '{key}' for {}.{}", tool.server, tool.name),
                            hint,
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
    }

    if let Some(props) = tool
        .input_schema
        .get("properties")
        .and_then(|v| v.as_object())
    {
        for (key, val) in obj {
            let Some(prop_schema) = props.get(key) else {
                continue;
            };
            if let Some(expected_ty) = prop_schema.get("type") {
                if !matches_schema_type(val, expected_ty) {
                    return Err(McpaxError::validation(
                        format!(
                            "arg '{key}' for {}.{} expected type {expected_ty}",
                            tool.server, tool.name
                        ),
                        hint,
                    ));
                }
            }
            if let Some(enum_vals) = prop_schema.get("enum").and_then(|v| v.as_array()) {
                if !enum_vals.is_empty() && !enum_vals.contains(val) {
                    let allowed: Vec<String> = enum_vals.iter().map(|v| v.to_string()).collect();
                    return Err(McpaxError::validation(
                        format!(
                            "arg '{key}' for {}.{} must be one of [{}]",
                            tool.server,
                            tool.name,
                            allowed.join(", ")
                        ),
                        hint,
                    ));
                }
            }
        }
    }

    Ok(())
}

fn matches_schema_type(val: &Value, expected: &Value) -> bool {
    match expected {
        Value::String(t) => matches_single_type(val, t),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .any(|t| matches_single_type(val, t)),
        _ => true,
    }
}

fn matches_single_type(val: &Value, t: &str) -> bool {
    match t {
        "string" => val.is_string(),
        "boolean" => val.is_boolean(),
        "integer" => val.as_i64().is_some() || val.as_u64().is_some(),
        "number" => val.is_number(),
        "array" => val.is_array(),
        "object" => val.is_object(),
        "null" => val.is_null(),
        _ => true,
    }
}
