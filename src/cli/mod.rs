pub mod args;

use crate::compress::query::parse_where_clause;
use crate::error::McpaxError;
use crate::model::QueryOpts;
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "mcpax",
    version,
    about = "MCP-to-AXI CLI bridge with adaptive TOON/JSON compression"
)]
pub struct Cli {
    #[arg(long, global = true, default_value_t = 30)]
    pub timeout: u64,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Scrape IDE MCP configs (read-only) and cache tool schemas
    Sync {
        #[arg(long)]
        server: Option<String>,
    },
    /// Search cached tools offline
    Search {
        query: String,
        #[arg(long)]
        server: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Show compact TypeScript signature for a tool
    Schema { tool: String },
    /// Execute one MCP tool with pre-flight validation and output compression
    Call {
        tool: String,
        args: Vec<String>,
        #[arg(long)]
        stdin: bool,
        #[arg(long)]
        file: Option<PathBuf>,
        #[command(flatten)]
        query: QueryFlags,
    },
    /// Execute multiple MCP tool calls concurrently (grouped per server)
    Batch {
        #[arg(long)]
        stdin: bool,
        #[arg(long)]
        file: Option<PathBuf>,
        #[command(flatten)]
        query: QueryFlags,
    },
    /// Drill into a cached response by #ref offline
    Expand {
        ref_id: String,
        #[command(flatten)]
        query: QueryFlags,
    },
}

#[derive(Debug, Clone, Args)]
pub struct QueryFlags {
    #[arg(long, value_delimiter = ',')]
    pub select: Vec<String>,
    #[arg(long = "where")]
    pub where_clauses: Vec<String>,
    #[arg(long)]
    pub limit: Option<usize>,
    #[arg(long)]
    pub grep: Option<String>,
    #[arg(long)]
    pub full: bool,
}

impl QueryFlags {
    pub fn into_query_opts(self) -> Result<QueryOpts, McpaxError> {
        let mut clauses = Vec::with_capacity(self.where_clauses.len());
        for raw in &self.where_clauses {
            clauses.push(parse_where_clause(raw)?);
        }
        Ok(QueryOpts {
            select: self.select,
            where_clauses: clauses,
            limit: self.limit,
            grep: self.grep,
            full: self.full,
        })
    }
}
