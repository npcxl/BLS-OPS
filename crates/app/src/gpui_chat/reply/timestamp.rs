//! Local message time. Reveal the date and seconds around the existing label.
use super::*;
use chrono::{NaiveDate, NaiveDateTime};
use gpui::{Pixels, Window};
use std::time::Instant;

fn local(created: i64) -> Option<NaiveDateTime> {
    Local
        .timestamp_millis_opt(created)
        .single()
        .map(|v| v.naive_local())
}

fn labels(at: NaiveDateTime, today: NaiveDate) -> (&'static str, String) {
    let (prefix, short) = if at.date() == today {
        ("%Y/%m/%d ", "%H:%M")
    } else {
        ("%Y/", "%m/%d %H:%M")
    };
    (prefix, at.format(short).to_string())
}

pub(in crate::gpui_chat) fn clock(created: i64) -> String {
    local(created)
        .map(|at| labels(at, Local::now().date_naive()).1)
        .unwrap_or_default()
}

struct Reveal {
    hovered: bool,
    from: f32,
    start: Instant,
}

impl Reveal {
    fn progress(&self, now: Instant) -> f32 {
        let delta = now.saturating_duration_since(self.start).as_secs_f32() / 0.16;
        if self.hovered {
            (self.from + delta).min(1.)
        } else {
            (self.from - delta).max(0.)
        }
    }

    fn retarget(&mut self, hovered: bool, now: Instant) {
        self.from = self.progress(now);
        self.start = now;
        self.hovered = hovered;
    }
}

#[derive(IntoElement)]
pub(super) struct Stamp {
    pub id: MessageId,
    pub created: i64,
    pub size: Pixels,
    pub ink: gpui::Rgba,
}

impl RenderOnce for Stamp {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(at) = local(self.created) else {
            return div();
        };
        let (prefix, short) = labels(at, Local::now().date_naive());
        let state = window.use_keyed_state(format!("time-motion-{}", self.id), cx, |_, _| Reveal {
            hovered: false,
            from: 0.,
            start: Instant::now(),
        });
        let reveal = state.read(cx);
        let t = if cx.reduce_motion() {
            f32::from(reveal.hovered)
        } else {
            reveal.progress(Instant::now())
        };
        if t != f32::from(reveal.hovered) {
            window.request_animation_frame();
        }
        let mut row = div()
            .id(format!("time-{}", self.id))
            .flex()
            .flex_none()
            .whitespace_nowrap()
            .hover(|s| s.text_color(self.ink))
            .on_hover(move |hover, _, cx| {
                state.update(cx, |motion, cx| {
                    motion.retarget(*hover, Instant::now());
                    cx.notify();
                });
            });
        if t == 0. {
            row = row.child(short);
        } else {
            // Clip only the added parts. The hover target grows left from a fixed right edge.
            let ease = t * t * (3. - 2. * t);
            let part = |fmt: &str, right_align: bool| {
                let text: SharedString = at.format(fmt).to_string().into();
                div()
                    .flex()
                    .flex_none()
                    .when(t < 1., |d| {
                        let run = window.text_style().to_run(text.len());
                        let width = window
                            .text_system()
                            .shape_line(text.clone(), self.size, &[run], None)
                            .width;
                        d.w(width * ease)
                            .overflow_hidden()
                            .opacity(ease)
                            .when(right_align, |d| d.justify_end())
                    })
                    .child(div().flex_none().child(text))
            };
            row = row
                .child(part(prefix, true))
                .child(short)
                .child(part(":%S", false));
        }
        div().flex_none().child(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn hover_completes_today_and_older_labels_without_repeating_the_date() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        for (day, compact, full) in [
            (today, "08:07", "2026/01/01 08:07:06"),
            (
                today.pred_opt().unwrap(),
                "12/31 08:07",
                "2025/12/31 08:07:06",
            ),
        ] {
            let at = day.and_hms_opt(8, 7, 6).unwrap();
            let (prefix, short) = labels(at, today);
            assert_eq!(short, compact);
            assert_eq!(
                format!("{}{}{}", at.format(prefix), short, at.format(":%S")),
                full
            );
        }
        assert_eq!(clock(i64::MAX), "");
    }

    #[test]
    fn reversing_mid_hover_does_not_jump() {
        let start = Instant::now();
        let mut reveal = Reveal {
            hovered: false,
            from: 0.,
            start,
        };
        reveal.retarget(true, start);
        let mid = start + Duration::from_millis(80);
        assert_eq!(reveal.progress(mid), 0.5);
        reveal.retarget(false, mid);
        assert_eq!(reveal.progress(mid), 0.5);
        let end = mid + Duration::from_millis(200);
        assert_eq!(reveal.progress(end), 0.);
        reveal.retarget(true, end);
        assert_eq!(reveal.progress(end + Duration::from_millis(200)), 1.);
    }
}
