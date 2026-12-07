use crate::error::McpaxError;
use crate::model::{ServerEntry, ServerRegistry};
use crate::scrape::{scrape_sources, ConfigSourceSpec};
use crate::store::StateStore;
use crate::transport::TransportFactory;
use std::sync::Arc;
use tokio::task::JoinSet;

pub async fn run_sync(
    store: Arc<dyn StateStore>,
    transport: Arc<dyn TransportFactory>,
    sources: &[ConfigSourceSpec],
    server_filter: Option<&str>,
) -> Result<String, McpaxError> {
    let outcome = scrape_sources(sources);
    let mut warnings = outcome.warnings;

    let registry: ServerRegistry = if outcome.registry.servers.is_empty() {
        let existing = store.load_registry()?;
        if existing.servers.is_empty() {
            store.save_registry(&outcome.registry)?;
            return Ok("synced 0/0 servers, 0 tools cached\nnext: add MCP servers in your IDE config and re-run mcpax sync".to_string());
        }
        existing
    } else {
        store.save_registry(&outcome.registry)?;
        outcome.registry
    };

    let targets: Vec<ServerEntry> = match server_filter {
        Some(name) => {
            let entry = registry.servers.get(name).cloned().ok_or_else(|| {
                McpaxError::validation(
                    format!("unknown server '{name}'"),
                    Some("mcpax".to_string()),
                )
            })?;
            vec![entry]
        }
        None => registry.servers.values().cloned().collect(),
    };

    let total = targets.len();
    let mut join_set = JoinSet::new();
    for entry in targets {
        let t = Arc::clone(&transport);
        join_set.spawn(async move {
            let name = entry.name.clone();
            let mut sess = match t.connect(&entry).await {
                Ok(s) => s,
                Err(e) => return (name, Err(e)),
            };
            let res = sess.list_tools().await;
            let _ = sess.close().await;
            (name, res)
        });
    }

    let mut ok_count = 0usize;
    let mut tool_count = 0usize;
    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok((name, Ok(tools))) => {
                ok_count += 1;
                tool_count += tools.len();
                store.save_schemas(&name, &tools)?;
            }
            Ok((name, Err(err))) => {
                let first_line = err.format_axi();
                let msg = first_line.lines().next().unwrap_or("sync failed");
                warnings.push(format!("warn[{name}]: {msg}"));
            }
            Err(join_err) => {
                warnings.push(format!("warn[task]: {join_err}"));
            }
        }
    }

    let mut lines = vec![format!(
        "synced {ok_count}/{total} servers, {tool_count} tools cached (scanned {} config files)",
        outcome.scanned_files
    )];
    lines.extend(warnings);
    lines.push("next: mcpax search <query> | mcpax".to_string());
    Ok(lines.join("\n"))
}
