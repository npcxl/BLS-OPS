use super::*;
use std::sync::mpsc::{channel, Sender};
type Response = (u64, bool, Value);
extern "C" fn done(ctx: *mut c_void, id: u64, ok: bool, p: *mut c_char) {
    unsafe {
        let v = serde_json::from_slice(CStr::from_ptr(p).to_bytes()).unwrap();
        ops_free_string(p);
        let _ = (*(ctx as *const Sender<Response>)).send((id, ok, v));
    }
}
#[test]
fn roundtrip_owns_buffers_and_finishes_pending_calls() {
    let path = std::env::temp_dir().join(format!("ops-ffi-{}", std::process::id()));
    let dir = CString::new(path.to_str().unwrap()).unwrap();
    let (tx, rx) = channel::<Response>();
    unsafe {
        let handle = ops_runtime_init(dir.as_ptr(), None, ptr::null_mut());
        assert!(!handle.is_null());
        for (i, (method, args)) in [
            ("server_list", "{}"),
            ("aiProviderList", "{}"),
            ("aiAgentSnapshot", r#"{"taskId":"missing"}"#),
            ("bogus", "{}"),
            ("serverList", "{"),
        ]
        .into_iter()
        .enumerate()
        {
            let method = CString::new(method).unwrap();
            let input = CString::new(args).unwrap();
            assert!(ops_invoke(
                handle,
                method.as_ptr(),
                input.as_ptr(),
                i as u64,
                Some(done),
                &tx as *const _ as *mut c_void
            ));
        }
        let mut results: Vec<_> = (0..5)
            .map(|_| rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap())
            .collect();
        results.sort_by_key(|r| r.0);
        assert_eq!(results[0], (0, true, json!([])));
        assert!(results[1].1 && results[1].2.is_array());
        assert_eq!(results[2], (2, true, Value::Null));
        assert!(!results[3].1 && !results[4].1);
        for i in 10..50 {
            assert!(ops_invoke(
                handle,
                c"server_list".as_ptr(),
                c"{}".as_ptr(),
                i,
                Some(done),
                &tx as *const _ as *mut c_void
            ));
        }
        ops_runtime_shutdown(handle);
        let mut ids: Vec<_> = rx.try_iter().map(|r| r.0).collect();
        ids.sort();
        assert_eq!(ids, (10..50).collect::<Vec<u64>>());
    }
    std::fs::remove_dir_all(path).unwrap();
}
#[test]
fn reject_null_pointers() {
    unsafe {
        assert!(ops_runtime_init(ptr::null(), None, ptr::null_mut()).is_null());
        assert!(!ops_invoke(
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            0,
            None,
            ptr::null_mut()
        ));
        assert!(!ops_pty_write(ptr::null_mut(), ptr::null(), ptr::null(), 1));
        ops_runtime_shutdown(ptr::null_mut());
        ops_free_string(ptr::null_mut());
    }
}

#[test]
fn binary_and_log_callbacks_preserve_bytes() {
    type Frame = (String, Vec<u8>);
    extern "C" fn receive(ctx: *mut c_void, id: *const c_char, buf: *const u8, len: usize) {
        // Copy before returning, as required of native callers.
        unsafe {
            let id = CStr::from_ptr(id).to_string_lossy().into_owned();
            let data = std::slice::from_raw_parts(buf, len).to_vec();
            let _ = (*(ctx as *const Sender<Frame>)).send((id, data));
        }
    }
    let (tx, rx) = channel::<Frame>();
    let cb = Arc::new(Callbacks::default());
    *cb.bytes.write().unwrap() = Some((receive, &tx as *const _ as usize));
    let host = Host {
        events: cb.clone(),
        bridge: cb,
    };
    assert!(host.events.bytes("shell", &[0, 255, 27, 13]));
    let stream = bridge::log_channel(&host, &json!({"request":{"streamId":"log"}}));
    stream
        .send(commands::LogEvent {
            kind: "line".into(),
            text: Some("日志\0\n".into()),
            error: None,
        })
        .unwrap();
    assert_eq!(
        rx.try_recv().unwrap(),
        ("shell".into(), vec![0, 255, 27, 13])
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        ("log".into(), "日志\0\n".as_bytes().to_vec())
    );
}
