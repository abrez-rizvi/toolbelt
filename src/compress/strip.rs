use serde_json::{Map, Value};

pub fn strip_and_truncate(
    val: Value,
    max_text_chars: usize,
    max_string_chars: usize,
    full: bool,
) -> (Value, bool) {
    if full {
        return (val, false);
    }
    let mut changed = false;
    let limit = if val.is_string() {
        max_text_chars
    } else {
        max_string_chars
    };
    let out = transform(val, limit, &mut changed);
    (out, changed)
}

fn transform(val: Value, max_chars: usize, changed: &mut bool) -> Value {
    match val {
        Value::String(s) => {
            let count = s.chars().count();
            if count > max_chars {
                *changed = true;
                let head: String = s.chars().take(max_chars).collect();
                let rem = count - max_chars;
                Value::String(format!("{head}...[+{rem} chars]"))
            } else {
                Value::String(s)
            }
        }
        Value::Array(items) => {
            let mut next = Vec::with_capacity(items.len());
            for item in items {
                let cleaned = transform(item, max_chars, changed);
                if is_empty_value(&cleaned) {
                    *changed = true;
                } else {
                    next.push(cleaned);
                }
            }
            Value::Array(next)
        }
        Value::Object(map) => {
            let mut next = Map::new();
            for (k, v) in map {
                let cleaned = transform(v, max_chars, changed);
                if is_empty_value(&cleaned) {
                    *changed = true;
                } else {
                    next.insert(k, cleaned);
                }
            }
            Value::Object(next)
        }
        other => other,
    }
}

fn is_empty_value(val: &Value) -> bool {
    match val {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    }
}
