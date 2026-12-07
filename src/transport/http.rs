use crate::error::McpaxError;
use crate::model::{RawToolResult, ToolDef};
use crate::transport::jsonrpc::{
    matches_request_id, parse_call_result, parse_tools_list_result, try_parse_response_line,
    JsonRpcNotification, JsonRpcRequest, JsonRpcResponse,
};
use crate::transport::{BoxFuture, McpSession};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
use reqwest::{Client, StatusCode, Url};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

const MAX_REDIRECTS: usize = 5;

pub struct HttpSession {
    server_name: String,
    url: String,
    headers: BTreeMap<String, String>,
    session_id: Option<String>,
    client: Client,
    next_id: u64,
}

impl HttpSession {
    pub async fn connect(
        server_name: &str,
        url: &str,
        headers: &BTreeMap<String, String>,
        timeout: Duration,
    ) -> Result<Self, McpaxError> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()
            .map_err(|e| McpaxError::transport(format!("HTTP client build failed: {e}"), None))?;

        let mut session = Self {
            server_name: server_name.to_string(),
            url: url.to_string(),
            headers: headers.clone(),
            session_id: None,
            client,
            next_id: 1,
        };

        session
            .request("initialize", Some(crate::transport::jsonrpc::initialize_params()))
            .await?;
        session
            .notify("notifications/initialized", Some(json!({})))
            .await?;

        Ok(session)
    }

    async fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), McpaxError> {
        let frame = JsonRpcNotification {
            jsonrpc: "2.0",
            method,
            params,
        };
        let body = serde_json::to_string(&frame)?;
        let _ = self.post_with_redirects(&body).await?;
        Ok(())
    }

    async fn request(&mut self, method: &str, params: Option<Value>) -> Result<Value, McpaxError> {
        let id = self.next_id;
        self.next_id += 1;

        let frame = JsonRpcRequest {
            jsonrpc: "2.0",
            id,
            method,
            params,
        };
        let body = serde_json::to_string(&frame)?;
        let (content_type, resp_body) = self.post_with_redirects(&body).await?;

        let rpc_resp = parse_http_rpc_body(&content_type, &resp_body, id).ok_or_else(|| {
            McpaxError::transport(
                format!(
                    "unexpected HTTP MCP response for '{method}' from '{}'",
                    self.server_name
                ),
                None,
            )
        })?;

        if let Some(err) = rpc_resp.error {
            return Err(McpaxError::runtime(
                format!(
                    "MCP error from '{}' ({}): {}",
                    self.server_name, err.code, err.message
                ),
                None,
            ));
        }

        Ok(rpc_resp.result.unwrap_or(Value::Null))
    }

    async fn post_with_redirects(&mut self, body: &str) -> Result<(String, String), McpaxError> {
        let mut current = Url::parse(&self.url).map_err(|e| {
            McpaxError::validation(format!("invalid HTTP URL '{}': {e}", self.url), None)
        })?;
        let origin_host = current.host_str().map(String::from);

        for _ in 0..=MAX_REDIRECTS {
            let same_host = origin_host.as_deref() == current.host_str();
            let req_headers = self.build_headers(same_host)?;

            let resp = self
                .client
                .post(current.clone())
                .headers(req_headers)
                .body(body.to_string())
                .send()
                .await
                .map_err(|e| {
                    McpaxError::transport(
                        format!("HTTP request to '{}' failed: {e}", self.server_name),
                        None,
                    )
                })?;

            if let Some(sid) = resp
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
            {
                self.session_id = Some(sid.to_string());
            }

            let status = resp.status();
            if matches!(
                status,
                StatusCode::MOVED_PERMANENTLY
                    | StatusCode::FOUND
                    | StatusCode::SEE_OTHER
                    | StatusCode::TEMPORARY_REDIRECT
                    | StatusCode::PERMANENT_REDIRECT
            ) {
                let loc = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        McpaxError::transport(
                            format!("redirect {status} missing Location header"),
                            None,
                        )
                    })?;
                current = current.join(loc).map_err(|e| {
                    McpaxError::transport(format!("invalid redirect Location '{loc}': {e}"), None)
                })?;
                continue;
            }

            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                return Err(McpaxError::transport(
                    format!(
                        "HTTP {} from '{}': {}",
                        status.as_u16(),
                        self.server_name,
                        text.trim()
                    ),
                    None,
                ));
            }

            let content_type = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            let text = resp.text().await.map_err(|e| {
                McpaxError::transport(format!("failed reading HTTP body: {e}"), None)
            })?;
            return Ok((content_type, text));
        }

        Err(McpaxError::transport(
            format!("too many HTTP redirects for '{}'", self.server_name),
            None,
        ))
    }

    fn build_headers(&self, include_auth: bool) -> Result<HeaderMap, McpaxError> {
        let mut map = HeaderMap::new();
        map.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        map.insert(
            ACCEPT,
            HeaderValue::from_static("application/json, text/event-stream"),
        );
        if include_auth {
            if let Some(ref sid) = self.session_id {
                if let Ok(val) = HeaderValue::from_str(sid) {
                    map.insert(HeaderName::from_static("mcp-session-id"), val);
                }
            }
            for (k, v) in &self.headers {
                let name = HeaderName::from_bytes(k.as_bytes()).map_err(|e| {
                    McpaxError::validation(format!("invalid header name '{k}': {e}"), None)
                })?;
                let val = HeaderValue::from_str(v).map_err(|e| {
                    McpaxError::validation(format!("invalid header value for '{k}': {e}"), None)
                })?;
                map.insert(name, val);
            }
        }
        Ok(map)
    }
}

impl McpSession for HttpSession {
    fn list_tools(&mut self) -> BoxFuture<'_, Result<Vec<ToolDef>, McpaxError>> {
        Box::pin(async move {
            let val = self.request("tools/list", Some(json!({}))).await?;
            parse_tools_list_result(&self.server_name, &val)
        })
    }

    fn call_tool(
        &mut self,
        name: &str,
        args: Value,
    ) -> BoxFuture<'_, Result<RawToolResult, McpaxError>> {
        let tool_name = name.to_string();
        Box::pin(async move {
            let val = self
                .request(
                    "tools/call",
                    Some(json!({ "name": tool_name, "arguments": args })),
                )
                .await?;
            parse_call_result(&self.server_name, &tool_name, &val)
        })
    }

    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), McpaxError>> {
        Box::pin(async { Ok(()) })
    }
}

fn parse_http_rpc_body(
    content_type: &str,
    body: &str,
    expected_id: u64,
) -> Option<JsonRpcResponse> {
    if content_type.contains("text/event-stream") || body.trim_start().starts_with("event:")
        || body.trim_start().starts_with("data:")
    {
        return parse_sse_response(body, expected_id);
    }
    if let Some(resp) = try_parse_response_line(body) {
        if matches_request_id(&resp.id, expected_id) || resp.id.is_none() {
            return Some(resp);
        }
    }
    None
}

fn parse_sse_response(body: &str, expected_id: u64) -> Option<JsonRpcResponse> {
    let mut data_buf = String::new();
    for line in body.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            if let Some(resp) = try_parse_sse_chunk(&mut data_buf, expected_id) {
                return Some(resp);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("data:") {
            if !data_buf.is_empty() {
                data_buf.push('\n');
            }
            data_buf.push_str(rest.trim_start());
        }
    }
    try_parse_sse_chunk(&mut data_buf, expected_id)
}

fn try_parse_sse_chunk(buf: &mut String, expected_id: u64) -> Option<JsonRpcResponse> {
    if buf.trim().is_empty() {
        buf.clear();
        return None;
    }
    let candidate = std::mem::take(buf);
    if let Some(resp) = try_parse_response_line(&candidate) {
        if matches_request_id(&resp.id, expected_id) || resp.id.is_none() {
            return Some(resp);
        }
    }
    None
}
