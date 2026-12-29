use super::{
    sent::{display_name, Picture},
    DesktopApp, Files, Part, MEDIA_LIMIT,
};
use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent,
    MouseMoveEvent, ScrollEvent, Window,
};
use rust_ops_common::ids::{MessageId, SessionId};
use rust_ops_ui::{icons::Icon, widgets::icon_button};
use std::collections::VecDeque;
use uuid::Uuid;

// Retain only a bounded set of the sanitized, encoded images sent to the model.
// Never re-open an attachment path or store the full image in chat history.
#[derive(Default)]
pub(crate) struct Pictures {
    recent: VecDeque<Cached>,
    pub(crate) active: Option<Preview>,
}

struct Cached {
    session: SessionId,
    message: MessageId,
    index: usize,
    photo: Picture,
}

fn original(files: &Files, index: usize) -> Option<&Picture> {
    match files.items.get(index)?.part()? {
        Part::Media {
            pictures: Some(pair),
            ..
        } => Some(&pair.full),
        _ => None,
    }
}

impl Pictures {
    pub(crate) fn remember(&mut self, session: SessionId, message: MessageId, files: &Files) {
        self.recent.retain(|item| item.message != message);
        for index in 0..files.items.len().min(super::MAX_FILES) {
            if let Some(photo) = original(files, index) {
                self.recent.push_back(Cached {
                    session,
                    message,
                    index,
                    photo: photo.clone(),
                });
            }
        }
        while self.recent.len() > 16
            || self
                .recent
                .iter()
                .map(|item| item.photo.image.bytes.len())
                .sum::<usize>()
                > MEDIA_LIMIT
        {
            self.recent.pop_front();
        }
    }

    pub(crate) fn forget(&mut self, session: SessionId) {
        self.recent.retain(|item| item.session != session);
    }

    pub(super) fn open(&mut self, preview: Preview) {
        self.active = Some(preview);
    }

    pub(crate) fn close(&mut self, cx: &mut gpui::App) -> bool {
        let Some(preview) = self.active.take() else {
            return false;
        };
        if !preview.thumbnail {
            gpui::ImageSource::from(preview.photo.image).remove_asset(cx);
        }
        true
    }
}

pub(crate) enum Source<'a> {
    Sent(MessageId, &'a Pictures),
    Queued(Uuid, &'a Files),
}

impl Source<'_> {
    pub(super) fn key(&self) -> String {
        match self {
            Self::Sent(id, _) => format!("sent-{id}"),
            Self::Queued(id, _) => format!("queued-{id}"),
        }
    }

    pub(super) fn preview(&self, index: usize, name: &str, thumb: &Picture) -> Preview {
        let full = match self {
            Self::Sent(id, pictures) => pictures
                .recent
                .iter()
                .find(|item| item.message == *id && item.index == index)
                .map(|item| &item.photo),
            Self::Queued(_, files) => original(files, index),
        };
        Preview {
            photo: full.unwrap_or(thumb).clone(),
            thumbnail: full.is_none(),
            name: name.to_owned(),
            zoom: 1.,
            offset: [0., 0.],
            drag: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Preview {
    photo: Picture,
    name: String,
    thumbnail: bool,
    zoom: f32,
    offset: [f32; 2],
    drag: Option<[f32; 2]>,
}

impl Preview {
    fn layout(&self, area: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        let w = self.photo.width as f32;
        let h = self.photo.height as f32;
        let scale = (area[0] / w).min(area[1] / h) * self.zoom;
        let size = [w * scale, h * scale];
        let limit = [
            (size[0] - area[0]).max(0.) / 2.,
            (size[1] - area[1]).max(0.) / 2.,
        ];
        (size, limit)
    }

    fn clamp_offset(&mut self, area: [f32; 2]) {
        let (_, limit) = self.layout(area);
        for (v, max) in self.offset.iter_mut().zip(limit) {
            *v = v.clamp(-max, max);
        }
    }

    fn magnify(&mut self, factor: f32, area: [f32; 2], anchor: [f32; 2]) {
        let old = self.zoom;
        self.zoom = (old * factor).clamp(1., 6.);
        for (v, pos) in self.offset.iter_mut().zip(anchor) {
            *v = pos + (*v - pos) * self.zoom / old;
        }
        self.clamp_offset(area);
    }
}

impl DesktopApp {
    pub(crate) fn render_picture(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let l = self.lang();
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let area = [(width - 48.).max(1.), (height - 100.).max(1.)];
        let view = self.workspace.pictures.active.as_mut()?;
        view.clamp_offset(area);
        let ([w, h], _) = view.layout(area);
        let [dx, dy] = view.offset;
        let fit = l.pick("适应窗口", "Fit");
        let mut toolbar = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(12.))
            .bg(p.content)
            .border_1()
            .border_color(p.line)
            .px(px(6.))
            .py(px(5.))
            .shadow_md();
        toolbar = toolbar
            .child(
                div()
                    .ml(px(6.))
                    .max_w(px(width * 0.25))
                    .truncate()
                    .text_size(p.text(12.))
                    .text_color(p.fg)
                    .child(display_name(&view.name, l).into_owned()),
            )
            .when(view.thumbnail, |el| {
                el.child(
                    div()
                        .text_color(p.fg_muted)
                        .text_size(p.text(11.))
                        .child(l.pick("仅缩略图", "Thumbnail only")),
                )
            });
        for (id, label, hint, factor) in [
            ("picture-less", "−", l.pick("缩小", "Zoom out"), 0.8),
            ("picture-fit", fit, fit, 0.),
            ("picture-more", "+", l.pick("放大", "Zoom in"), 1.25),
        ] {
            toolbar = toolbar.child(
                icon_button(&p)
                    .id(id)
                    .h(px(28.))
                    .min_w(px(28.))
                    .justify_center()
                    .aria_label(hint)
                    .tooltip(crate::gpui_chrome::hint(&p, hint))
                    .child(label)
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if let Some(view) = a.workspace.pictures.active.as_mut() {
                            view.magnify(factor, area, [0., 0.]);
                            cx.notify();
                        }
                    })),
            );
        }
        let close = l.pick("关闭 · Esc", "Close · Esc");
        toolbar = toolbar.child(
            icon_button(&p)
                .id("picture-close")
                .size(px(28.))
                .justify_center()
                .aria_label(close)
                .tooltip(crate::gpui_chrome::hint(&p, close))
                .child(Icon::Close.symbol(15., p.fg))
                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.close_file_dialog(false, cx))),
        );
        let photo = div()
            .id("picture-image")
            .absolute()
            .w(px(w))
            .h(px(h))
            .left(px((width - w) / 2. + dx))
            .top(px((height - 52. - h) / 2. + dy))
            // Keep the dialog hit-testable for wheel and drag events over the
            // image. Stop only the press so it cannot arm the backdrop click.
            .when(view.zoom > 1., |el| el.cursor(gpui::CursorStyle::OpenHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|a, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(view) = a.workspace.pictures.active.as_mut() {
                        view.drag = Some([e.position.x.into(), e.position.y.into()]);
                    }
                }),
            )
            .child(
                gpui::img(view.photo.image.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            );
        Some(
            div()
                .id("picture-dialog")
                .absolute()
                .inset_0()
                .occlude()
                .overflow_hidden()
                .track_focus(&self.file_focus)
                .bg(gpui::rgba(0x080a0ecc))
                .on_scroll(cx.listener(move |a, e: &ScrollEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(view) = a.workspace.pictures.active.as_mut() {
                        let dy = f32::from(e.delta.pixel_delta(px(30.)).y);
                        let anchor = [
                            f32::from(e.position.x) - width / 2.,
                            f32::from(e.position.y) - (height - 52.) / 2.,
                        ];
                        view.magnify((dy * 0.005).clamp(-0.5, 0.5).exp(), area, anchor);
                        cx.notify();
                    }
                }))
                .on_mouse_move(cx.listener(move |a, e: &MouseMoveEvent, _, cx| {
                    let Some(view) = a.workspace.pictures.active.as_mut() else {
                        return;
                    };
                    if e.pressed_button != Some(MouseButton::Left) {
                        view.drag = None;
                    } else if view.drag.is_some() && view.zoom > 1. {
                        let pos = [e.position.x.into(), e.position.y.into()];
                        if let Some(last) = view.drag.replace(pos) {
                            view.offset[0] += pos[0] - last[0];
                            view.offset[1] += pos[1] - last[1];
                            view.clamp_offset(area);
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|a, _, _, _| {
                        if let Some(view) = a.workspace.pictures.active.as_mut() {
                            view.drag = None;
                        }
                    }),
                )
                .child(div().id("picture-backdrop").absolute().inset_0().on_click(
                    cx.listener(|a, _: &ClickEvent, _, cx| a.close_file_dialog(false, cx)),
                ))
                .child(photo)
                .child(
                    div()
                        .absolute()
                        .bottom(px(14.))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(toolbar.occlude()),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::{input, Item, Origin, Route};
    use std::{io::Cursor, sync::Arc};

    fn fixture() -> (Files, Picture) {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(960, 480)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let files = Files {
            items: vec![Item {
                key: Uuid::new_v4(),
                name: "example.png".into(),
                route: Route::Chat,
                also: None,
                origin: Origin::Inline("nonexistent.png".into()),
                state: input::clipboard_image(bytes.get_ref()),
            }],
            ..Default::default()
        };
        let persisted = files.sent_previews();
        let thumb = Picture {
            image: Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                persisted[0].png.clone(),
            )),
            width: 320,
            height: 160,
        };
        (files, thumb)
    }

    #[test]
    fn only_the_matching_message_and_attachment_use_full_resolution() {
        let (files, thumb) = fixture();
        let id = MessageId::new();
        let session = SessionId::new();
        let mut pictures = Pictures::default();
        assert_eq!(
            image::load_from_memory(&thumb.image.bytes).unwrap().width(),
            320
        );
        assert_eq!(
            Source::Queued(Uuid::new_v4(), &files)
                .preview(0, "img", &thumb)
                .photo
                .width,
            960
        );
        pictures.remember(session, id, &files);
        let source = Source::Sent(id, &pictures);
        let preview = source.preview(0, "img", &thumb);
        assert!(!preview.thumbnail);
        assert_eq!(
            image::load_from_memory(&preview.photo.image.bytes)
                .unwrap()
                .width(),
            960
        );
        assert!(source.preview(1, "img", &thumb).thumbnail);
        assert!(
            Source::Sent(MessageId::new(), &pictures)
                .preview(0, "img", &thumb)
                .thumbnail
        );
        pictures.forget(session);
        assert!(
            Source::Sent(id, &pictures)
                .preview(0, "img", &thumb)
                .thumbnail
        );
    }

    #[test]
    fn evicted_history_still_opens_and_zoom_preserves_ratio_and_bounds() {
        let (files, thumb) = fixture();
        let mut pictures = Pictures::default();
        let session = SessionId::new();
        let id = MessageId::new();
        pictures.remember(session, id, &files);
        for _ in 0..16 {
            pictures.remember(session, MessageId::new(), &files);
        }
        assert_eq!(pictures.recent.len(), 16);
        let mut view = Source::Sent(id, &pictures).preview(0, "img", &thumb);
        assert!(view.thumbnail);
        let area = [800., 600.];
        assert_eq!(view.layout(area).0, [800., 400.]);
        view.magnify(2., area, [150., 50.]);
        assert_eq!(view.offset, [-150., -50.]);
        view.offset = [3000., -3000.];
        view.clamp_offset(area);
        assert_eq!(view.offset, [400., -100.]);
        view.magnify(10., area, [0., 0.]);
        assert_eq!(view.zoom, 6.);
        view.magnify(0., area, [0., 0.]);
        assert_eq!(view.offset, [0., 0.]);
        assert_eq!(view.zoom, 1.);
    }
}
