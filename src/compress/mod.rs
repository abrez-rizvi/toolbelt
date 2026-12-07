pub mod query;
pub mod strip;
pub mod toon;

use crate::error::McpaxError;
use crate::model::{AxiOutput, QueryOpts, RawToolResult};
use crate::store::StateStore;
use serde_json::Value;

#[derive(Debug, Clone, Copy)]
pub struct CompressConfig {
    pub toon_min_rows: usize,
    pub max_text_chars: usize,
    pub max_string_chars: usize,
    pub cache_min_bytes: usize,
}

impl Default for CompressConfig {
    fn default() -> Self {
        Self {
            toon_min_rows: 12,
            max_text_chars: 4000,
            max_string_chars: 240,
            cache_min_bytes: 1024,
        }
    }
}

pub fn compress_result(
    raw: &RawToolResult,
    query: &QueryOpts,
    cfg: &CompressConfig,
    store: &dyn StateStore,
    expand_subject: &str,
) -> Result<AxiOutput, McpaxError> {
    let unwrapped = unwrap_mcp_result(raw);
    compress_value_with_cache(&unwrapped, query, cfg, store, expand_subject, true)
}

pub fn compress_value_readonly(
    raw_val: &Value,
    query: &QueryOpts,
    cfg: &CompressConfig,
    store: &dyn StateStore,
    expand_subject: &str,
) -> Result<AxiOutput, McpaxError> {
    compress_value_with_cache(raw_val, query, cfg, store, expand_subject, false)
}

fn compress_value_with_cache(
    unwrapped: &Value,
    query: &QueryOpts,
    cfg: &CompressConfig,
    store: &dyn StateStore,
    _expand_subject: &str,
    allow_cache: bool,
) -> Result<AxiOutput, McpaxError> {
    let raw_bytes = serde_json::to_vec(unwrapped)?.len();
    let (queried, query_changed) = query::apply_query(unwrapped.clone(), query);
    let (cleaned, strip_changed) = strip::strip_and_truncate(
        queried,
        cfg.max_text_chars,
        cfg.max_string_chars,
        query.full,
    );

    let modified = query_changed || strip_changed;
    let cache_ref = if allow_cache && (raw_bytes > cfg.cache_min_bytes || modified) {
        Some(store.put_cache(unwrapped)?.id)
    } else {
        None
    };

    let is_text = cleaned.is_string();
    let body = serialize_adaptive(&cleaned, cfg);
    let out_bytes = body.len();

    let footer = cache_ref.as_ref().map(|id| {
        if is_text {
            if modified {
                format!(
                    "[compressed {} -> {} | ref {id} | next: mcpax expand {id} --grep <pat> --full]",
                    format_bytes(raw_bytes),
                    format_bytes(out_bytes)
                )
            } else {
                format!(
                    "[cached {} | ref {id} | next: mcpax expand {id} --grep <pat> --full]",
                    format_bytes(out_bytes)
                )
            }
        } else if raw_bytes != out_bytes {
            format!(
                "[compressed {} -> {} | ref {id} | next: mcpax expand {id} --select <cols> --full]",
                format_bytes(raw_bytes),
                format_bytes(out_bytes)
            )
        } else {
            format!(
                "[cached {} | ref {id} | next: mcpax expand {id} --full]",
                format_bytes(out_bytes)
            )
        }
    });

    Ok(AxiOutput {
        body,
        footer,
        cache_ref,
        raw_bytes,
        out_bytes,
    })
}

pub fn unwrap_mcp_result(raw: &RawToolResult) -> Value {
    if let Some(ref structured) = raw.structured_content {
        if !structured.is_null() {
            return structured.clone();
        }
    }

    let texts: Vec<&str> = raw
        .content
        .iter()
        .filter_map(|c| c.text.as_deref())
        .collect();

    if texts.is_empty() {
        return Value::Null;
    }
    if texts.len() == 1 {
        return parse_up_to_two_levels(texts[0]);
    }

    let parsed: Vec<Value> = texts.iter().map(|t| parse_up_to_two_levels(t)).collect();
    if parsed.iter().all(|v| v.is_string()) {
        let joined: Vec<&str> = parsed.iter().filter_map(|v| v.as_str()).collect();
        Value::String(joined.join("\n"))
    } else {
        Value::Array(parsed)
    }
}

fn parse_up_to_two_levels(input: &str) -> Value {
    let trimmed = input.trim();
    match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::String(inner)) => serde_json::from_str::<Value>(inner.trim())
            .unwrap_or(Value::String(inner)),
        Ok(val) => val,
        Err(_) => Value::String(input.to_string()),
    }
}

fn serialize_adaptive(val: &Value, cfg: &CompressConfig) -> String {
    if is_effectively_empty(val) {
        return "0 results".to_string();
    }
    if let Some(toon) = toon::try_serialize_toon(val, cfg.toon_min_rows) {
        return toon;
    }
    match val {
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".to_string()),
    }
}

fn is_effectively_empty(val: &Value) -> bool {
    match val {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => {
            m.is_empty()
                || (m.len() == 1
                    && m.values()
                        .next()
                        .and_then(|v| v.as_array())
                        .map(|a| a.is_empty())
                        .unwrap_or(false))
        }
        Value::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

pub fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
