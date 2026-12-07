use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpaxError {
    Runtime {
        message: String,
        next: Option<String>,
    },
    Transport {
        message: String,
        next: Option<String>,
    },
    Validation {
        message: String,
        next: Option<String>,
    },
    CacheMiss {
        ref_id: String,
    },
    Io {
        message: String,
    },
}

impl McpaxError {
    pub fn runtime(message: impl Into<String>, next: Option<String>) -> Self {
        Self::Runtime {
            message: message.into(),
            next,
        }
    }

    pub fn transport(message: impl Into<String>, next: Option<String>) -> Self {
        Self::Transport {
            message: message.into(),
            next,
        }
    }

    pub fn validation(message: impl Into<String>, next: Option<String>) -> Self {
        Self::Validation {
            message: message.into(),
            next,
        }
    }

    pub fn cache_miss(ref_id: impl Into<String>) -> Self {
        Self::CacheMiss {
            ref_id: ref_id.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::Io {
            message: message.into(),
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Runtime { .. } | Self::Transport { .. } | Self::Io { .. } => 1,
            Self::Validation { .. } => 2,
            Self::CacheMiss { .. } => 3,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Runtime { .. } => "runtime",
            Self::Transport { .. } => "transport",
            Self::Validation { .. } => "validation",
            Self::CacheMiss { .. } => "cache",
            Self::Io { .. } => "io",
        }
    }

    pub fn format_axi(&self) -> String {
        let (msg, next) = match self {
            Self::Runtime { message, next } => (
                message.clone(),
                next.clone().unwrap_or_else(|| "mcpax".to_string()),
            ),
            Self::Transport { message, next } => (
                message.clone(),
                next.clone().unwrap_or_else(|| "mcpax sync".to_string()),
            ),
            Self::Validation { message, next } => (
                message.clone(),
                next.clone().unwrap_or_else(|| "mcpax --help".to_string()),
            ),
            Self::CacheMiss { ref_id } => (
                format!("cache ref '{ref_id}' not found or evicted"),
                "mcpax search <query>".to_string(),
            ),
            Self::Io { message } => (message.clone(), "mcpax".to_string()),
        };
        format!("error[{}]: {msg}\nnext: {next}", self.kind())
    }
}

impl fmt::Display for McpaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_axi())
    }
}

impl std::error::Error for McpaxError {}

impl From<std::io::Error> for McpaxError {
    fn from(err: std::io::Error) -> Self {
        Self::Io {
            message: err.to_string(),
        }
    }
}

impl From<serde_json::Error> for McpaxError {
    fn from(err: serde_json::Error) -> Self {
        Self::Runtime {
            message: format!("json error: {err}"),
            next: None,
        }
    }
}
