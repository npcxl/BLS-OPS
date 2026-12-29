//! One non-activating Work popup. It never receives message text, credentials,
//! task titles or commands. Only the main window can resolve a destination.
use super::*;
use gpui::{
    point, size, App, Bounds, DisplayId, Pixels, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};
use rust_ops_ui::theme::OpsPalette;

mod view;

const MAX_WAITING: usize = 32;
const MAX_AGE: Duration = Duration::from_secs(20);
const DURATIONS: [u8; 3] = [4, 6, 10];

#[derive(Default)]
pub(super) struct Slot {
    display: Option<DisplayId>,
    window: Option<WindowHandle<Card>>,
    opening: Option<gpui::Entity<Card>>,
}

#[derive(Clone, Copy)]
struct Alert {
    target: Destination,
    level: NoticeLevel,
    test: bool,
    created: Instant,
    time: chrono::NaiveTime,
}

impl Alert {
    fn new(target: Destination, level: NoticeLevel, test: bool) -> Self {
        Self {
            target,
            level,
            test,
            created: Instant::now(),
            time: chrono::Local::now().time(),
        }
    }

    fn live(self, app: &DesktopApp) -> bool {
        if self.test {
            return true;
        }
        let ui = &app.config.ui;
        let state = &app.workspace.notices;
        ui.desktop_notifications
            && self.target.allowed(ui, self.level)
            && (state.hidden || (state.inactive && self.target.decision()))
            && match self.target {
                Destination::Approval(session, turn, id) => app
                    .workspace
                    .native
                    .approvals
                    .pending_reviews()
                    .any(|identity| identity == (session, turn, id)),
                _ => true,
            }
    }
}

// A new task must not change the destination under the cursor.
struct Queue {
    current: Alert,
    waiting: VecDeque<Alert>,
    remaining: Duration,
    running_since: Option<Instant>,
}

fn duration(ui: &UiConfig) -> Duration {
    let seconds = ui.desktop_notice_seconds;
    Duration::from_secs(if DURATIONS.contains(&seconds) {
        seconds.into()
    } else {
        6
    })
}

impl Queue {
    fn new(alert: Alert, duration: Duration) -> Self {
        Self {
            current: alert,
            waiting: VecDeque::new(),
            remaining: duration,
            running_since: Some(alert.created),
        }
    }

    fn enqueue(&mut self, alert: Alert) {
        let duplicate = |other: &Alert| {
            other.target == alert.target && other.level == alert.level && other.test == alert.test
        };
        if duplicate(&self.current) || self.waiting.iter().any(duplicate) {
            return;
        }
        if self.waiting.len() >= MAX_WAITING {
            // Keep decisions ahead of ordinary completion notices.
            if let Some(i) = self.waiting.iter().position(|a| !a.target.decision()) {
                self.waiting.remove(i);
            } else {
                return;
            }
        }
        if alert.target.decision() {
            let index = self.waiting.partition_point(|item| item.target.decision());
            self.waiting.insert(index, alert);
        } else {
            self.waiting.push_back(alert);
        }
    }

    fn hover(&mut self, over: bool, now: Instant) {
        if over {
            if let Some(start) = self.running_since.take() {
                self.remaining = self
                    .remaining
                    .saturating_sub(now.saturating_duration_since(start));
            }
        } else {
            self.running_since.get_or_insert(now);
        }
    }

    fn expired(&self, now: Instant) -> bool {
        self.running_since
            .is_some_and(|start| now.saturating_duration_since(start) >= self.remaining)
    }

    fn advance(&mut self, now: Instant, duration: Duration) -> bool {
        while let Some(alert) = self.waiting.pop_front() {
            if now.saturating_duration_since(alert.created) < MAX_AGE {
                self.current = alert;
                self.remaining = duration;
                self.running_since = Some(now);
                return true;
            }
        }
        false
    }
}

struct Card {
    queue: Queue,
    p: OpsPalette,
    lang: Language,
    compact: bool,
    sound: bool,
    duration: Duration,
    activate: Box<dyn Fn(Destination)>,
    serial: usize,
}

impl Card {
    fn enqueue(&mut self, alert: Alert, cx: &mut Context<Self>) {
        let count = self.queue.waiting.len();
        self.queue.enqueue(alert);
        if self.queue.waiting.len() != count {
            cx.notify();
        }
    }

    fn chime(&self) {
        if self.sound {
            let _ = winsafe::MessageBeep(winsafe::co::MBP::INFORMATION);
        }
    }

    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.queue.advance(Instant::now(), self.duration) {
            self.queue.hover(w.is_window_hovered(), Instant::now());
            self.serial = self.serial.wrapping_add(1);
            self.chime();
            cx.notify();
        } else {
            w.remove_window();
        }
    }
}

fn placement(work: Bounds<Pixels>, scale: f32, compact: bool) -> Bounds<Pixels> {
    let inset = px(16.);
    let size = size(
        (px(360.) * scale).min(work.size.width),
        (px(if compact { 56. } else { 104. }) * scale).min(work.size.height),
    );
    Bounds::new(
        point(
            (work.right() - inset - size.width).max(work.left()),
            (work.bottom() - inset - size.height).max(work.top()),
        ),
        size,
    )
}

impl Slot {
    fn close(&mut self, cx: &mut App) {
        self.opening = None;
        if let Some(handle) = self.window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
}

impl DesktopApp {
    pub(super) fn watch_desktop_notices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.notices.desktop.display = window.display(cx).map(|d| d.id());
        cx.observe_window_bounds(window, |app, w, cx| {
            if !app.workspace.notices.hidden {
                app.workspace.notices.desktop.display = w.display(cx).map(|d| d.id());
            }
        })
        .detach();
        cx.on_release(|app, cx| app.workspace.notices.desktop.close(cx))
            .detach();
    }

    // An approval that arrived in the foreground may still need attention
    // when the user minimizes Work. Do not republish it to the event bus.
    pub(super) fn remind_pending_reviews(&mut self, cx: &mut Context<Self>) {
        let ui = &self.config.ui;
        if !ui.desktop_notifications || ui.work.quiet_review {
            return;
        }
        let pending = self
            .workspace
            .native
            .approvals
            .pending_reviews()
            .take(MAX_WAITING + 1)
            .collect::<Vec<_>>();
        for (session, run, step) in pending {
            self.desktop_alert(
                NoticeLevel::Warning,
                false,
                Destination::Approval(session, run, step),
                cx,
            );
        }
    }

    // Reuse the Work heartbeat, including when the main window is in the tray.
    pub(crate) fn poll_desktop_notices(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.workspace.notices.desktop.window else {
            return;
        };
        if handle
            .update(cx, |card, window, cx| {
                let count = card.queue.waiting.len();
                card.queue
                    .waiting
                    .retain(|entry| entry.live(self) && entry.created.elapsed() < MAX_AGE);
                if count != card.queue.waiting.len() {
                    cx.notify();
                }
                card.sound = !self.config.ui.mute_notifications;
                let now = Instant::now();
                card.queue.hover(window.is_window_hovered(), now);
                if !card.queue.current.live(self) || card.queue.expired(now) {
                    card.dismiss(window, cx);
                }
            })
            .is_err()
        {
            self.workspace.notices.desktop.window = None;
        }
    }

    pub(super) fn desktop_alert(
        &mut self,
        level: NoticeLevel,
        test: bool,
        target: Destination,
        cx: &mut Context<Self>,
    ) {
        let alert = Alert::new(target, level, test);
        if self.exit_prepared || !alert.live(self) {
            return;
        }
        let slot = &mut self.workspace.notices.desktop;
        if test {
            slot.close(cx);
        } else if let Some(card) = &slot.opening {
            card.update(cx, |card, cx| card.enqueue(alert, cx));
            return;
        } else if let Some(handle) = slot.window {
            if handle
                .update(cx, |card, _, cx| card.enqueue(alert, cx))
                .is_ok()
            {
                return;
            }
        }
        let display = cx
            .displays()
            .into_iter()
            .find(|d| Some(d.id()) == slot.display)
            .or_else(|| cx.primary_display());
        let (Some(display), Some(tray)) = (display, &self.tray) else {
            self.workspace.notices.delivery_error = true;
            cx.notify();
            return;
        };
        let p = self.palette();
        let compact = self.config.ui.compact_desktop_notices;
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(placement(
                display.visible_bounds(),
                p.scale,
                compact,
            ))),
            display_id: Some(display.id()),
            kind: WindowKind::PopUp,
            titlebar: None,
            focus: false,
            show: true,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let duration = duration(&self.config.ui);
        let card = Card {
            queue: Queue::new(alert, duration),
            p,
            compact,
            duration,
            lang: self.lang(),
            activate: Box::new(tray.notification_callback()),
            sound: !self.config.ui.mute_notifications,
            serial: 0,
        };
        // Opening a GPUI window is asynchronous. Queue bursts against its
        // exact entity until it is mounted; a superseded preview must not win.
        let opening = cx.new(|_| card);
        self.workspace.notices.desktop.opening = Some(opening.clone());
        let id = opening.entity_id();
        let task = cx.open_window(opts, move |_, _| opening);
        cx.spawn(async move |owner, cx| {
            let handle = task.await.ok();
            let kept = owner
                .update(cx, |app, cx| {
                    let state = &mut app.workspace.notices;
                    if state.desktop.opening.as_ref().map(|e| e.entity_id()) != Some(id) {
                        return false;
                    }
                    state.desktop.opening = None;
                    state.delivery_error = handle.is_none();
                    state.desktop.window = handle;
                    cx.notify();
                    if let Some(window) = handle {
                        let _ = window.update(cx, |card, w, cx| {
                            if card.queue.current.live(app) {
                                let now = Instant::now();
                                card.queue.running_since = Some(now);
                                card.queue.hover(w.is_window_hovered(), now);
                                card.chime();
                            } else {
                                card.dismiss(w, cx);
                            }
                        });
                    } else {
                        log::warn!("Airlock desktop notification window unavailable");
                    }
                    true
                })
                .unwrap_or(false);
            if !kept {
                if let Some(window) = handle {
                    let _ = window.update(cx, |_, w, _| w.remove_window());
                }
            }
        })
        .detach();
    }

    pub(super) fn desktop_notice_options(&self, cx: &mut Context<Self>) -> Div {
        let l = self.lang();
        let p = self.palette();
        let ui = &self.config.ui;
        let selected = duration(ui).as_secs();
        let compact = ui.compact_desktop_notices;
        let mut row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(5.))
            .py(px(6.));
        for (index, label) in [l.pick("标准", "Standard"), l.pick("紧凑", "Compact")]
            .into_iter()
            .enumerate()
        {
            let use_compact = index == 1;
            row = row.child(
                button(
                    &p,
                    if use_compact == compact {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                )
                .id(("notice-style", index))
                .child(label)
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                    app.config.ui.compact_desktop_notices = use_compact;
                    app.persist_config();
                    cx.notify();
                })),
            );
        }
        row = row.child(
            div()
                .ml(px(10.))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child(l.pick("停留时间", "Duration")),
        );
        for n in DURATIONS {
            row = row.child(
                button(
                    &p,
                    if u64::from(n) == selected {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                )
                .id(("notice-duration", usize::from(n)))
                .child(format!("{n} s"))
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                    app.config.ui.desktop_notice_seconds = n;
                    app.persist_config();
                    cx.notify();
                })),
            );
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::ids::{MessageId, SessionId, ToolCallId};

    fn reply() -> Alert {
        Alert::new(
            Destination::Reply(SessionId::new(), MessageId::new()),
            NoticeLevel::Success,
            false,
        )
    }

    #[test]
    fn hover_preserves_remaining_time_and_never_changes_click_target() {
        let first = reply();
        let start = first.created;
        let mut q = Queue::new(first, Duration::from_secs(6));
        q.hover(true, start + Duration::from_secs(2));
        let next = reply();
        q.enqueue(next);
        q.enqueue(next);
        assert_eq!(q.waiting.len(), 1);
        assert_eq!(q.current.target, first.target);
        let leave = start + Duration::from_secs(10);
        assert!(!q.expired(leave));
        q.hover(false, leave);
        assert!(!q.expired(leave + Duration::from_secs(3)));
        assert!(q.expired(leave + Duration::from_secs(4)));
        assert!(q.advance(leave, Duration::from_secs(6)));
        assert_eq!(q.current.target, next.target);
        assert!(!q.expired(leave + Duration::from_secs(5)));
    }

    #[test]
    fn distinct_decisions_have_priority_and_expired_entries_do_not_replay() {
        let current = reply();
        let mut q = Queue::new(current, Duration::from_secs(6));
        for _ in 0..MAX_WAITING + 5 {
            q.enqueue(reply());
        }
        let session = SessionId::new();
        let run = MessageId::new();
        let a = Alert::new(
            Destination::Approval(session, run, ToolCallId::new()),
            NoticeLevel::Warning,
            false,
        );
        let b = Alert::new(
            Destination::Approval(session, run, ToolCallId::new()),
            NoticeLevel::Warning,
            false,
        );
        q.enqueue(a);
        q.enqueue(b);
        assert_eq!(q.waiting.len(), MAX_WAITING);
        assert_eq!(q.current.target, current.target);
        assert!(q.advance(b.created, Duration::from_secs(6)));
        assert_eq!(q.current.target, a.target);
        assert!(q.advance(b.created, Duration::from_secs(6)));
        assert_eq!(q.current.target, b.target);
        assert!(!q.advance(b.created + MAX_AGE, Duration::from_secs(6)));
    }

    #[test]
    fn fits_scaled_and_negative_monitor_work_areas_in_both_styles() {
        for (x, y, width, height) in [
            (-1440., -80., 1440., 750.),
            (0., 0., 320., 480.),
            (1920., 0., 1280., 680.),
        ] {
            let work = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
            for scale in [0.85, 1., 1.35] {
                for compact in [true, false] {
                    let rect = placement(work, scale, compact);
                    assert!(rect.left() >= work.left() && rect.top() >= work.top());
                    assert!(rect.right() <= work.right() && rect.bottom() <= work.bottom());
                    assert_eq!(rect.bottom(), work.bottom() - px(16.));
                }
            }
        }
    }

    #[test]
    fn old_settings_and_invalid_duration_use_six_seconds() {
        let mut ui: UiConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(duration(&ui).as_secs(), 6);
        assert!(!ui.compact_desktop_notices);
        ui.desktop_notice_seconds = 0;
        assert_eq!(duration(&ui).as_secs(), 6);
        ui.desktop_notice_seconds = 10;
        ui.compact_desktop_notices = true;
        let saved: UiConfig = serde_json::from_value(serde_json::to_value(ui).unwrap()).unwrap();
        assert_eq!(duration(&saved).as_secs(), 10);
        assert!(saved.compact_desktop_notices);
    }
}
