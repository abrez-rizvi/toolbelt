use serde_json::Value;

pub fn try_serialize_toon(val: &Value, min_rows: usize) -> Option<String> {
    let (label, rows) = match val {
        Value::Array(rows) => ("items", rows.as_slice()),
        Value::Object(map) if map.len() == 1 => {
            let (k, v) = map.iter().next()?;
            let arr = v.as_array()?;
            (k.as_str(), arr.as_slice())
        }
        _ => return None,
    };

    if rows.len() < min_rows {
        return None;
    }

    let first_obj = rows.first()?.as_object()?;
    if first_obj.is_empty() {
        return None;
    }
    let cols: Vec<&str> = first_obj.keys().map(String::as_str).collect();

    for row in rows {
        let obj = row.as_object()?;
        if obj.len() != cols.len() {
            return None;
        }
        for col in &cols {
            let cell = obj.get(*col)?;
            if !is_scalar(cell) {
                return None;
            }
        }
    }

    let mut out = format!("{label}[{}]{{{}}}:\n", rows.len(), cols.join(","));
    for (idx, row) in rows.iter().enumerate() {
        let obj = row.as_object()?;
        for (c_idx, col) in cols.iter().enumerate() {
            if c_idx > 0 {
                out.push(',');
            }
            let cell = obj.get(*col)?;
            push_csv_cell(&mut out, cell);
        }
        if idx + 1 < rows.len() {
            out.push('\n');
        }
    }
    Some(out)
}

fn is_scalar(val: &Value) -> bool {
    matches!(
        val,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)
    )
}

fn push_csv_cell(out: &mut String, val: &Value) {
    match val {
        Value::Null => {}
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            let needs_quotes = s.is_empty()
                || s.contains(',')
                || s.contains('"')
                || s.contains('\n')
                || s.contains('\r')
                || s.starts_with(char::is_whitespace)
                || s.ends_with(char::is_whitespace);
            if needs_quotes {
                out.push('"');
                for ch in s.chars() {
                    if ch == '"' {
                        out.push_str("\"\"");
                    } else {
                        out.push(ch);
                    }
                }
                out.push('"');
            } else {
                out.push_str(s);
            }
        }
        _ => {}
    }
}
