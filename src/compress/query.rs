// shortcut: --where supports =, !=, ~ only, upgrade: numeric <, > comparisons if needed
use crate::error::McpaxError;
use crate::model::{QueryOpts, WhereClause, WhereOp};
use serde_json::{Map, Value};

pub fn parse_where_clause(raw: &str) -> Result<WhereClause, McpaxError> {
    if let Some((f, v)) = raw.split_once("!=") {
        return make_clause(f, WhereOp::Ne, v, raw);
    }
    if let Some((f, v)) = raw.split_once('~') {
        return make_clause(f, WhereOp::Contains, v, raw);
    }
    if let Some((f, v)) = raw.split_once('=') {
        return make_clause(f, WhereOp::Eq, v, raw);
    }
    Err(McpaxError::validation(
        format!("invalid --where clause '{raw}' (expected field=val, field!=val, or field~val)"),
        Some("mcpax --help".to_string()),
    ))
}

fn make_clause(field: &str, op: WhereOp, val: &str, raw: &str) -> Result<WhereClause, McpaxError> {
    let field = field.trim();
    if field.is_empty() {
        return Err(McpaxError::validation(
            format!("empty field in --where clause '{raw}'"),
            None,
        ));
    }
    Ok(WhereClause {
        field: field.to_string(),
        op,
        value: val.trim().to_string(),
    })
}

pub fn apply_query(val: Value, query: &QueryOpts) -> (Value, bool) {
    let has_ops = !query.where_clauses.is_empty()
        || !query.select.is_empty()
        || query.limit.is_some()
        || query.grep.is_some();
    if !has_ops {
        return (val, false);
    }

    match val {
        Value::Array(items) => (filter_and_project_array(items, query), true),
        Value::Object(mut map) if map.len() == 1 => {
            let key = map.keys().next().cloned().unwrap_or_default();
            if let Some(Value::Array(items)) = map.get(&key).cloned() {
                let filtered = filter_and_project_array(items, query);
                map.insert(key, filtered);
                return (Value::Object(map), true);
            }
            (filter_single_object(Value::Object(map), query), true)
        }
        Value::Object(_) => (filter_single_object(val, query), true),
        Value::String(text) => (filter_text(text, query), true),
        other => (other, false),
    }
}

fn filter_and_project_array(items: Vec<Value>, query: &QueryOpts) -> Value {
    let grep_lower = query.grep.as_ref().map(|g| g.to_ascii_lowercase());
    let mut out = Vec::new();
    for item in items {
        if !matches_where(&item, &query.where_clauses) {
            continue;
        }
        if let Some(ref pat) = grep_lower {
            let serialized = item.to_string().to_ascii_lowercase();
            if !serialized.contains(pat) {
                continue;
            }
        }
        let projected = if query.select.is_empty() {
            item
        } else {
            project_object(&item, &query.select)
        };
        out.push(projected);
        if let Some(limit) = query.limit {
            if out.len() >= limit {
                break;
            }
        }
    }
    Value::Array(out)
}

fn filter_single_object(obj: Value, query: &QueryOpts) -> Value {
    if !matches_where(&obj, &query.where_clauses) {
        return Value::Array(Vec::new());
    }
    if let Some(ref pat) = query.grep {
        if !obj
            .to_string()
            .to_ascii_lowercase()
            .contains(&pat.to_ascii_lowercase())
        {
            return Value::Array(Vec::new());
        }
    }
    if query.select.is_empty() {
        obj
    } else {
        project_object(&obj, &query.select)
    }
}

fn filter_text(text: String, query: &QueryOpts) -> Value {
    let grep_lower = query.grep.as_ref().map(|g| g.to_ascii_lowercase());
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| match &grep_lower {
            Some(pat) => line.to_ascii_lowercase().contains(pat),
            None => true,
        })
        .collect();
    if let Some(limit) = query.limit {
        lines.truncate(limit);
    }
    Value::String(lines.join("\n"))
}

fn matches_where(item: &Value, clauses: &[WhereClause]) -> bool {
    clauses.iter().all(|c| {
        let Some(field_val) = extract_path(item, &c.field) else {
            return matches!(c.op, WhereOp::Ne);
        };
        let actual = scalar_to_string(field_val);
        match c.op {
            WhereOp::Eq => actual.eq_ignore_ascii_case(&c.value),
            WhereOp::Ne => !actual.eq_ignore_ascii_case(&c.value),
            WhereOp::Contains => actual
                .to_ascii_lowercase()
                .contains(&c.value.to_ascii_lowercase()),
        }
    })
}

fn project_object(item: &Value, select: &[String]) -> Value {
    if !item.is_object() {
        return item.clone();
    }
    let mut out = Map::new();
    for path in select {
        if let Some(val) = extract_path(item, path) {
            out.insert(path.clone(), val.clone());
        }
    }
    Value::Object(out)
}

fn extract_path<'a>(val: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = val;
    for part in path.split('.') {
        cur = cur.get(part)?;
    }
    Some(cur)
}

fn scalar_to_string(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}
