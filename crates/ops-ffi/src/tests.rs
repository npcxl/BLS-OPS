use super::*;
use std::sync::mpsc::{channel, Sender};
type Response = (u64, bool, Value);
extern "C" fn done(ctx: usize, id: u64, ok: bool, p: *mut c_char) {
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
        let handle = ops_runtime_init(dir.as_ptr(), None, 0);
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
                &tx as *const _ as usize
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
                &tx as *const _ as usize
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
        assert!(ops_runtime_init(ptr::null(), None, 0).is_null());
        assert!(!ops_invoke(
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            0,
            None,
            0
        ));
        assert!(!ops_pty_write(ptr::null_mut(), ptr::null(), ptr::null(), 1));
        ops_runtime_shutdown(ptr::null_mut());
        ops_free_string(ptr::null_mut());
    }
}
