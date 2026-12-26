//! One native runtime owns its executor and receives no borrowed Swift buffers.
#![deny(unsafe_op_in_unsafe_fn)]
mod bridge;
mod dispatch;
use bridge::{Bytes, Callbacks, Event, Native};
use futures_util::FutureExt;
use ops_core::{commands, db::AppDb, host::Host, state::AppState};
use serde_json::{json, Value};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    sync::Arc,
};
use tokio::{runtime::Runtime, sync::mpsc};

type Done = extern "C" fn(*mut c_void, u64, bool, *mut c_char);
type Reply = Result<Value, Value>;
struct Completion {
    callback: Option<Done>,
    ctx: usize,
    id: u64,
}
impl Completion {
    fn finish(&mut self, result: Reply) {
        if let Some(f) = self.callback.take() {
            let ok = result.is_ok();
            let text = result.unwrap_or_else(|e| e).to_string();
            f(
                self.ctx as *mut c_void,
                self.id,
                ok,
                CString::new(text).unwrap().into_raw(),
            );
        }
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        self.finish(Err(json!("Runtime stopped")))
    }
}

enum Input {
    Write(Vec<u8>),
    Resize(u32, u32),
}
pub struct RuntimeHandle {
    runtime: Runtime,
    state: AppState,
    host: Host,
    callbacks: Arc<Callbacks>,
    input: mpsc::Sender<(String, Input)>,
}

unsafe fn copy_text(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .ok()
        .map(str::to_owned)
}

fn start(
    dir: String,
    cb: Option<Event>,
    ctx: usize,
) -> Result<RuntimeHandle, Box<dyn std::error::Error + Send + Sync>> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 * 1024 * 1024)
        .build()?;
    let db = AppDb::new(std::path::Path::new(&dir).join("ops-workbench.sqlite3"));
    db.init()?;
    commands::recover_work_automations(&db)?;
    let callbacks = Arc::new(Callbacks {
        event: cb.map(|f| (f, ctx)),
        ..Default::default()
    });
    let host = Host {
        events: callbacks.clone(),
        bridge: callbacks.clone(),
    };
    let state = AppState::new(db).with_events(callbacks.clone());
    let (input, mut rx) = mpsc::channel::<(String, Input)>(256);
    {
        let _guard = runtime.enter();
        commands::start_security_workers(state.clone(), host.clone());
        let events = host.clone();
        // One FIFO preserves write order even across consecutive paste/resize calls.
        runtime.spawn(async move {
            while let Some((id, op)) = rx.recv().await {
                let result = match op {
                    Input::Write(bytes) => ops_core::ssh::shell::input(&id, &bytes)
                        .await
                        .map_err(|e| e.to_string()),
                    Input::Resize(x, y) => commands::ssh_shell_resize(id.clone(), x, y)
                        .await
                        .map_err(|e| format!("{e:?}")),
                };
                if let Err(message) = result {
                    let _ = events.emit("pty-error", json!({"id":id,"message":message}));
                }
            }
        });
    }
    Ok(RuntimeHandle {
        runtime,
        state,
        host,
        callbacks,
        input,
    })
}

/// # Safety
/// All non-null input strings must be valid C strings. Callback contexts must
/// remain alive through shutdown. See ops.h for callback buffer ownership.
#[no_mangle]
pub unsafe extern "C" fn ops_runtime_init(
    dir: *const c_char,
    cb: Option<Event>,
    ctx: *mut c_void,
) -> *mut RuntimeHandle {
    catch_unwind(|| {
        let Some(dir) = (unsafe { copy_text(dir) }).filter(|s| !s.is_empty()) else {
            return ptr::null_mut();
        };
        match start(dir, cb, ctx as usize) {
            Ok(rt) => Box::into_raw(Box::new(rt)),
            Err(e) => {
                eprintln!("ops_runtime_init: {e}");
                ptr::null_mut()
            }
        }
    })
    .unwrap_or(ptr::null_mut())
}
/// # Safety
/// Called once outside the runtime, with exclusive access to the live handle.
#[no_mangle]
pub unsafe extern "C" fn ops_runtime_shutdown(handle: *mut RuntimeHandle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) })
    }
}
/// # Safety
/// Pass only the original, still-owned done buffer or null.
#[no_mangle]
pub unsafe extern "C" fn ops_free_string(p: *mut c_char) {
    if !p.is_null() {
        drop(unsafe { CString::from_raw(p) })
    }
}
/// # Safety
/// Handle must be live, strings readable, and ctx valid until completion.
#[no_mangle]
pub unsafe extern "C" fn ops_invoke(
    handle: *mut RuntimeHandle,
    method: *const c_char,
    args: *const c_char,
    id: u64,
    cb: Option<Done>,
    ctx: *mut c_void,
) -> bool {
    let (Some(rt), Some(method), Some(args), Some(f)) = (
        unsafe { handle.as_ref() },
        unsafe { copy_text(method) },
        unsafe { copy_text(args) },
        cb,
    ) else {
        return false;
    };
    let state = rt.state.clone();
    let host = rt.host.clone();
    let mut completion = Completion {
        callback: Some(f),
        ctx: ctx as usize,
        id,
    };
    rt.runtime.spawn(async move {
        let result = AssertUnwindSafe(async {
            let args = serde_json::from_str::<Value>(&args).map_err(|e| json!(e.to_string()))?;
            if !args.is_object() {
                return Err(json!("Arguments must be an object"));
            }
            dispatch::invoke(&method, args, &state, &host, id).await
        })
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err(json!("Service panicked")));
        completion.finish(result);
    });
    true
}
/// # Safety
/// The handle and all installed callbacks must remain valid through shutdown.
#[no_mangle]
pub unsafe extern "C" fn ops_set_bytes_callback(
    handle: *mut RuntimeHandle,
    cb: Option<Bytes>,
    ctx: *mut c_void,
) {
    if let Some(rt) = unsafe { handle.as_ref() } {
        *rt.callbacks.bytes.write().unwrap() = cb.map(|f| (f, ctx as usize))
    }
}
/// # Safety
/// Same contract as ops_set_bytes_callback. Host replies must use malloc.
#[no_mangle]
pub unsafe extern "C" fn ops_set_host_callback(
    handle: *mut RuntimeHandle,
    cb: Option<Native>,
    ctx: *mut c_void,
) {
    if let Some(rt) = unsafe { handle.as_ref() } {
        *rt.callbacks.native.write().unwrap() = cb.map(|f| (f, ctx as usize))
    }
}
/// # Safety
/// A live handle, NUL-terminated shell id and len readable bytes are required.
#[no_mangle]
pub unsafe extern "C" fn ops_pty_write(
    handle: *mut RuntimeHandle,
    shell: *const c_char,
    bytes: *const u8,
    len: usize,
) -> bool {
    let (Some(rt), Some(id)) = (unsafe { handle.as_ref() }, unsafe { copy_text(shell) }) else {
        return false;
    };
    if bytes.is_null() || len == 0 || len > 1024 * 1024 {
        return false;
    }
    let buf = unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec();
    rt.input.try_send((id, Input::Write(buf))).is_ok()
}
/// # Safety
/// A live handle and NUL-terminated shell id are required.
#[no_mangle]
pub unsafe extern "C" fn ops_pty_resize(
    handle: *mut RuntimeHandle,
    shell: *const c_char,
    cols: u32,
    rows: u32,
) -> bool {
    let (Some(rt), Some(id)) = (unsafe { handle.as_ref() }, unsafe { copy_text(shell) }) else {
        return false;
    };
    rt.input.try_send((id, Input::Resize(cols, rows))).is_ok()
}
#[cfg(test)]
mod tests;
