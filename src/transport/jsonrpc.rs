use crate::error::McpaxError;
use crate::model::{ContentBlock, RawToolResult, ToolDef};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Serialize)]
pub struct JsonRpcRequest<'a> {
    pub jsonrpc: &'static str,
    pub id: u64,
    pub method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcNotification<'a> {
    pub jsonrpc: &'static str,
    pub method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct JsonRpcResponse {
    #[serde(default)]
    pub id: Option<Value>,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(default)]
    pub data: Option<Value>,
}

pub fn initialize_params() -> Value {
    json!({
        "protocolVersion": "2024-11-05",
        "capabilities": {},
        "clientInfo": {
            "name": "mcpax",
            "version": env!("CARGO_PKG_VERSION")
        }
    })
}

pub fn try_parse_response_line(line: &str) -> Option<JsonRpcResponse> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let resp: JsonRpcResponse = serde_json::from_str(trimmed).ok()?;
    if resp.id.is_none() && resp.result.is_none() && resp.error.is_none() {
        return None;
    }
    Some(resp)
}

pub fn matches_request_id(resp_id: &Option<Value>, expected: u64) -> bool {
    match resp_id {
        Some(Value::Number(n)) => n.as_u64() == Some(expected),
        Some(Value::String(s)) => s.parse::<u64>().ok() == Some(expected),
        _ => false,
    }
}

pub fn parse_tools_list_result(server: &str, val: &Value) -> Result<Vec<ToolDef>, McpaxError> {
    let arr = val
        .get("tools")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            McpaxError::transport(
                format!("invalid tools/list response from '{server}'"),
                None,
            )
        })?;

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let description = item
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let input_schema = item
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
        let ann = item.get("annotations");
        let read_only_hint = ann
            .and_then(|a| a.get("readOnlyHint"))
            .and_then(|v| v.as_bool());
        let destructive_hint = ann
            .and_then(|a| a.get("destructiveHint"))
            .and_then(|v| v.as_bool());

        out.push(ToolDef {
            server: server.to_string(),
            name: name.to_string(),
            description,
            input_schema,
            read_only_hint,
            destructive_hint,
        });
    }
    Ok(out)
}

pub fn parse_call_result(server: &str, tool: &str, val: &Value) -> Result<RawToolResult, McpaxError> {
    let is_error = val
        .get("isError")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let structured_content = val.get("structuredContent").cloned();
    let content: Vec<ContentBlock> = val
        .get("content")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| {
            McpaxError::transport(
                format!("invalid tools/call content from '{server}.{tool}': {e}"),
                None,
            )
        })?
        .unwrap_or_default();

    let raw = RawToolResult {
        content,
        is_error,
        structured_content,
    };

    if raw.is_error {
        let msg = raw
            .content
            .iter()
            .filter_map(|c| c.text.as_deref())
            .collect::<Vec<_>>()
            .join(" ");
        let detail = if msg.is_empty() {
            "tool returned isError=true".to_string()
        } else {
            msg
        };
        return Err(McpaxError::runtime(
            format!("{server}.{tool} failed: {detail}"),
            Some(format!("mcpax schema {server}.{tool}")),
        ));
    }

    Ok(raw)
}
