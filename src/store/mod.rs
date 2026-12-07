pub mod cache;

use crate::error::McpaxError;
use crate::model::{CacheRecord, ServerRegistry, ToolDef};
use cache::{write_atomic, CacheStore};
use std::fs;
use std::path::PathBuf;

pub trait StateStore: Send + Sync {
    fn load_registry(&self) -> Result<ServerRegistry, McpaxError>;
    fn save_registry(&self, reg: &ServerRegistry) -> Result<(), McpaxError>;
    fn load_schemas(&self, server: &str) -> Result<Vec<ToolDef>, McpaxError>;
    fn load_all_schemas(&self) -> Result<Vec<ToolDef>, McpaxError>;
    fn save_schemas(&self, server: &str, tools: &[ToolDef]) -> Result<(), McpaxError>;
    fn put_cache(&self, raw: &serde_json::Value) -> Result<CacheRecord, McpaxError>;
    fn get_cache(&self, id: &str) -> Result<serde_json::Value, McpaxError>;
    fn cache_count(&self) -> Result<usize, McpaxError>;
}

pub struct FsStore {
    root: PathBuf,
}

impl FsStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn from_env() -> Result<Self, McpaxError> {
        if let Ok(custom) = std::env::var("MCPAX_HOME") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return Ok(Self::new(PathBuf::from(trimmed)));
            }
        }
        let home = dirs::home_dir()
            .ok_or_else(|| McpaxError::io("cannot determine user home directory"))?;
        Ok(Self::new(home.join(".mcpax")))
    }

    pub fn root(&self) -> &PathBuf {
        &self.root
    }

    fn registry_path(&self) -> PathBuf {
        self.root.join("servers.json")
    }

    fn schemas_dir(&self) -> PathBuf {
        self.root.join("schemas")
    }

    fn schema_path(&self, server: &str) -> Result<PathBuf, McpaxError> {
        if server.is_empty()
            || server.contains("..")
            || server.contains('/')
            || server.contains('\\')
        {
            return Err(McpaxError::validation(
                format!("invalid server name '{server}'"),
                None,
            ));
        }
        Ok(self.schemas_dir().join(format!("{server}.json")))
    }

    fn cache(&self) -> CacheStore {
        CacheStore::new(self.root.join("cache"))
    }
}

impl StateStore for FsStore {
    fn load_registry(&self) -> Result<ServerRegistry, McpaxError> {
        let p = self.registry_path();
        if !p.exists() {
            return Ok(ServerRegistry::default());
        }
        let data = fs::read(&p)?;
        Ok(serde_json::from_slice(&data)?)
    }

    fn save_registry(&self, reg: &ServerRegistry) -> Result<(), McpaxError> {
        let bytes = serde_json::to_vec_pretty(reg)?;
        write_atomic(&self.registry_path(), &bytes)
    }

    fn load_schemas(&self, server: &str) -> Result<Vec<ToolDef>, McpaxError> {
        let p = self.schema_path(server)?;
        if !p.exists() {
            return Ok(Vec::new());
        }
        let data = fs::read(&p)?;
        Ok(serde_json::from_slice(&data)?)
    }

    fn load_all_schemas(&self) -> Result<Vec<ToolDef>, McpaxError> {
        let dir = self.schemas_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut all = Vec::new();
        let mut paths: Vec<PathBuf> = fs::read_dir(&dir)?
            .filter_map(|e| e.ok().map(|d| d.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for p in paths {
            let data = fs::read(&p)?;
            let mut tools: Vec<ToolDef> = serde_json::from_slice(&data)?;
            all.append(&mut tools);
        }
        Ok(all)
    }

    fn save_schemas(&self, server: &str, tools: &[ToolDef]) -> Result<(), McpaxError> {
        let p = self.schema_path(server)?;
        let bytes = serde_json::to_vec_pretty(tools)?;
        write_atomic(&p, &bytes)
    }

    fn put_cache(&self, raw: &serde_json::Value) -> Result<CacheRecord, McpaxError> {
        self.cache().put(raw)
    }

    fn get_cache(&self, id: &str) -> Result<serde_json::Value, McpaxError> {
        self.cache().get(id)
    }

    fn cache_count(&self) -> Result<usize, McpaxError> {
        self.cache().count()
    }
}
