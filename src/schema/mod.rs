pub mod render;
pub mod validate;

use crate::error::McpaxError;
use crate::model::ToolDef;
use crate::store::StateStore;

pub struct ToolCatalog {
    tools: Vec<ToolDef>,
}

impl ToolCatalog {
    pub fn from_store(store: &dyn StateStore) -> Result<Self, McpaxError> {
        Ok(Self {
            tools: store.load_all_schemas()?,
        })
    }

    pub fn search(&self, query: &str, server: Option<&str>, limit: usize) -> Vec<&ToolDef> {
        let q = query.trim().to_ascii_lowercase();
        let mut scored: Vec<(u8, &ToolDef)> = self
            .tools
            .iter()
            .filter(|t| server.map(|s| t.server == s).unwrap_or(true))
            .filter_map(|t| score_tool(t, &q).map(|score| (score, t)))
            .collect();

        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.server.cmp(&b.1.server))
                .then_with(|| a.1.name.cmp(&b.1.name))
        });
        scored.truncate(limit);
        scored.into_iter().map(|(_, t)| t).collect()
    }

    pub fn find(&self, server_dot_tool: &str) -> Result<&ToolDef, McpaxError> {
        let (server, name) = split_tool_ref(server_dot_tool)?;
        self.tools
            .iter()
            .find(|t| t.server == server && t.name == name)
            .ok_or_else(|| {
                McpaxError::validation(
                    format!("unknown tool '{server}.{name}'"),
                    Some(format!("mcpax search {name}")),
                )
            })
    }
}

pub fn split_tool_ref(raw: &str) -> Result<(&str, &str), McpaxError> {
    let trimmed = raw.trim();
    let (server, tool) = trimmed.split_once('.').ok_or_else(|| {
        McpaxError::validation(
            format!("invalid tool '{trimmed}' (expected <server>.<tool>)"),
            Some("mcpax search <query>".to_string()),
        )
    })?;
    if server.is_empty() || tool.is_empty() {
        return Err(McpaxError::validation(
            format!("invalid tool '{trimmed}' (expected <server>.<tool>)"),
            Some("mcpax search <query>".to_string()),
        ));
    }
    Ok((server, tool))
}

fn score_tool(tool: &ToolDef, q: &str) -> Option<u8> {
    if q.is_empty() {
        return Some(10);
    }
    let name_l = tool.name.to_ascii_lowercase();
    let full_l = format!("{}.{name_l}", tool.server.to_ascii_lowercase());
    if name_l == q || full_l == q {
        return Some(100);
    }
    if name_l.starts_with(q) {
        return Some(80);
    }
    if name_l.contains(q) {
        return Some(60);
    }
    if tool.server.to_ascii_lowercase().contains(q) {
        return Some(40);
    }
    if tool.description.to_ascii_lowercase().contains(q) {
        return Some(20);
    }
    None
}
