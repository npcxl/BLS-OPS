use ops_core::host::{EventSink, Host, HostBridge};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::{AppHandle, Emitter};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;

struct TauriEventSink(AppHandle);
impl EventSink for TauriEventSink {
    fn emit(&self, topic: &str, payload: serde_json::Value) -> Result<(), String> {
        self.0.emit(topic, payload).map_err(|e| e.to_string())
    }
}

struct TauriBridge(AppHandle);
impl HostBridge for TauriBridge {
    fn save(&self, name: &str, ext: &str) -> Result<Option<PathBuf>, String> {
        self.0
            .dialog()
            .file()
            .set_file_name(name)
            .add_filter(ext.to_ascii_uppercase(), &[ext])
            .blocking_save_file()
            .map(|p| p.into_path().map_err(|e| e.to_string()))
            .transpose()
    }
    fn open(&self, ext: &str) -> Result<Option<PathBuf>, String> {
        self.0
            .dialog()
            .file()
            .add_filter(ext.to_ascii_uppercase(), &[ext])
            .blocking_pick_file()
            .map(|p| p.into_path().map_err(|e| e.to_string()))
            .transpose()
    }
    fn folders(&self) -> Result<Vec<PathBuf>, String> {
        Ok(self
            .0
            .dialog()
            .file()
            .blocking_pick_folders()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .collect())
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
    }
    fn reveal(&self, path: &Path) -> Result<(), String> {
        tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| e.to_string())
    }
    fn clipboard_read(&self) -> Result<String, String> {
        self.0.clipboard().read_text().map_err(|e| e.to_string())
    }
    fn clipboard_write(&self, text: &str) -> Result<(), String> {
        self.0
            .clipboard()
            .write_text(text.to_owned())
            .map_err(|e| e.to_string())
    }
}

pub fn host(app: AppHandle) -> Host {
    Host {
        events: Arc::new(TauriEventSink(app.clone())),
        bridge: Arc::new(TauriBridge(app)),
    }
}
