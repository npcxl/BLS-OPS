use super::*;
use ops_core::host::{Channel, EventSink, HostBridge};
use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};

pub type Event = extern "C" fn(*mut c_void, *const c_char, *const c_char);
pub type Bytes = extern "C" fn(*mut c_void, *const c_char, *const u8, usize);
pub type Native = extern "C" fn(*mut c_void, *const c_char, *const c_char) -> *mut c_char;

#[derive(Default)]
pub struct Callbacks {
    pub event: Option<(Event, usize)>,
    pub bytes: RwLock<Option<(Bytes, usize)>>,
    pub native: RwLock<Option<(Native, usize)>>,
}

impl EventSink for Callbacks {
    fn emit(&self, topic: &str, payload: Value) -> Result<(), String> {
        if let Some((f, ctx)) = self.event {
            let name = CString::new(topic).map_err(|e| e.to_string())?;
            let json = CString::new(payload.to_string()).map_err(|e| e.to_string())?;
            f(ctx as *mut c_void, name.as_ptr(), json.as_ptr());
        }
        Ok(())
    }
    fn bytes(&self, id: &str, buf: &[u8]) -> bool {
        let Some((callback, ctx)) = *self.bytes.read().unwrap() else {
            return false;
        };
        let Ok(key) = CString::new(id) else {
            return false;
        };
        callback(ctx as *mut c_void, key.as_ptr(), buf.as_ptr(), buf.len());
        true
    }
}
impl Callbacks {
    fn request<T: serde::de::DeserializeOwned>(
        &self,
        action: &str,
        args: Value,
    ) -> Result<T, String> {
        let (f, ctx) = self.native.read().unwrap().ok_or("Host unavailable")?;
        let result = f(
            ctx as *mut c_void,
            CString::new(action).unwrap().as_ptr(),
            CString::new(args.to_string()).unwrap().as_ptr(),
        );
        if result.is_null() {
            return Err("Native operation failed".into());
        }
        // SAFETY: OpsHostCallback returns a malloc-owned NUL-terminated JSON buffer.
        unsafe {
            let value = serde_json::from_slice(CStr::from_ptr(result).to_bytes());
            libc::free(result.cast());
            value.map_err(|e| e.to_string())
        }
    }
}
impl HostBridge for Callbacks {
    fn save(&self, name: &str, ext: &str) -> Result<Option<PathBuf>, String> {
        self.request("save", json!([name, ext]))
    }
    fn open(&self, ext: &str) -> Result<Option<PathBuf>, String> {
        self.request("open", json!([ext]))
    }
    fn folders(&self) -> Result<Vec<PathBuf>, String> {
        self.request("folders", json!([]))
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.request("url", json!([url]))
    }
    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.request("reveal", json!([path]))
    }
    fn clipboard_read(&self) -> Result<String, String> {
        self.request("read", json!([]))
    }
    fn clipboard_write(&self, text: &str) -> Result<(), String> {
        self.request("write", json!([text]))
    }
}
pub fn log_channel(host: &Host, args: &Value) -> Channel<commands::LogEvent> {
    let id = args["request"]["streamId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let host = host.clone();
    Channel::new(move |event: commands::LogEvent| {
        if let Some(line) = &event.text {
            if host.events.bytes(&id, line.as_bytes()) {
                return Ok(());
            }
        }
        host.emit("extreme-log", json!({"streamId":id,"event":event}))
    })
}
pub fn channel<T: serde::Serialize>(host: &Host, topic: &'static str, request: u64) -> Channel<T> {
    let host = host.clone();
    Channel::new(move |data| host.emit(topic, json!({"request":request,"data":data})))
}
