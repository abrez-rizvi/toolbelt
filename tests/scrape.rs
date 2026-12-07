use mcpax::model::TransportConfig;
use mcpax::scrape::parsers::strip_jsonc;
use mcpax::scrape::{scrape_sources, ConfigFormat, ConfigSourceSpec};
use std::fs;
use tempfile::TempDir;

#[test]
fn jsonc_stripper_preserves_urls_inside_strings() {
    let raw = r#"{
      // top comment
      "servers": {
        "remote": {
          "type": "http",
          "url": "https://mcp.example.com/v1/*keep*/", // inline comment
        }, /* trailing comma above */
      },
    }"#;
    let stripped = strip_jsonc(raw);
    let parsed: serde_json::Value = serde_json::from_str(&stripped).unwrap();
    assert_eq!(
        parsed["servers"]["remote"]["url"],
        "https://mcp.example.com/v1/*keep*/"
    );
}

#[test]
fn scrapes_deduplicates_across_ides_and_leaves_sources_untouched() {
    let dir = TempDir::new().unwrap();

    let cursor_path = dir.path().join("cursor_mcp.json");
    let cursor_bytes = br#"{
  "mcpServers": {
    "github": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-github"],
      "env": { "GITHUB_TOKEN": "ghp_123" }
    }
  }
}"#;
    fs::write(&cursor_path, cursor_bytes).unwrap();

    let claude_path = dir.path().join("claude.json");
    let claude_bytes = br#"{
  "mcpServers": {
    "github_clone": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-github"],
      "env": { "GITHUB_TOKEN": "ghp_123" }
    },
    "postgres": {
      "command": "uvx",
      "args": ["mcp-server-postgres", "postgres://localhost/db"]
    }
  }
}"#;
    fs::write(&claude_path, claude_bytes).unwrap();

    let vscode_path = dir.path().join("vscode_mcp.json");
    let vscode_bytes = br#"{
  // VS Code config
  "servers": {
    "cloudflare": {
      "type": "http",
      "url": "https://mcp.cloudflare.com/mcp",
      "headers": { "Authorization": "Bearer abc" },
    },
  }
}"#;
    fs::write(&vscode_path, vscode_bytes).unwrap();

    let codex_path = dir.path().join("config.toml");
    let codex_bytes = br#"
[mcp_servers.memory]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-memory"]
"#;
    fs::write(&codex_path, codex_bytes).unwrap();

    let agy_path = dir.path().join("agy_mcp_config.json");
    let agy_bytes = br#"{
  "mcpServers": {
    "windsurf_local": { "command": "node", "args": ["srv.js"] }
  }
}"#;
    fs::write(&agy_path, agy_bytes).unwrap();

    let sources = vec![
        ConfigSourceSpec {
            ide: "cursor".to_string(),
            path: cursor_path.clone(),
            format: ConfigFormat::McpServersJson,
        },
        ConfigSourceSpec {
            ide: "claude-code".to_string(),
            path: claude_path.clone(),
            format: ConfigFormat::McpServersJson,
        },
        ConfigSourceSpec {
            ide: "vscode".to_string(),
            path: vscode_path.clone(),
            format: ConfigFormat::VsCodeServersJsonc,
        },
        ConfigSourceSpec {
            ide: "codex".to_string(),
            path: codex_path.clone(),
            format: ConfigFormat::CodexToml,
        },
        ConfigSourceSpec {
            ide: "antigravity".to_string(),
            path: agy_path.clone(),
            format: ConfigFormat::McpServersJson,
        },
    ];

    let outcome = scrape_sources(&sources);
    assert_eq!(outcome.scanned_files, 5);
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);

    // github and github_clone share identical command+args -> deduplicated to 1 entry
    assert_eq!(outcome.registry.servers.len(), 5);
    let gh = &outcome.registry.servers["github"];
    assert_eq!(gh.sources, vec!["claude-code", "cursor"]);

    match &outcome.registry.servers["cloudflare"].transport {
        TransportConfig::Http { url, headers } => {
            assert_eq!(url, "https://mcp.cloudflare.com/mcp");
            assert_eq!(headers.get("Authorization").unwrap(), "Bearer abc");
        }
        other => panic!("expected Http, got {other:?}"),
    }

    assert!(outcome.registry.servers.contains_key("memory"));
    assert!(outcome.registry.servers.contains_key("postgres"));
    assert!(outcome.registry.servers.contains_key("windsurf_local"));

    // Read-only guarantee: source files are byte-for-byte untouched
    assert_eq!(fs::read(&cursor_path).unwrap(), cursor_bytes);
    assert_eq!(fs::read(&claude_path).unwrap(), claude_bytes);
    assert_eq!(fs::read(&vscode_path).unwrap(), vscode_bytes);
    assert_eq!(fs::read(&codex_path).unwrap(), codex_bytes);
    assert_eq!(fs::read(&agy_path).unwrap(), agy_bytes);
}
