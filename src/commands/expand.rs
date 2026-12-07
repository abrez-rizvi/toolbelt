use crate::compress::{compress_value_readonly, CompressConfig};
use crate::error::McpaxError;
use crate::model::{AxiOutput, QueryOpts};
use crate::store::StateStore;

pub fn run_expand(
    store: &dyn StateStore,
    ref_id: &str,
    query: &QueryOpts,
    cfg: &CompressConfig,
) -> Result<AxiOutput, McpaxError> {
    let raw_val = store.get_cache(ref_id)?;
    compress_value_readonly(&raw_val, query, cfg, store, ref_id)
}
