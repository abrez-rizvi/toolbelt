pub mod discover;
pub mod execute;
pub mod expand;
pub mod sync;

use crate::compress::CompressConfig;
use crate::error::McpaxError;
use crate::model::{AxiOutput, QueryOpts};
use crate::scrape::ConfigSourceSpec;
use crate::store::StateStore;
use crate::transport::TransportFactory;
use std::path::Path;
use std::sync::Arc;

pub struct App {
    store: Arc<dyn StateStore>,
    transport: Arc<dyn TransportFactory>,
    compress_cfg: CompressConfig,
}

impl App {
    pub fn new(
        store: Arc<dyn StateStore>,
        transport: Arc<dyn TransportFactory>,
        compress_cfg: CompressConfig,
    ) -> Self {
        Self {
            store,
            transport,
            compress_cfg,
        }
    }

    pub fn dashboard(&self) -> Result<String, McpaxError> {
        discover::run_dashboard(self.store.as_ref())
    }

    pub fn search(
        &self,
        query: &str,
        server: Option<&str>,
        limit: usize,
    ) -> Result<String, McpaxError> {
        discover::run_search(self.store.as_ref(), query, server, limit)
    }

    pub fn schema(&self, server_tool: &str) -> Result<String, McpaxError> {
        discover::run_schema(self.store.as_ref(), server_tool)
    }

    pub async fn sync(
        &self,
        sources: &[ConfigSourceSpec],
        server_filter: Option<&str>,
    ) -> Result<String, McpaxError> {
        sync::run_sync(
            Arc::clone(&self.store),
            Arc::clone(&self.transport),
            sources,
            server_filter,
        )
        .await
    }

    pub async fn call(
        &self,
        server_tool: &str,
        kv_pairs: &[String],
        stdin_json: Option<&str>,
        file_path: Option<&Path>,
        query: &QueryOpts,
    ) -> Result<AxiOutput, McpaxError> {
        execute::run_call(
            self.store.as_ref(),
            self.transport.as_ref(),
            server_tool,
            kv_pairs,
            stdin_json,
            file_path,
            query,
            &self.compress_cfg,
        )
        .await
    }

    pub async fn batch(
        &self,
        stdin_json: Option<&str>,
        file_path: Option<&Path>,
        query: &QueryOpts,
    ) -> Result<String, McpaxError> {
        execute::run_batch(
            Arc::clone(&self.store),
            Arc::clone(&self.transport),
            stdin_json,
            file_path,
            query,
            &self.compress_cfg,
        )
        .await
    }

    pub fn expand(&self, ref_id: &str, query: &QueryOpts) -> Result<AxiOutput, McpaxError> {
        expand::run_expand(self.store.as_ref(), ref_id, query, &self.compress_cfg)
    }
}
