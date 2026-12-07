use crate::error::McpaxError;
use crate::model::TransportConfig;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    McpServersJson,
    VsCodeServersJsonc,
    CodexToml,
}

#[derive(Debug, Clone)]
pub struct ParsedServer {
    pub name: String,
    pub transport: TransportConfig,
}

pub fn parse_config_file(
    raw: &str,
    format: ConfigFormat,
) -> Result<Vec<ParsedServer>, McpaxError> {
    match format {
        ConfigFormat::McpServersJson => parse_json_servers(raw, &["mcpServers", "servers"]),
        ConfigFormat::VsCodeServersJsonc => {
            let cleaned = strip_jsonc(raw);
            parse_json_servers(&cleaned, &["servers", "mcpServers"])
        }
        ConfigFormat::CodexToml => parse_codex_toml(raw),
    }
}

pub fn strip_jsonc(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut no_comments = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            no_comments.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if ch == '"' {
            in_string = true;
            no_comments.push(ch);
            i += 1;
            continue;
        }

        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' {
                    no_comments.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }

        no_comments.push(ch);
        i += 1;
    }

    strip_trailing_commas(&no_comments)
}

fn strip_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escaped = false;

    for (i, &ch) in chars.iter().enumerate() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }

        if ch == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn parse_json_servers(raw: &str, root_keys: &[&str]) -> Result<Vec<ParsedServer>, McpaxError> {
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let val: Value = serde_json::from_str(raw)
        .map_err(|e| McpaxError::runtime(format!("invalid JSON MCP config: {e}"), None))?;

    let mut out = Vec::new();
    for key in root_keys {
        if let Some(map) = val.get(*key).and_then(|v| v.as_object()) {
            for (name, spec) in map {
                if let Some(transport) = parse_json_transport(spec) {
                    out.push(ParsedServer {
                        name: name.clone(),
                        transport,
                    });
                }
            }
            break;
        }
    }
    Ok(out)
}

fn parse_json_transport(spec: &Value) -> Option<TransportConfig> {
    let obj = spec.as_object()?;
    if obj.get("disabled").and_then(|v| v.as_bool()) == Some(true) {
        return None;
    }

    let url = obj
        .get("url")
        .or_else(|| obj.get("serverUrl"))
        .or_else(|| obj.get("httpUrl"))
        .and_then(|v| v.as_str());

    if let Some(url) = url {
        let headers = string_map(obj.get("headers"));
        return Some(TransportConfig::Http {
            url: url.to_string(),
            headers,
        });
    }

    let command = obj.get("command").and_then(|v| v.as_str())?;
    let args = obj
        .get("args")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let env = string_map(obj.get("env"));
    let cwd = obj.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from);

    Some(TransportConfig::Stdio {
        command: command.to_string(),
        args,
        env,
        cwd,
    })
}

fn string_map(val: Option<&Value>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Some(obj) = val.and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                map.insert(k.clone(), s.to_string());
            } else if !v.is_null() {
                map.insert(k.clone(), v.to_string());
            }
        }
    }
    map
}

fn parse_codex_toml(raw: &str) -> Result<Vec<ParsedServer>, McpaxError> {
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let val: toml::Value = raw
        .parse()
        .map_err(|e| McpaxError::runtime(format!("invalid TOML MCP config: {e}"), None))?;

    let mut out = Vec::new();
    let Some(table) = val.get("mcp_servers").and_then(|v| v.as_table()) else {
        return Ok(out);
    };

    for (name, spec) in table {
        let Some(tbl) = spec.as_table() else {
            continue;
        };
        if tbl.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        if let Some(url) = tbl.get("url").and_then(|v| v.as_str()) {
            let mut headers = toml_string_map(tbl.get("http_headers").or_else(|| tbl.get("headers")));
            if let Some(env_var) = tbl.get("bearer_token_env_var").and_then(|v| v.as_str()) {
                if let Ok(tok) = std::env::var(env_var) {
                    headers.insert("Authorization".to_string(), format!("Bearer {tok}"));
                }
            }
            out.push(ParsedServer {
                name: name.clone(),
                transport: TransportConfig::Http {
                    url: url.to_string(),
                    headers,
                },
            });
            continue;
        }
        if let Some(command) = tbl.get("command").and_then(|v| v.as_str()) {
            let args = tbl
                .get("args")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let env = toml_string_map(tbl.get("env"));
            let cwd = tbl.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from);
            out.push(ParsedServer {
                name: name.clone(),
                transport: TransportConfig::Stdio {
                    command: command.to_string(),
                    args,
                    env,
                    cwd,
                },
            });
        }
    }

    Ok(out)
}

fn toml_string_map(val: Option<&toml::Value>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Some(tbl) = val.and_then(|v| v.as_table()) {
        for (k, v) in tbl {
            if let Some(s) = v.as_str() {
                map.insert(k.clone(), s.to_string());
            }
        }
    }
    map
}
