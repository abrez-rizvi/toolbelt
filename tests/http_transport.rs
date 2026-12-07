use mcpax::model::{ServerEntry, TransportConfig};
use mcpax::transport::{DirectTransportFactory, TransportFactory};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_mock_http_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let Ok(n) = sock.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                let lower = req.to_ascii_lowercase();

                // Verify auth header is preserved across redirects
                if !lower.contains("authorization: bearer secret_http_tok") {
                    let resp = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                    return;
                }

                if path == "/old" {
                    let resp = format!(
                        "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{addr}/mcp\r\nContent-Length: 0\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    return;
                }

                let body = req.split("\r\n\r\n").nth(1).unwrap_or("");
                let parsed: Value = serde_json::from_str(body).unwrap_or(json!({}));
                let method = parsed.get("method").and_then(|v| v.as_str()).unwrap_or("");
                let id = parsed.get("id").cloned().unwrap_or(json!(null));

                if method == "initialize" {
                    let out = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": "2024-11-05",
                            "capabilities": {},
                            "serverInfo": { "name": "mock-http", "version": "0.1" }
                        }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: sess-42\r\nContent-Length: {}\r\n\r\n{out}",
                        out.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else if method == "notifications/initialized" {
                    assert!(lower.contains("mcp-session-id: sess-42"));
                    let resp = "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else if method == "tools/list" {
                    assert!(lower.contains("mcp-session-id: sess-42"));
                    let payload = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "tools": [{
                                "name": "ping",
                                "description": "Ping over SSE",
                                "inputSchema": { "type": "object", "properties": {} }
                            }]
                        }
                    })
                    .to_string();
                    let sse = format!("event: message\ndata: {payload}\n\n");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{sse}",
                        sse.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else if method == "tools/call" {
                    assert!(lower.contains("mcp-session-id: sess-42"));
                    let out = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": "{\"pong\":true}" }]
                        }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{out}",
                        out.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
        }
    });

    format!("http://{addr}/old")
}

#[tokio::test]
async fn http_transport_handles_redirects_session_ids_json_and_sse() {
    let url = spawn_mock_http_server().await;
    let mut headers = BTreeMap::new();
    headers.insert(
        "Authorization".to_string(),
        "Bearer secret_http_tok".to_string(),
    );

    let entry = ServerEntry {
        name: "remote".to_string(),
        transport: TransportConfig::Http { url, headers },
        sources: vec!["test".to_string()],
        def_hash: "aaaa1111bbbb2222".to_string(),
    };

    let factory = DirectTransportFactory::new(Duration::from_secs(5));
    let mut session = factory.connect(&entry).await.unwrap();
    let tools = session.list_tools().await.unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "ping");

    let res = session.call_tool("ping", json!({})).await.unwrap();
    assert_eq!(res.content[0].text.as_deref(), Some("{\"pong\":true}"));
    session.close().await.unwrap();
}
