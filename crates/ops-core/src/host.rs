//! Desktop capabilities. Implementations enqueue events without awaiting UI work.
use serde::Serialize;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub trait EventSink: Send + Sync {
    fn emit(&self, topic: &str, payload: Value) -> Result<(), String>;
    /// True when a native consumer accepted the original bytes. Otherwise the
    /// producer falls back to the existing decoded text event.
    fn bytes(&self, _stream: &str, _data: &[u8]) -> bool {
        false
    }
}

pub trait HostBridge: Send + Sync {
    fn save(&self, name: &str, extension: &str) -> Result<Option<PathBuf>, String>;
    fn open(&self, extension: &str) -> Result<Option<PathBuf>, String>;
    fn folders(&self) -> Result<Vec<PathBuf>, String>;
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn reveal(&self, path: &Path) -> Result<(), String>;
    fn clipboard_read(&self) -> Result<String, String>;
    fn clipboard_write(&self, text: &str) -> Result<(), String>;
}

#[derive(Clone)]
pub struct Host {
    pub events: Arc<dyn EventSink>,
    pub bridge: Arc<dyn HostBridge>,
}

impl Host {
    pub fn emit(&self, topic: &str, data: impl Serialize) -> Result<(), String> {
        self.events.emit(
            topic,
            serde_json::to_value(data).map_err(|e| e.to_string())?,
        )
    }
}

/// Per-request stream for subscriptions and progress, independent of IPC.
pub struct Channel<T>(Arc<dyn Fn(T) -> Result<(), String> + Send + Sync>);
impl<T> Channel<T> {
    pub fn new(send: impl Fn(T) -> Result<(), String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(send))
    }
    pub fn send(&self, value: T) -> Result<(), String> {
        (self.0)(value)
    }
}
