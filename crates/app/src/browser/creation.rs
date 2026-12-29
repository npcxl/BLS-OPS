//! Wry waits for WebView2 by pumping Win32 messages. Inside a GPUI foreground
//! task the dispatcher still holds its wake flag, so new GPUI input/render
//! tasks can sit queued for the entire wait. Start on the same STA on a fresh
//! Win32 message, after GPUI has given the message loop back to Windows.
use std::{cell::RefCell, collections::HashMap, panic::AssertUnwindSafe};
use winsafe::{co, prelude::Handle, HWND};

type Start = Box<dyn FnOnce()>;

thread_local! {
    static STARTS: RefCell<HashMap<usize, Start>> = RefCell::default();
}

struct Timer(usize);

impl Drop for Timer {
    fn drop(&mut self) {
        // Cancel even if the owning window was closed before WM_TIMER.
        if let Ok(Some(_)) = STARTS.try_with(|starts| starts.borrow_mut().remove(&self.0)) {
            let _ = HWND::NULL.KillTimer(self.0);
        }
    }
}

extern "system" fn dispatch(_: HWND, _: co::WM, id: usize, _: u32) {
    // Remove the one-shot and release the borrow before Wry pumps messages.
    if let Ok(Some(start)) = STARTS.try_with(|starts| starts.borrow_mut().remove(&id)) {
        let _ = HWND::NULL.KillTimer(id);
        let _ = std::panic::catch_unwind(AssertUnwindSafe(start));
    }
}

pub(super) async fn schedule<T: 'static>(
    create: impl FnOnce() -> anyhow::Result<T> + 'static,
) -> anyhow::Result<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // For a null HWND Windows allocates an independent thread timer ID.
    let timer = Timer(HWND::NULL.SetTimer(0, 10, Some(dispatch))?);
    STARTS.with(|starts| {
        starts.borrow_mut().insert(
            timer.0,
            Box::new(move || {
                let _ = tx.send(create());
            }),
        );
    });
    rx.await.map_err(|_| anyhow::anyhow!("网页初始化中断"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::Future,
        task::{Context, Waker},
    };

    #[test]
    fn cancelling_an_open_releases_only_its_own_timer() {
        let mut cx = Context::from_waker(Waker::noop());
        let mut first = Box::pin(schedule(|| Ok(())));
        let mut second = Box::pin(schedule(|| Ok(())));
        assert!(first.as_mut().poll(&mut cx).is_pending());
        assert!(second.as_mut().poll(&mut cx).is_pending());
        assert_eq!(STARTS.with(|s| s.borrow().len()), 2);
        drop(first);
        assert_eq!(STARTS.with(|s| s.borrow().len()), 1);
        drop(second);
        assert!(STARTS.with(|s| s.borrow().is_empty()));
    }
}
