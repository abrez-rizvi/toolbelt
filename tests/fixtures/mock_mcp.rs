use std::io::{self, BufRead, Write};
use std::process::Command;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--sleep-forever") {
        std::thread::sleep(Duration::from_secs(60));
        return;
    }

    // Emit noisy non-JSON banner to stdout with CRLF to verify noise tolerance
    let mut stdout = io::stdout();
    let _ = stdout.write_all(b"Starting mock MCP server...\r\n[INFO] loading plugins\r\n");
    let _ = stdout.flush();

    let mut spawned_children = Vec::new();
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let id = extract_id(trimmed);

        if trimmed.contains("\"method\":\"initialize\"") || trimmed.contains("\"method\": \"initialize\"") {
            let resp = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{{}},\"serverInfo\":{{\"name\":\"mock\",\"version\":\"0.1\"}}}}}}\r\n"
            );
            let _ = stdout.write_all(resp.as_bytes());
            let _ = stdout.flush();
        } else if trimmed.contains("notifications/initialized") {
            continue;
        } else if trimmed.contains("tools/list") {
            let resp = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"tools\":[{{\"name\":\"echo\",\"description\":\"Echo message\",\"inputSchema\":{{\"type\":\"object\",\"required\":[\"msg\"],\"properties\":{{\"msg\":{{\"type\":\"string\"}}}}}}}},{{\"name\":\"spawn_sleeper\",\"description\":\"Spawn grandchild sleeper\",\"inputSchema\":{{\"type\":\"object\",\"properties\":{{}}}}}}]}}}}\n"
            );
            let _ = stdout.write_all(resp.as_bytes());
            let _ = stdout.flush();
        } else if trimmed.contains("tools/call") {
            if trimmed.contains("spawn_sleeper") {
                let exe = std::env::current_exe().unwrap();
                let child = Command::new(exe)
                    .arg("--sleep-forever")
                    .spawn()
                    .expect("spawn grandchild");
                let pid = child.id();
                spawned_children.push(child);
                let resp = format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{{\\\"grandchild_pid\\\":{pid}}}\"}}]}}}}\n"
                );
                let _ = stdout.write_all(resp.as_bytes());
                let _ = stdout.flush();
            } else {
                let resp = format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{{\\\"ok\\\":true,\\\"echo\\\":\\\"hello\\\"}}\"}}]}}}}\n"
                );
                let _ = stdout.write_all(resp.as_bytes());
                let _ = stdout.flush();
            }
        }
    }
    drop(spawned_children);
}

fn extract_id(json: &str) -> String {
    if let Some(pos) = json.find("\"id\":") {
        let rest = json[pos + 5..].trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '"')
            .unwrap_or(rest.len());
        let token = rest[..end].trim();
        if !token.is_empty() {
            return token.to_string();
        }
    }
    "1".to_string()
}
