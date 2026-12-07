use crate::error::McpaxError;
use serde_json::{Map, Value};
use std::fs;
use std::path::Path;

pub fn resolve_tool_args(
    kv_pairs: &[String],
    stdin_json: Option<&str>,
    file_path: Option<&Path>,
    schema: Option<&Value>,
) -> Result<Value, McpaxError> {
    if stdin_json.is_some() && file_path.is_some() {
        return Err(McpaxError::validation(
            "cannot combine --stdin and --file",
            None,
        ));
    }

    let mut base = if let Some(path) = file_path {
        let content = fs::read_to_string(path)?;
        parse_json_object(&content, "--file")?
    } else if let Some(raw) = stdin_json {
        if raw.trim().is_empty() {
            Map::new()
        } else {
            parse_json_object(raw, "--stdin")?
        }
    } else {
        Map::new()
    };

    for pair in kv_pairs {
        let (key, raw_val) = pair.split_once('=').ok_or_else(|| {
            McpaxError::validation(
                format!("invalid argument '{pair}' (expected key=value)"),
                Some("mcpax call --help".to_string()),
            )
        })?;
        let key = key.trim();
        if key.is_empty() {
            return Err(McpaxError::validation(
                format!("empty key in argument '{pair}'"),
                None,
            ));
        }
        let prop_type = schema.and_then(|s| property_type(s, key));
        let parsed = coerce_value(raw_val, prop_type.as_deref());
        base.insert(key.to_string(), parsed);
    }

    Ok(Value::Object(base))
}

fn parse_json_object(raw: &str, source: &str) -> Result<Map<String, Value>, McpaxError> {
    let val: Value = serde_json::from_str(raw).map_err(|e| {
        McpaxError::validation(format!("invalid JSON from {source}: {e}"), None)
    })?;
    match val {
        Value::Object(m) => Ok(m),
        _ => Err(McpaxError::validation(
            format!("{source} payload must be a JSON object"),
            None,
        )),
    }
}

fn property_type(schema: &Value, key: &str) -> Option<String> {
    let ty = schema.get("properties")?.get(key)?.get("type")?;
    match ty {
        Value::String(s) => Some(s.clone()),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .find(|t| *t != "null")
            .map(String::from),
        _ => None,
    }
}

fn coerce_value(raw: &str, schema_type: Option<&str>) -> Value {
    match schema_type {
        Some("string") => Value::String(raw.to_string()),
        Some("boolean") => match raw {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => Value::String(raw.to_string()),
        },
        Some("integer") => raw
            .parse::<i64>()
            .map(|n| Value::Number(n.into()))
            .unwrap_or_else(|_| Value::String(raw.to_string())),
        Some("number") => serde_json::from_str::<Value>(raw)
            .ok()
            .filter(|v| v.is_number())
            .unwrap_or_else(|| Value::String(raw.to_string())),
        Some("array") | Some("object") => {
            serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
        }
        _ => heuristic_coerce(raw),
    }
}

fn heuristic_coerce(raw: &str) -> Value {
    match raw {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" => Value::Null,
        _ => {
            if raw.starts_with('{') || raw.starts_with('[') {
                if let Ok(v) = serde_json::from_str::<Value>(raw) {
                    return v;
                }
            }
            if let Ok(i) = raw.parse::<i64>() {
                return Value::Number(i.into());
            }
            if let Ok(f) = raw.parse::<f64>() {
                if let Some(num) = serde_json::Number::from_f64(f) {
                    return Value::Number(num);
                }
            }
            Value::String(raw.to_string())
        }
    }
}
