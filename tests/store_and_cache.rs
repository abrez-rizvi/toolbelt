use std::collections::BTreeMap;
use mcpax::error::McpaxError;
use mcpax::model::{ServerEntry, ServerRegistry, TransportConfig};
use mcpax::store::{FsStore, StateStore};
use serde_json::json;
use tempfile::TempDir;

#[test]
fn registry_roundtrip_and_secret_redaction() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());

    let mut env = BTreeMap::new();
    env.insert("GITHUB_TOKEN".to_string(), "ghp_super_secret_12345".to_string());

    let mut headers = BTreeMap::new();
    headers.insert("Authorization".to_string(), "Bearer tok_secret_999".to_string());

    let stdio_entry = ServerEntry {
        name: "github".to_string(),
        transport: TransportConfig::Stdio {
            command: "npx".to_string(),
            args: vec!["-y".to_string(), "@mcp/github".to_string()],
            env,
            cwd: None,
        },
        sources: vec!["cursor".to_string()],
        def_hash: "0123456789abcdef".to_string(),
    };

    let http_entry = ServerEntry {
        name: "remote".to_string(),
        transport: TransportConfig::Http {
            url: "https://mcp.example.com/mcp".to_string(),
            headers,
        },
        sources: vec!["vscode".to_string()],
        def_hash: "fedcba9876543210".to_string(),
    };

    let debug_stdio = format!("{stdio_entry:?}");
    let debug_http = format!("{http_entry:?}");
    assert!(!debug_stdio.contains("ghp_super_secret_12345"));
    assert!(debug_stdio.contains("GITHUB_TOKEN"));
    assert!(!debug_http.contains("tok_secret_999"));
    assert!(debug_http.contains("Authorization"));

    let mut reg = ServerRegistry::default();
    reg.servers.insert("github".to_string(), stdio_entry);
    reg.servers.insert("remote".to_string(), http_entry);

    store.save_registry(&reg).unwrap();
    let loaded = store.load_registry().unwrap();
    assert_eq!(loaded, reg);
}

#[test]
fn cache_roundtrip_collision_eviction_and_miss() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());

    let first_payload = json!({ "idx": 0, "msg": "hello" });
    let rec0 = store.put_cache(&first_payload).unwrap();
    assert_eq!(rec0.id.len(), 4);
    assert!(rec0.id.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(store.get_cache(&format!("#{}", rec0.id)).unwrap(), first_payload);
    assert_eq!(store.get_cache(&rec0.id).unwrap(), first_payload);

    // Insert 50 more distinct payloads -> total 51 -> oldest (rec0) must be evicted
    let mut last_id = String::new();
    for i in 1..=50 {
        let rec = store.put_cache(&json!({ "idx": i })).unwrap();
        last_id = rec.id;
    }

    assert_eq!(store.cache_count().unwrap(), 50);
    assert!(store.get_cache(&last_id).is_ok());

    let miss = store.get_cache(&rec0.id).unwrap_err();
    match miss {
        McpaxError::CacheMiss { ref ref_id } => assert_eq!(ref_id, &rec0.id),
        other => panic!("expected CacheMiss, got {other:?}"),
    }
    assert_eq!(miss.exit_code(), 3);
    let formatted = miss.format_axi();
    assert!(formatted.starts_with("error[cache]:"));
    assert!(formatted.contains("\nnext:"));
}
