// shortcut: stateless DirectTransportFactory spawns per call/batch, upgrade: v0.2 warm local IPC daemon behind TransportFactory
pub mod http;
pub mod jsonrpc;
pub mod process;
pub mod stdio;

use crate::error::McpaxError;
use crate::model::{RawToolResult, ServerEntry, ToolDef, TransportConfig};
use http::HttpSession;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use stdio::StdioSession;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait McpSession: Send {
    fn list_tools(&mut self) -> BoxFuture<'_, Result<Vec<ToolDef>, McpaxError>>;
    fn call_tool(
        &mut self,
        name: &str,
        args: Value,
    ) -> BoxFuture<'_, Result<RawToolResult, McpaxError>>;
    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), McpaxError>>;
}

pub trait TransportFactory: Send + Sync {
    fn connect<'a>(
        &'a self,
        server: &'a ServerEntry,
    ) -> BoxFuture<'a, Result<Box<dyn McpSession>, McpaxError>>;
}

#[derive(Debug, Clone)]
pub struct DirectTransportFactory {
    timeout: Duration,
}

impl DirectTransportFactory {
    pub fn new(timeout: Duration) -> Self {
        Self { timeout }
    }
}

impl TransportFactory for DirectTransportFactory {
    fn connect<'a>(
        &'a self,
        server: &'a ServerEntry,
    ) -> BoxFuture<'a, Result<Box<dyn McpSession>, McpaxError>> {
        Box::pin(async move {
            match &server.transport {
                TransportConfig::Stdio {
                    command,
                    args,
                    env,
                    cwd,
                } => {
                    let sess = StdioSession::connect(
                        &server.name,
                        command,
                        args,
                        env,
                        cwd.as_deref(),
                        self.timeout,
                    )
                    .await?;
                    Ok(Box::new(sess) as Box<dyn McpSession>)
                }
                TransportConfig::Http { url, headers } => {
                    let sess =
                        HttpSession::connect(&server.name, url, headers, self.timeout).await?;
                    Ok(Box::new(sess) as Box<dyn McpSession>)
                }
            }
        })
    }
}
