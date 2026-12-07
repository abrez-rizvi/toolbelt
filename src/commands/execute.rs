use crate::cli::args::resolve_tool_args;
use crate::compress::{compress_result, CompressConfig};
use crate::error::McpaxError;
use crate::model::{AxiOutput, QueryOpts, ServerEntry};
use crate::schema::validate::validate_args;
use crate::schema::{split_tool_ref, ToolCatalog};
use crate::store::StateStore;
use crate::transport::TransportFactory;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tokio::task::JoinSet;

#[derive(Debug, Deserialize)]
struct BatchItem {
    tool: String,
    #[serde(default = "default_empty_obj")]
    args: Value,
}

fn default_empty_obj() -> Value {
    json!({})
}

pub async fn run_call(
    store: &dyn StateStore,
    transport: &dyn TransportFactory,
    server_tool: &str,
    kv_pairs: &[String],
    stdin_json: Option<&str>,
    file_path: Option<&Path>,
    query: &QueryOpts,
    cfg: &CompressConfig,
) -> Result<AxiOutput, McpaxError> {
    let reg = store.load_registry()?;
    let catalog = ToolCatalog::from_store(store)?;
    let tool = catalog.find(server_tool)?;
    let server_entry = reg.servers.get(&tool.server).ok_or_else(|| {
        McpaxError::validation(
            format!("server '{}' missing from registry", tool.server),
            Some("mcpax sync".to_string()),
        )
    })?;

    let args = resolve_tool_args(kv_pairs, stdin_json, file_path, Some(&tool.input_schema))?;
    validate_args(tool, &args)?;

    let mut session = transport.connect(server_entry).await?;
    let call_res = session.call_tool(&tool.name, args).await;
    let _ = session.close().await;
    let raw = call_res?;

    compress_result(&raw, query, cfg, store, server_tool)
}

pub async fn run_batch(
    store: Arc<dyn StateStore>,
    transport: Arc<dyn TransportFactory>,
    stdin_json: Option<&str>,
    file_path: Option<&Path>,
    query: &QueryOpts,
    cfg: &CompressConfig,
) -> Result<String, McpaxError> {
    if stdin_json.is_some() && file_path.is_some() {
        return Err(McpaxError::validation(
            "cannot combine --stdin and --file",
            None,
        ));
    }

    let raw_input = if let Some(path) = file_path {
        fs::read_to_string(path)?
    } else if let Some(s) = stdin_json {
        s.to_string()
    } else {
        return Err(McpaxError::validation(
            "batch requires --stdin or --file <path>",
            Some("mcpax batch --help".to_string()),
        ));
    };

    let items: Vec<BatchItem> = serde_json::from_str(&raw_input).map_err(|e| {
        McpaxError::validation(
            format!("invalid batch JSON array: {e}"),
            Some("expected [{\"tool\":\"server.tool\",\"args\":{...}}]".to_string()),
        )
    })?;
    if items.is_empty() {
        return Ok("0 results".to_string());
    }

    let reg = store.load_registry()?;
    let catalog = ToolCatalog::from_store(store.as_ref())?;

    // Pre-flight validate all items before opening any session
    let mut grouped: BTreeMap<String, (ServerEntry, Vec<(usize, String, String, Value)>)> =
        BTreeMap::new();
    for (idx, item) in items.iter().enumerate() {
        let (server_name, _) = split_tool_ref(&item.tool)?;
        let tool = catalog.find(&item.tool)?;
        validate_args(tool, &item.args)?;
        let entry = reg.servers.get(server_name).ok_or_else(|| {
            McpaxError::validation(
                format!("server '{server_name}' missing from registry"),
                Some("mcpax sync".to_string()),
            )
        })?;

        grouped
            .entry(server_name.to_string())
            .or_insert_with(|| (entry.clone(), Vec::new()))
            .1
            .push((
                idx,
                item.tool.clone(),
                tool.name.clone(),
                item.args.clone(),
            ));
    }

    let total = items.len();
    let mut join_set = JoinSet::new();
    for (_server, (entry, calls)) in grouped {
        let st = Arc::clone(&store);
        let tr = Arc::clone(&transport);
        let q = query.clone();
        let c = *cfg;
        join_set.spawn(async move {
            let mut results: Vec<(usize, String, Result<AxiOutput, McpaxError>)> =
                Vec::with_capacity(calls.len());
            let mut sess = match tr.connect(&entry).await {
                Ok(s) => s,
                Err(e) => {
                    for (idx, full_name, _, _) in calls {
                        results.push((idx, full_name, Err(e.clone())));
                    }
                    return results;
                }
            };

            for (idx, full_name, tool_name, args) in calls {
                let res = match sess.call_tool(&tool_name, args).await {
                    Ok(raw) => compress_result(&raw, &q, &c, st.as_ref(), &full_name),
                    Err(e) => Err(e),
                };
                results.push((idx, full_name, res));
            }
            let _ = sess.close().await;
            results
        });
    }

    let mut ordered: Vec<Option<(String, Result<AxiOutput, McpaxError>)>> = vec![None; total];
    while let Some(joined) = join_set.join_next().await {
        let group_res = joined.map_err(|e| McpaxError::runtime(format!("batch task failed: {e}"), None))?;
        for (idx, full_name, res) in group_res {
            ordered[idx] = Some((full_name, res));
        }
    }

    let mut sections = Vec::with_capacity(total);
    for (idx, slot) in ordered.into_iter().enumerate() {
        if let Some((full_name, res)) = slot {
            match res {
                Ok(axi) => sections.push(format!("=== [{idx}] {full_name} ===\n{}", axi.render())),
                Err(err) => sections.push(format!("=== [{idx}] {full_name} ===\n{}", err.format_axi())),
            }
        }
    }
    Ok(sections.join("\n"))
}
