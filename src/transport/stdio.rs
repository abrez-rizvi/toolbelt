use crate::error::McpaxError;
use crate::model::{RawToolResult, ToolDef};
use crate::transport::jsonrpc::{
    initialize_params, matches_request_id, parse_call_result, parse_tools_list_result,
    try_parse_response_line, JsonRpcNotification, JsonRpcRequest, JsonRpcResponse,
};
use crate::transport::process::{configure_process_group, JobGuard};
use crate::transport::{BoxFuture, McpSession};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

pub struct StdioSession {
    server_name: String,
    child: Child,
    _job: JobGuard,
    stdin: Option<BufWriter<ChildStdin>>,
    stdout: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<Vec<String>>>,
    next_id: u64,
    timeout: Duration,
}

impl StdioSession {
    pub async fn connect(
        server_name: &str,
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&Path>,
        timeout: Duration,
    ) -> Result<Self, McpaxError> {
        let mut cmd = build_command(command, args);
        cmd.envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        configure_process_group(&mut cmd);

        let mut child = cmd.spawn().map_err(|e| {
            McpaxError::transport(
                format!("failed to spawn MCP server '{server_name}' ({command}): {e}"),
                Some("mcpax sync".to_string()),
            )
        })?;

        #[cfg(windows)]
        let job = JobGuard::attach(child.raw_handle())?;
        #[cfg(unix)]
        let job = JobGuard::attach_pid(child.id());

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpaxError::transport("missing child stdin", None))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpaxError::transport("missing child stdout", None))?;
        let stderr = child.stderr.take();

        let stderr_tail = Arc::new(Mutex::new(Vec::new()));
        if let Some(err_stream) = stderr {
            let tail = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut reader = BufReader::new(err_stream).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if let Ok(mut guard) = tail.lock() {
                        if guard.len() >= 20 {
                            guard.remove(0);
                        }
                        guard.push(line);
                    }
                }
            });
        }

        let mut session = Self {
            server_name: server_name.to_string(),
            child,
            _job: job,
            stdin: Some(BufWriter::new(stdin)),
            stdout: BufReader::new(stdout),
            stderr_tail,
            next_id: 1,
            timeout,
        };

        session
            .request("initialize", Some(initialize_params()))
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
        let line = format!("{}\n", serde_json::to_string(&frame)?);
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| McpaxError::transport("stdio session closed", None))?;
        stdin.write_all(line.as_bytes()).await.map_err(|e| {
            McpaxError::transport(format!("stdio write failed: {e}"), None)
        })?;
        stdin.flush().await.map_err(|e| {
            McpaxError::transport(format!("stdio flush failed: {e}"), None)
        })?;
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
        let line = format!("{}\n", serde_json::to_string(&frame)?);
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| McpaxError::transport("stdio session closed", None))?;
        stdin.write_all(line.as_bytes()).await.map_err(|e| {
            McpaxError::transport(format!("stdio write failed: {e}"), None)
        })?;
        stdin.flush().await.map_err(|e| {
            McpaxError::transport(format!("stdio flush failed: {e}"), None)
        })?;

        let server = self.server_name.clone();
        let timeout = self.timeout;
        let resp = tokio::time::timeout(timeout, self.read_matching_response(id))
            .await
            .map_err(|_| {
                McpaxError::transport(
                    format!("timeout waiting for '{method}' from '{server}'"),
                    None,
                )
            })??;

        if let Some(err) = resp.error {
            return Err(McpaxError::runtime(
                format!("MCP error from '{server}' ({}): {}", err.code, err.message),
                None,
            ));
        }

        Ok(resp.result.unwrap_or(Value::Null))
    }

    async fn read_matching_response(&mut self, expected_id: u64) -> Result<JsonRpcResponse, McpaxError> {
        let mut buf = String::new();
        loop {
            buf.clear();
            let n = self.stdout.read_line(&mut buf).await.map_err(|e| {
                McpaxError::transport(format!("stdio read failed: {e}"), None)
            })?;
            if n == 0 {
                let tail = self
                    .stderr_tail
                    .lock()
                    .ok()
                    .map(|g| g.join(" | "))
                    .unwrap_or_default();
                let suffix = if tail.is_empty() {
                    String::new()
                } else {
                    format!(" (stderr: {tail})")
                };
                return Err(McpaxError::transport(
                    format!("MCP server '{}' closed stdout unexpectedly{suffix}", self.server_name),
                    None,
                ));
            }
            if let Some(resp) = try_parse_response_line(&buf) {
                if matches_request_id(&resp.id, expected_id) {
                    return Ok(resp);
                }
            }
        }
    }
}

impl McpSession for StdioSession {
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

    fn close(mut self: Box<Self>) -> BoxFuture<'static, Result<(), McpaxError>> {
        Box::pin(async move {
            self.stdin.take();
            let _ = self.child.kill().await;
            let _ = self.child.wait().await;
            Ok(())
        })
    }
}

fn build_command(command: &str, args: &[String]) -> Command {
    #[cfg(windows)]
    {
        let lower = command.to_ascii_lowercase();
        let needs_cmd = lower.ends_with(".cmd")
            || lower.ends_with(".bat")
            || matches!(
                lower.as_str(),
                "npx" | "npm" | "pnpm" | "pnpx" | "yarn" | "uvx"
            );
        if needs_cmd {
            let mut cmd = Command::new("cmd");
            cmd.arg("/C").arg(command).args(args);
            return cmd;
        }
    }
    let mut cmd = Command::new(command);
    cmd.args(args);
    cmd
}
