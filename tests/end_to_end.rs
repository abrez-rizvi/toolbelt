use mcpax::commands::App;
use mcpax::compress::CompressConfig;
use mcpax::error::McpaxError;
use mcpax::model::{ContentBlock, QueryOpts, RawToolResult, ServerEntry, ToolDef};
use mcpax::scrape::{ConfigFormat, ConfigSourceSpec};
use mcpax::store::{FsStore, StateStore};
use mcpax::transport::{BoxFuture, McpSession, TransportFactory};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct MockSession {
    server: String,
    tools: Vec<ToolDef>,
    fail_on_list: bool,
}

impl McpSession for MockSession {
    fn list_tools(&mut self) -> BoxFuture<'_, Result<Vec<ToolDef>, McpaxError>> {
        let fail = self.fail_on_list;
        let server = self.server.clone();
        let tools = self.tools.clone();
        Box::pin(async move {
            if fail {
                return Err(McpaxError::transport(format!("{server} down"), None));
            }
            Ok(tools)
        })
    }

    fn call_tool(
        &mut self,
        name: &str,
        args: Value,
    ) -> BoxFuture<'_, Result<RawToolResult, McpaxError>> {
        let server = self.server.clone();
        let tool = name.to_string();
        Box::pin(async move {
            let payload = json!({ "server": server, "tool": tool, "args": args }).to_string();
            Ok(RawToolResult {
                content: vec![ContentBlock {
                    kind: "text".to_string(),
                    text: Some(payload),
                    extra: BTreeMap::new(),
                }],
                is_error: false,
                structured_content: None,
            })
        })
    }

    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), McpaxError>> {
        Box::pin(async { Ok(()) })
    }
}

struct MockFactory {
    connect_counts: Mutex<HashMap<String, usize>>,
    total_connects: AtomicUsize,
    tools_by_server: HashMap<String, Vec<ToolDef>>,
    failing_servers: Vec<String>,
}

impl MockFactory {
    fn new(tools_by_server: HashMap<String, Vec<ToolDef>>, failing_servers: Vec<String>) -> Self {
        Self {
            connect_counts: Mutex::new(HashMap::new()),
            total_connects: AtomicUsize::new(0),
            tools_by_server,
            failing_servers,
        }
    }

    fn count_for(&self, server: &str) -> usize {
        self.connect_counts
            .lock()
            .unwrap()
            .get(server)
            .copied()
            .unwrap_or(0)
    }

    fn total(&self) -> usize {
        self.total_connects.load(Ordering::SeqCst)
    }
}

impl TransportFactory for MockFactory {
    fn connect<'a>(
        &'a self,
        server: &'a ServerEntry,
    ) -> BoxFuture<'a, Result<Box<dyn McpSession>, McpaxError>> {
        let name = server.name.clone();
        self.total_connects.fetch_add(1, Ordering::SeqCst);
        *self
            .connect_counts
            .lock()
            .unwrap()
            .entry(name.clone())
            .or_insert(0) += 1;

        let fail = self.failing_servers.contains(&name);
        let tools = self.tools_by_server.get(&name).cloned().unwrap_or_default();
        Box::pin(async move {
            Ok(Box::new(MockSession {
                server: name,
                tools,
                fail_on_list: fail,
            }) as Box<dyn McpSession>)
        })
    }
}

fn tool_def(server: &str, name: &str) -> ToolDef {
    ToolDef {
        server: server.to_string(),
        name: name.to_string(),
        description: format!("{name} on {server}"),
        input_schema: json!({
            "type": "object",
            "required": ["id"],
            "properties": { "id": { "type": "string" } }
        }),
        read_only_hint: Some(true),
        destructive_hint: None,
    }
}

#[tokio::test]
async fn sync_partial_failure_call_validation_and_batch_server_grouping() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(FsStore::new(dir.path().join("mcpax_home")));

    let cfg_path = dir.path().join("cursor_mcp.json");
    fs::write(
        &cfg_path,
        r#"{
          "mcpServers": {
            "alpha": { "command": "echo", "args": ["a"] },
            "beta":  { "command": "echo", "args": ["b"] },
            "broken": { "command": "echo", "args": ["c"] }
          }
        }"#,
    )
    .unwrap();

    let mut tools_map = HashMap::new();
    tools_map.insert("alpha".to_string(), vec![tool_def("alpha", "get_item")]);
    tools_map.insert("beta".to_string(), vec![tool_def("beta", "fetch")]);

    let factory = Arc::new(MockFactory::new(tools_map, vec!["broken".to_string()]));
    let app = App::new(store.clone(), factory.clone(), CompressConfig::default());

    let sources = vec![ConfigSourceSpec {
        ide: "cursor".to_string(),
        path: cfg_path,
        format: ConfigFormat::McpServersJson,
    }];

    // 1. sync succeeds partially even though 'broken' fails
    let sync_out = app.sync(&sources, None).await.unwrap();
    assert!(sync_out.contains("synced 2/3 servers"), "{sync_out}");
    assert!(sync_out.contains("broken"), "{sync_out}");
    assert_eq!(store.load_schemas("alpha").unwrap().len(), 1);
    assert_eq!(store.load_schemas("beta").unwrap().len(), 1);

    // 2. call pre-flight validation fails BEFORE connecting
    let before_connects = factory.total();
    let bad = app
        .call("alpha.get_item", &[], None, None, &QueryOpts::default())
        .await
        .unwrap_err();
    assert_eq!(bad.exit_code(), 2);
    assert_eq!(factory.total(), before_connects);

    // 3. valid call executes end-to-end and keeps string id="42"
    let ok = app
        .call(
            "alpha.get_item",
            &["id=42".to_string()],
            None,
            None,
            &QueryOpts::default(),
        )
        .await
        .unwrap();
    assert!(ok.body.contains("\"id\":\"42\""), "{}", ok.body);

    // 4. batch with 4 calls across 2 servers opens ONLY 1 session per server and preserves order
    let alpha_before = factory.count_for("alpha");
    let beta_before = factory.count_for("beta");
    let batch_input = serde_json::json!([
        { "tool": "alpha.get_item", "args": { "id": "1" } },
        { "tool": "beta.fetch",     "args": { "id": "2" } },
        { "tool": "alpha.get_item", "args": { "id": "3" } },
        { "tool": "beta.fetch",     "args": { "id": "4" } }
    ])
    .to_string();

    let batch_out = app
        .batch(Some(&batch_input), None, &QueryOpts::default())
        .await
        .unwrap();

    assert_eq!(factory.count_for("alpha") - alpha_before, 1);
    assert_eq!(factory.count_for("beta") - beta_before, 1);

    let p0 = batch_out.find("[0] alpha.get_item").unwrap();
    let p1 = batch_out.find("[1] beta.fetch").unwrap();
    let p2 = batch_out.find("[2] alpha.get_item").unwrap();
    let p3 = batch_out.find("[3] beta.fetch").unwrap();
    assert!(p0 < p1 && p1 < p2 && p2 < p3, "{batch_out}");
}
