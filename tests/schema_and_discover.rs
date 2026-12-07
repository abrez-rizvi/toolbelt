use mcpax::cli::args::resolve_tool_args;
use mcpax::commands::discover::{run_dashboard, run_schema, run_search};
use mcpax::model::{ServerEntry, ServerRegistry, ToolDef, TransportConfig};
use mcpax::schema::render::render_ts_signature;
use mcpax::schema::validate::validate_args;
use mcpax::store::{FsStore, StateStore};
use serde_json::json;
use std::collections::BTreeMap;
use tempfile::TempDir;

fn sample_tool() -> ToolDef {
    ToolDef {
        server: "github".to_string(),
        name: "list_issues".to_string(),
        description: "List issues in a repository".to_string(),
        input_schema: json!({
            "type": "object",
            "required": ["owner", "repo"],
            "properties": {
                "owner": { "type": "string" },
                "repo": { "type": "string" },
                "state": { "type": "string", "enum": ["open", "closed", "all"] },
                "per_page": { "type": "integer" },
                "labels": { "type": "array", "items": { "type": "string" } },
                "filters": { "type": "object", "properties": { "since": { "type": "string" } } }
            }
        }),
        read_only_hint: Some(true),
        destructive_hint: None,
    }
}

#[test]
fn ts_signature_renders_compact_and_accurate() {
    let sig = render_ts_signature(&sample_tool());
    assert!(sig.contains("// github.list_issues — List issues in a repository"));
    assert!(sig.contains("owner: string;"));
    assert!(sig.contains("repo: string;"));
    assert!(sig.contains("state?: \"open\" | \"closed\" | \"all\";"));
    assert!(sig.contains("per_page?: number;"));
    assert!(sig.contains("labels?: string[];"));
    assert!(sig.contains("filters?: { since?: string };"));
    assert!(sig.contains("next: mcpax call github.list_issues owner=... repo=..."));
}

#[test]
fn preflight_validator_catches_missing_type_and_enum_errors() {
    let tool = sample_tool();

    // Missing required arg 'repo'
    let err = validate_args(&tool, &json!({ "owner": "acme" })).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.format_axi().contains("next: mcpax schema github.list_issues"));

    // Wrong primitive type
    let err_type = validate_args(&tool, &json!({ "owner": "acme", "repo": "api", "per_page": "ten" })).unwrap_err();
    assert_eq!(err_type.exit_code(), 2);

    // Invalid enum value
    let err_enum = validate_args(&tool, &json!({ "owner": "acme", "repo": "api", "state": "invalid" })).unwrap_err();
    assert_eq!(err_enum.exit_code(), 2);

    // Valid args pass
    validate_args(&tool, &json!({ "owner": "acme", "repo": "api", "state": "open", "per_page": 25 })).unwrap();
}

#[test]
fn schema_guided_kv_parser_respects_string_vs_integer_types() {
    let schema = json!({
        "type": "object",
        "properties": {
            "id": { "type": "string" },
            "count": { "type": "integer" },
            "dry_run": { "type": "boolean" }
        }
    });
    let parsed = resolve_tool_args(
        &["id=42".to_string(), "count=42".to_string(), "dry_run=true".to_string()],
        None,
        None,
        Some(&schema),
    )
    .unwrap();

    assert_eq!(parsed["id"], json!("42"));
    assert_eq!(parsed["count"], json!(42));
    assert_eq!(parsed["dry_run"], json!(true));
}

#[test]
fn search_ranking_and_dashboard_render() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());

    let mut reg = ServerRegistry::default();
    reg.servers.insert(
        "github".to_string(),
        ServerEntry {
            name: "github".to_string(),
            transport: TransportConfig::Stdio {
                command: "npx".to_string(),
                args: vec![],
                env: BTreeMap::new(),
                cwd: None,
            },
            sources: vec!["cursor".to_string()],
            def_hash: "1111222233334444".to_string(),
        },
    );
    store.save_registry(&reg).unwrap();

    let t1 = sample_tool();
    let t2 = ToolDef {
        server: "github".to_string(),
        name: "issues".to_string(),
        description: "General helper".to_string(),
        input_schema: json!({"type": "object", "properties": {}}),
        read_only_hint: None,
        destructive_hint: None,
    };
    let t3 = ToolDef {
        server: "github".to_string(),
        name: "create_pr".to_string(),
        description: "Link issues to a pull request".to_string(),
        input_schema: json!({"type": "object", "properties": {}}),
        read_only_hint: None,
        destructive_hint: None,
    };
    store.save_schemas("github", &[t3, t1, t2]).unwrap();

    let dash = run_dashboard(&store).unwrap();
    assert!(dash.contains("github"));
    assert!(dash.contains("3 tools"));
    assert!(dash.contains("next: mcpax search <query>"));

    let found = run_search(&store, "issues", None, 10).unwrap();
    assert!(found.starts_with("matches[3]:"));
    // Exact name match 'github.issues' ranks before 'github.list_issues' and 'github.create_pr'
    let idx_exact = found.find("github.issues").unwrap();
    let idx_sub = found.find("github.list_issues").unwrap();
    let idx_desc = found.find("github.create_pr").unwrap();
    assert!(idx_exact < idx_sub && idx_sub < idx_desc);

    let miss = run_search(&store, "nonexistent_xyz", None, 10).unwrap();
    assert_eq!(miss, "0 matches");

    let sig = run_schema(&store, "github.list_issues").unwrap();
    assert!(sig.contains("owner: string;"));
}
