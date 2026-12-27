//! The Windows shell owns the popup, including bounds, capture, dismissal and keyboard navigation.
use super::*;

impl DesktopApp {
    pub(super) fn show_file_popup(
        &mut self,
        menu: Menu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        if let Some((owner, point)) = anchor(window) {
            let weak = cx.weak_entity();
            // TrackPopupMenu runs its own message loop. Release the GPUI event and
            // window borrows before entering it, then dispatch at most one action.
            window
                .spawn(cx, async move |cx| {
                    let Some(hwnd) =
                        winsafe::HWND::GetActiveWindow().filter(|h| h.ptr() as isize == owner)
                    else {
                        return;
                    };
                    let selection = track(&hwnd, point, &menu);
                    let _ = cx.update(|w, cx| {
                        let _ = weak.update(cx, |app, cx| match selection {
                            Ok(Some(i)) => {
                                if let Some(item) = menu.items.get(i).filter(|i| i.enabled) {
                                    (item.handler)(app, w, cx);
                                    cx.notify();
                                }
                            }
                            Ok(None) => {}
                            Err(_) => app.show_menu(menu, cx),
                        });
                    });
                })
                .detach();
            return;
        }
        #[cfg(not(windows))]
        let _ = window;
        self.show_menu(menu, cx);
    }
}

#[cfg(windows)]
fn anchor(window: &Window) -> Option<(isize, winsafe::POINT)> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    Some((handle.hwnd.get(), winsafe::GetCursorPos().ok()?))
}

#[cfg(windows)]
fn track(
    hwnd: &winsafe::HWND,
    point: winsafe::POINT,
    menu: &Menu,
) -> winsafe::SysResult<Option<usize>> {
    use winsafe::{co, BmpPtrStr, IdMenu, HMENU};
    let mut popup = HMENU::CreatePopupMenu()?;
    let result = (|| {
        for (i, item) in menu.items.iter().enumerate() {
            let flags = if item.enabled {
                co::MF::STRING
            } else {
                co::MF::STRING | co::MF::GRAYED
            };
            popup.AppendMenu(
                flags,
                IdMenu::Id((i + 1) as u16),
                BmpPtrStr::from_str(item.label),
            )?;
        }
        // A zero command can carry a stale last-error on cancellation. Never
        // redisplay the fallback menu after the user has dismissed this one.
        let selected = popup
            .TrackPopupMenu(
                co::TPM::RETURNCMD | co::TPM::NONOTIFY | co::TPM::RIGHTBUTTON | co::TPM::WORKAREA,
                point,
                hwnd,
            )
            .ok()
            .flatten()
            .and_then(|id| (id as usize).checked_sub(1));
        Ok(selected)
    })();
    let _ = popup.DestroyMenu();
    result
}
