use serde::Serialize;
use std::fs;
use std::panic;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

/// Handles writing structured error dumps to the debug directory.
#[derive(Clone)]
pub struct DebugDumper {
    dir: PathBuf,
}

/// Structured error data written to debug files.
#[derive(Serialize)]
pub struct DebugError {
    pub timestamp_utc: String,
    pub error_id: String,
    pub error_type: String,
    pub message: String,
    pub backtrace: Option<String>,
    pub context: serde_json::Value,
    pub module_path: Option<String>,
    pub file_location: Option<String>,
}

impl DebugDumper {
    pub fn new(dir: PathBuf) -> Self {
        if let Err(e) = fs::create_dir_all(&dir) {
            eprintln!("warning: could not create debug dir {:?}: {}", dir, e);
        }
        Self { dir }
    }

    /// Dump an error to a JSON file. Returns the file path on success.
    pub fn dump(&self, error: &DebugError) -> Option<PathBuf> {
        let filename = format!(
            "{}_{}.error.json",
            error.timestamp_utc.replace(':', "-"),
            &error.error_id[..8.min(error.error_id.len())]
        );
        let path = self.dir.join(&filename);
        match serde_json::to_string_pretty(error) {
            Ok(json) => {
                if let Err(e) = fs::write(&path, json) {
                    eprintln!("warning: could not write debug file {:?}: {}", path, e);
                    return None;
                }
                Some(path)
            }
            Err(e) => {
                eprintln!("warning: could not serialize debug error: {}", e);
                None
            }
        }
    }

    /// Convenience method to dump a runtime error with context.
    pub fn dump_runtime_error(&self, error_type: &str, message: &str, context: serde_json::Value) {
        let error = DebugError {
            timestamp_utc: now_utc_string(),
            error_id: Uuid::new_v4().to_string(),
            error_type: error_type.to_string(),
            message: message.to_string(),
            backtrace: Some(format!("{:?}", backtrace::Backtrace::new())),
            context,
            module_path: None,
            file_location: None,
        };
        if let Some(path) = self.dump(&error) {
            tracing::error!("error dumped to {}", path.display());
        }
    }

    /// Install a global panic hook that dumps panics to debug files.
    pub fn install_panic_hook(self: Arc<Self>) {
        let dumper = self;
        panic::set_hook(Box::new(move |info| {
            let message = if let Some(msg) = info.payload().downcast_ref::<&str>() {
                msg.to_string()
            } else if let Some(msg) = info.payload().downcast_ref::<String>() {
                msg.clone()
            } else {
                "unknown panic".to_string()
            };

            let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));

            let error = DebugError {
                timestamp_utc: now_utc_string(),
                error_id: Uuid::new_v4().to_string(),
                error_type: "panic".to_string(),
                message,
                backtrace: Some(format!("{:?}", backtrace::Backtrace::new())),
                context: serde_json::json!({}),
                module_path: None,
                file_location: location.clone(),
            };

            if let Some(path) = dumper.dump(&error) {
                eprintln!("PANIC captured -> {}", path.display());
            }
            eprintln!(
                "panic at {}: {}",
                location.as_deref().unwrap_or("unknown"),
                error.message
            );
        }));
    }
}

fn now_utc_string() -> String {
    let now = time::OffsetDateTime::now_utc();
    now.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "unknown".to_string())
}
