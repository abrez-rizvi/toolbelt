use crate::error::McpaxError;
use crate::model::{fnv1a64_hex, CacheRecord};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_CACHE_FILES: usize = 50;
const MAX_CACHE_BYTES: usize = 50 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct CacheIndex {
    entries: Vec<CacheIndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheIndexEntry {
    id: String,
    bytes: usize,
}

pub struct CacheStore {
    dir: PathBuf,
}

impl CacheStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn normalize_id(raw_id: &str) -> Result<&str, McpaxError> {
        let trimmed = raw_id.trim().trim_start_matches('#');
        if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(McpaxError::cache_miss(raw_id));
        }
        Ok(trimmed)
    }

    pub fn put(&self, raw: &serde_json::Value) -> Result<CacheRecord, McpaxError> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec(raw)?;
        let hash = fnv1a64_hex(&bytes);
        let mut index = self.load_index()?;

        let id = self.choose_id(&hash, &bytes)?;
        let file_path = self.entry_path(&id);
        fs::write(&file_path, &bytes)?;

        index.entries.retain(|e| e.id != id);
        index.entries.push(CacheIndexEntry {
            id: id.clone(),
            bytes: bytes.len(),
        });

        self.evict_excess(&mut index)?;
        self.save_index(&index)?;

        Ok(CacheRecord {
            id,
            bytes: bytes.len(),
        })
    }

    pub fn get(&self, raw_id: &str) -> Result<serde_json::Value, McpaxError> {
        let id = Self::normalize_id(raw_id)?;
        let path = self.entry_path(id);
        if !path.exists() {
            return Err(McpaxError::cache_miss(id));
        }
        let data = fs::read(&path)?;
        let val: serde_json::Value = serde_json::from_slice(&data)?;

        if let Ok(mut index) = self.load_index() {
            if let Some(pos) = index.entries.iter().position(|e| e.id == id) {
                let entry = index.entries.remove(pos);
                index.entries.push(entry);
                let _ = self.save_index(&index);
            }
        }
        Ok(val)
    }

    pub fn count(&self) -> Result<usize, McpaxError> {
        if !self.dir.exists() {
            return Ok(0);
        }
        let index = self.load_index()?;
        Ok(index
            .entries
            .iter()
            .filter(|e| self.entry_path(&e.id).exists())
            .count())
    }

    fn choose_id(&self, hash: &str, bytes: &[u8]) -> Result<String, McpaxError> {
        for len in [4usize, 6, 8, 12, 16] {
            let candidate = &hash[..len];
            let path = self.entry_path(candidate);
            if !path.exists() {
                return Ok(candidate.to_string());
            }
            if fs::read(&path).map(|existing| existing == bytes).unwrap_or(false) {
                return Ok(candidate.to_string());
            }
        }
        for suffix in 1u32..=999 {
            let candidate = format!("{hash}{suffix:x}");
            if !self.entry_path(&candidate).exists() {
                return Ok(candidate);
            }
        }
        Err(McpaxError::io("unable to allocate unique cache id"))
    }

    fn evict_excess(&self, index: &mut CacheIndex) -> Result<(), McpaxError> {
        let mut total_bytes: usize = index.entries.iter().map(|e| e.bytes).sum();
        while index.entries.len() > MAX_CACHE_FILES
            || (index.entries.len() > 1 && total_bytes > MAX_CACHE_BYTES)
        {
            let oldest = index.entries.remove(0);
            total_bytes = total_bytes.saturating_sub(oldest.bytes);
            let path = self.entry_path(&oldest.id);
            if path.exists() {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }

    fn entry_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn load_index(&self) -> Result<CacheIndex, McpaxError> {
        let p = self.index_path();
        if !p.exists() {
            return Ok(CacheIndex::default());
        }
        let data = fs::read(&p)?;
        Ok(serde_json::from_slice(&data).unwrap_or_default())
    }

    fn save_index(&self, index: &CacheIndex) -> Result<(), McpaxError> {
        write_atomic(&self.index_path(), &serde_json::to_vec_pretty(index)?)
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), McpaxError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}
