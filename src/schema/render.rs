use crate::model::ToolDef;
use serde_json::Value;
use std::collections::HashSet;

pub fn render_ts_signature(tool: &ToolDef) -> String {
    let desc = tool.description.lines().next().unwrap_or("").trim();
    let header = if desc.is_empty() {
        format!("// {}.{}", tool.server, tool.name)
    } else {
        format!("// {}.{} — {desc}", tool.server, tool.name)
    };

    let required = required_set(&tool.input_schema);
    let props = tool
        .input_schema
        .get("properties")
        .and_then(|v| v.as_object());

    let mut lines = vec![header];
    match props {
        Some(map) if !map.is_empty() => {
            lines.push("(args: {".to_string());
            // Put required fields first in declared order, then optional alphabetically.
            let mut ordered_keys: Vec<&str> = Vec::new();
            if let Some(req_arr) = tool.input_schema.get("required").and_then(|v| v.as_array()) {
                for item in req_arr {
                    if let Some(k) = item.as_str() {
                        if map.contains_key(k) {
                            ordered_keys.push(k);
                        }
                    }
                }
            }
            for k in map.keys() {
                if !ordered_keys.contains(&k.as_str()) {
                    ordered_keys.push(k.as_str());
                }
            }

            for k in &ordered_keys {
                let prop_schema = &map[*k];
                let opt = if required.contains(*k) { "" } else { "?" };
                let ts_ty = schema_to_ts(prop_schema, 0);
                lines.push(format!("  {k}{opt}: {ts_ty};"));
            }
            lines.push("})".to_string());

            let req_hints: Vec<String> = ordered_keys
                .iter()
                .filter(|k| required.contains(**k))
                .map(|k| format!("{k}=..."))
                .collect();
            if req_hints.is_empty() {
                lines.push(format!("// next: mcpax call {}.{}", tool.server, tool.name));
            } else {
                lines.push(format!(
                    "// next: mcpax call {}.{} {}",
                    tool.server,
                    tool.name,
                    req_hints.join(" ")
                ));
            }
        }
        _ => {
            lines.push("()".to_string());
            lines.push(format!("// next: mcpax call {}.{}", tool.server, tool.name));
        }
    }

    lines.join("\n")
}

fn required_set(schema: &Value) -> HashSet<String> {
    schema
        .get("required")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn schema_to_ts(schema: &Value, depth: usize) -> String {
    if let Some(enum_vals) = schema.get("enum").and_then(|v| v.as_array()) {
        if !enum_vals.is_empty() {
            let parts: Vec<String> = enum_vals
                .iter()
                .map(|v| match v {
                    Value::String(s) => format!("\"{s}\""),
                    other => other.to_string(),
                })
                .collect();
            return parts.join(" | ");
        }
    }

    match schema.get("type") {
        Some(Value::String(t)) => type_name_to_ts(t, schema, depth),
        Some(Value::Array(arr)) => {
            let parts: Vec<String> = arr
                .iter()
                .filter_map(|v| v.as_str())
                .map(|t| type_name_to_ts(t, schema, depth))
                .collect();
            if parts.is_empty() {
                "unknown".to_string()
            } else {
                parts.join(" | ")
            }
        }
        _ => "unknown".to_string(),
    }
}

fn type_name_to_ts(t: &str, schema: &Value, depth: usize) -> String {
    match t {
        "string" => "string".to_string(),
        "number" | "integer" => "number".to_string(),
        "boolean" => "boolean".to_string(),
        "null" => "null".to_string(),
        "array" => {
            let item_ty = schema
                .get("items")
                .map(|s| schema_to_ts(s, depth + 1))
                .unwrap_or_else(|| "unknown".to_string());
            if item_ty.contains(" | ") {
                format!("({item_ty})[]")
            } else {
                format!("{item_ty}[]")
            }
        }
        "object" => {
            if depth >= 1 {
                return "Record<string, unknown>".to_string();
            }
            if let Some(props) = schema.get("properties").and_then(|v| v.as_object()) {
                if !props.is_empty() && props.len() <= 4 {
                    let req = required_set(schema);
                    let fields: Vec<String> = props
                        .iter()
                        .map(|(k, v)| {
                            let opt = if req.contains(k) { "" } else { "?" };
                            format!("{k}{opt}: {}", schema_to_ts(v, depth + 1))
                        })
                        .collect();
                    return format!("{{ {} }}", fields.join("; "));
                }
            }
            "Record<string, unknown>".to_string()
        }
        _ => "unknown".to_string(),
    }
}
