use crate::error::McpaxError;
use crate::model::TransportConfig;
use crate::schema::render::render_ts_signature;
use crate::schema::ToolCatalog;
use crate::store::StateStore;

pub fn run_dashboard(store: &dyn StateStore) -> Result<String, McpaxError> {
    let reg = store.load_registry()?;
    if reg.servers.is_empty() {
        return Ok("0 servers configured\nnext: mcpax sync".to_string());
    }

    let cache_count = store.cache_count().unwrap_or(0);
    let mut lines = vec![format!(
        "servers[{}] (cache: {cache_count} refs):",
        reg.servers.len()
    )];
    let mut total_tools = 0usize;

    for entry in reg.servers.values() {
        let tools = store.load_schemas(&entry.name).unwrap_or_default();
        total_tools += tools.len();
        let kind = match &entry.transport {
            TransportConfig::Stdio { .. } => "stdio",
            TransportConfig::Http { .. } => "http",
        };
        let sources = if entry.sources.is_empty() {
            "-".to_string()
        } else {
            entry.sources.join(",")
        };
        lines.push(format!(
            "  {:<18} {:<6} {:>3} tools  [{}]",
            entry.name,
            kind,
            tools.len(),
            sources
        ));
    }

    lines.push(format!("total: {total_tools} cached tools"));
    lines.push("next: mcpax search <query> | mcpax sync".to_string());
    Ok(lines.join("\n"))
}

pub fn run_search(
    store: &dyn StateStore,
    query: &str,
    server: Option<&str>,
    limit: usize,
) -> Result<String, McpaxError> {
    let catalog = ToolCatalog::from_store(store)?;
    let hits = catalog.search(query, server, limit);
    if hits.is_empty() {
        return Ok("0 matches".to_string());
    }

    let mut lines = vec![format!("matches[{}]:", hits.len())];
    for tool in &hits {
        let desc = tool.description.lines().next().unwrap_or("").trim();
        let short_desc: String = if desc.chars().count() > 72 {
            let head: String = desc.chars().take(72).collect();
            format!("{head}...")
        } else {
            desc.to_string()
        };
        lines.push(format!("  {}.{:<28} {short_desc}", tool.server, tool.name));
    }
    if let Some(first) = hits.first() {
        lines.push(format!("next: mcpax schema {}.{}", first.server, first.name));
    }
    Ok(lines.join("\n"))
}

pub fn run_schema(store: &dyn StateStore, server_tool: &str) -> Result<String, McpaxError> {
    let catalog = ToolCatalog::from_store(store)?;
    let tool = catalog.find(server_tool)?;
    Ok(render_ts_signature(tool))
}
