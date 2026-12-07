use mcpax::commands::expand::run_expand;
use mcpax::compress::{compress_result, CompressConfig};
use mcpax::model::{ContentBlock, QueryOpts, RawToolResult, WhereClause, WhereOp};
use mcpax::store::FsStore;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tempfile::TempDir;

fn make_raw_text(text: &str) -> RawToolResult {
    RawToolResult {
        content: vec![ContentBlock {
            kind: "text".to_string(),
            text: Some(text.to_string()),
            extra: BTreeMap::new(),
        }],
        is_error: false,
        structured_content: None,
    }
}

fn uniform_rows(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| {
            json!({
                "id": i,
                "name": format!("svc-{i}"),
                "status": if i % 2 == 0 { "open" } else { "closed" }
            })
        })
        .collect()
}

#[test]
fn double_encoded_envelope_unwraps_and_uses_compact_json_below_12_rows() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());
    let inner = serde_json::to_string(&uniform_rows(11)).unwrap();
    let double_encoded = serde_json::to_string(&inner).unwrap();

    let out = compress_result(
        &make_raw_text(&double_encoded),
        &QueryOpts::default(),
        &CompressConfig::default(),
        &store,
        "github.list",
    )
    .unwrap();

    // 11 rows < 12 -> stripped compact JSON, not TOON
    assert!(out.body.starts_with('['));
    assert!(!out.body.contains("items[11]"));
    let parsed: Vec<Value> = serde_json::from_str(&out.body).unwrap();
    assert_eq!(parsed.len(), 11);
}

#[test]
fn twelve_or_more_uniform_flat_rows_emit_toon_with_rfc4180_quoting() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());

    let mut rows = uniform_rows(12);
    rows[0]["name"] = json!("auth, \"core\"\nv2");
    let raw_json = serde_json::to_string(&rows).unwrap();

    let out = compress_result(
        &make_raw_text(&raw_json),
        &QueryOpts::default(),
        &CompressConfig::default(),
        &store,
        "svc.list",
    )
    .unwrap();

    assert!(
        out.body.starts_with("items[12]{id,name,status}:"),
        "unexpected TOON header:\n{}",
        out.body
    );
    assert!(
        out.body.contains("0,\"auth, \"\"core\"\"\nv2\",open"),
        "missing RFC 4180 escaped row:\n{}",
        out.body
    );
}

#[test]
fn twenty_nested_or_jagged_rows_fallback_to_compact_json() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());

    // Nested object inside array -> must NOT emit TOON
    let nested: Vec<Value> = (0..20)
        .map(|i| json!({ "id": i, "meta": { "region": "us" } }))
        .collect();
    let out_nested = compress_result(
        &make_raw_text(&serde_json::to_string(&nested).unwrap()),
        &QueryOpts::default(),
        &CompressConfig::default(),
        &store,
        "svc.nested",
    )
    .unwrap();
    assert!(out_nested.body.starts_with('['));

    // Jagged keys across rows -> must NOT emit TOON
    let mut jagged = uniform_rows(20);
    jagged[5]["extra_only_here"] = json!("yes");
    let out_jagged = compress_result(
        &make_raw_text(&serde_json::to_string(&jagged).unwrap()),
        &QueryOpts::default(),
        &CompressConfig::default(),
        &store,
        "svc.jagged",
    )
    .unwrap();
    assert!(out_jagged.body.starts_with('['));
}

#[test]
fn query_strip_truncate_and_offline_expand_work_together() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());
    let long_body = "é".repeat(260); // UTF-8 multibyte > 240 chars

    let payload = json!([
        {
            "number": 101,
            "state": "open",
            "title": "Auth bug",
            "empty": "",
            "null_field": null,
            "user": { "login": "alice", "url": "https://example.com/a" },
            "body": long_body
        },
        {
            "number": 102,
            "state": "closed",
            "title": "Minor typo",
            "user": { "login": "bob" },
            "body": "fixed"
        }
    ]);

    let query = QueryOpts {
        where_clauses: vec![WhereClause {
            field: "state".to_string(),
            op: WhereOp::Eq,
            value: "open".to_string(),
        }],
        select: vec![
            "number".to_string(),
            "user.login".to_string(),
            "body".to_string(),
        ],
        limit: Some(5),
        grep: Some("Auth".to_string()),
        full: false,
    };

    let out = compress_result(
        &make_raw_text(&payload.to_string()),
        &query,
        &CompressConfig::default(),
        &store,
        "github.list_issues",
    )
    .unwrap();

    // Verify truncation, null/empty stripping, dot-path projection, and cache ref
    assert!(out.body.contains("...[+20 chars]"));
    assert!(!out.body.contains("null_field"));
    assert!(!out.body.contains("102"));
    assert!(out.body.contains("\"alice\""));
    let ref_id = out.cache_ref.as_ref().expect("expected cache ref");
    let rendered = out.render();
    assert!(rendered.contains(&format!("ref {ref_id}")));
    assert!(rendered.contains(&format!("next: mcpax expand {ref_id}")));
    assert!(!rendered.contains(&format!("#{ref_id}")));

    // Offline expand with --full recovers complete untruncated field
    let expanded = run_expand(
        &store,
        ref_id,
        &QueryOpts {
            where_clauses: vec![WhereClause {
                field: "number".to_string(),
                op: WhereOp::Eq,
                value: "101".to_string(),
            }],
            select: vec!["number".to_string(), "body".to_string()],
            limit: None,
            grep: None,
            full: true,
        },
        &CompressConfig::default(),
    )
    .unwrap();
    assert!(expanded.body.contains(&long_body));

    // No matches yields definitive empty state
    let empty = compress_result(
        &make_raw_text(&payload.to_string()),
        &QueryOpts {
            where_clauses: vec![WhereClause {
                field: "state".to_string(),
                op: WhereOp::Eq,
                value: "archived".to_string(),
            }],
            ..Default::default()
        },
        &CompressConfig::default(),
        &store,
        "github.list_issues",
    )
    .unwrap();
    assert_eq!(empty.body, "0 results");
}

#[test]
fn plain_text_uses_4000_char_cap_and_shell_safe_footer() {
    let dir = TempDir::new().unwrap();
    let store = FsStore::new(dir.path().to_path_buf());

    // 1,500 chars of plain text (<= 4,000): returned untruncated in a single call
    let medium_text = "x".repeat(1500);
    let medium_out = compress_result(
        &make_raw_text(&medium_text),
        &QueryOpts::default(),
        &CompressConfig::default(),
        &store,
        "fs.read_file",
    )
    .unwrap();
    assert_eq!(medium_out.body, medium_text);
    assert!(!medium_out.body.contains("...[+"));
    if let Some(ref footer) = medium_out.footer {
        assert!(!footer.contains('#'), "unexpected '#' in footer: {footer}");
    }

    // 4,200 chars of plain text (> 4,000): truncated at 4,000 chars + recoverable via expand
    let huge_text = "y".repeat(4200);
    let huge_out = compress_result(
        &make_raw_text(&huge_text),
        &QueryOpts::default(),
        &CompressConfig::default(),
        &store,
        "fs.read_file",
    )
    .unwrap();
    assert!(huge_out.body.contains("...[+200 chars]"), "{}", huge_out.body);
    let ref_id = huge_out.cache_ref.as_ref().expect("expected cache ref");
    let rendered = huge_out.render();
    assert!(rendered.contains(&format!("next: mcpax expand {ref_id} --grep")));
    assert!(!rendered.contains(&format!("#{ref_id}")));

    let expanded = run_expand(
        &store,
        ref_id,
        &QueryOpts {
            full: true,
            ..Default::default()
        },
        &CompressConfig::default(),
    )
    .unwrap();
    assert_eq!(expanded.body, huge_text);
}
