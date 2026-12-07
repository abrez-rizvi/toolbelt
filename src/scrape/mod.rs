pub mod parsers;

use crate::model::{fnv1a64_hex, ServerEntry, ServerRegistry, TransportConfig};
pub use parsers::ConfigFormat;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct ConfigSourceSpec {
    pub ide: String,
    pub path: PathBuf,
    pub format: ConfigFormat,
}

#[derive(Debug, Default)]
pub struct ScrapeOutcome {
    pub registry: ServerRegistry,
    pub scanned_files: usize,
    pub warnings: Vec<String>,
}

pub fn compute_def_hash(transport: &TransportConfig) -> String {
    let mut canonical = String::new();
    match transport {
        TransportConfig::Stdio { command, args, .. } => {
            canonical.push_str("stdio\0");
            canonical.push_str(command);
            for arg in args {
                canonical.push('\0');
                canonical.push_str(arg);
            }
        }
        TransportConfig::Http { url, .. } => {
            canonical.push_str("http\0");
            canonical.push_str(url);
        }
    }
    fnv1a64_hex(canonical.as_bytes())
}

pub fn default_ide_sources() -> Vec<ConfigSourceSpec> {
    let mut sources = Vec::new();
    if let Some(home) = dirs::home_dir() {
        sources.extend([
            ConfigSourceSpec {
                ide: "cursor".into(),
                path: home.join(".cursor/mcp.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "claude-code".into(),
                path: home.join(".claude.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "claude-code".into(),
                path: home.join(".claude/mcp.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "claude-code".into(),
                path: home.join(".claude/settings.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "windsurf".into(),
                path: home.join(".codeium/windsurf/mcp_config.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "windsurf".into(),
                path: home.join(".codeium/windsurf-next/mcp_config.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "antigravity".into(),
                path: home.join(".gemini/antigravity/mcp_config.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "antigravity".into(),
                path: home.join(".gemini/antigravity-cli/mcp_config.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "codex".into(),
                path: home.join(".codex/config.toml"),
                format: ConfigFormat::CodexToml,
            },
        ]);
    }

    if let Some(cfg) = dirs::config_dir() {
        sources.extend([
            ConfigSourceSpec {
                ide: "cursor".into(),
                path: cfg.join("Cursor/User/mcp.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "claude-desktop".into(),
                path: cfg.join("Claude/claude_desktop_config.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "vscode".into(),
                path: cfg.join("Code/User/mcp.json"),
                format: ConfigFormat::VsCodeServersJsonc,
            },
        ]);
    }

    if let Ok(cwd) = std::env::current_dir() {
        sources.extend([
            ConfigSourceSpec {
                ide: "cursor".into(),
                path: cwd.join(".cursor/mcp.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "claude-code".into(),
                path: cwd.join(".claude/mcp.json"),
                format: ConfigFormat::McpServersJson,
            },
            ConfigSourceSpec {
                ide: "vscode".into(),
                path: cwd.join(".vscode/mcp.json"),
                format: ConfigFormat::VsCodeServersJsonc,
            },
            ConfigSourceSpec {
                ide: "codex".into(),
                path: cwd.join(".codex/config.toml"),
                format: ConfigFormat::CodexToml,
            },
        ]);
    }

    sources
}

pub fn scrape_sources(sources: &[ConfigSourceSpec]) -> ScrapeOutcome {
    let mut outcome = ScrapeOutcome::default();
    let mut hash_to_name: HashMap<String, String> = HashMap::new();

    for spec in sources {
        if !spec.path.exists() {
            continue;
        }
        outcome.scanned_files += 1;
        let raw = match fs::read_to_string(&spec.path) {
            Ok(s) => s,
            Err(e) => {
                outcome
                    .warnings
                    .push(format!("skip {}: {e}", spec.path.display()));
                continue;
            }
        };
        let parsed = match parsers::parse_config_file(&raw, spec.format) {
            Ok(list) => list,
            Err(e) => {
                outcome
                    .warnings
                    .push(format!("skip {}: {e}", spec.path.display()));
                continue;
            }
        };

        for item in parsed {
            let def_hash = compute_def_hash(&item.transport);
            if let Some(existing_name) = hash_to_name.get(&def_hash) {
                if let Some(entry) = outcome.registry.servers.get_mut(existing_name) {
                    if !entry.sources.contains(&spec.ide) {
                        entry.sources.push(spec.ide.clone());
                        entry.sources.sort();
                    }
                    merge_missing_secrets(&mut entry.transport, &item.transport);
                }
                continue;
            }

            let mut final_name = sanitize_server_name(&item.name);
            if outcome.registry.servers.contains_key(&final_name) {
                final_name = format!("{final_name}_{}", spec.ide);
            }
            let mut idx = 2usize;
            while outcome.registry.servers.contains_key(&final_name) {
                final_name = format!("{}_{}_{idx}", sanitize_server_name(&item.name), spec.ide);
                idx += 1;
            }

            hash_to_name.insert(def_hash.clone(), final_name.clone());
            outcome.registry.servers.insert(
                final_name.clone(),
                ServerEntry {
                    name: final_name,
                    transport: item.transport,
                    sources: vec![spec.ide.clone()],
                    def_hash,
                },
            );
        }
    }

    outcome
}

fn sanitize_server_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "server".to_string()
    } else {
        cleaned
    }
}

fn merge_missing_secrets(dst: &mut TransportConfig, src: &TransportConfig) {
    match (dst, src) {
        (
            TransportConfig::Stdio { env: dst_env, .. },
            TransportConfig::Stdio { env: src_env, .. },
        ) => {
            for (k, v) in src_env {
                dst_env.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        (
            TransportConfig::Http { headers: dst_h, .. },
            TransportConfig::Http { headers: src_h, .. },
        ) => {
            for (k, v) in src_h {
                dst_h.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        _ => {}
    }
}
