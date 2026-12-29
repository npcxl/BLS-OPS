//! Only small thumbnails persist. Never open paths or fetch URLs found in a transcript.
use super::{Files, Part};
use gpui::{div, prelude::*, px, Div, ObjectFit};
use rust_ops_storage::workspaces::Preview;
use rust_ops_ui::theme::{Language, OpsPalette};
use std::{borrow::Cow, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Picture {
    pub image: Arc<gpui::Image>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Sent {
    name: String,
    thumb: Option<Picture>,
}
pub(crate) type Snapshot = Arc<Vec<Sent>>;

pub(crate) fn is_generated_image_name(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if !matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "bmp" | "jpg" | "jpeg" | "webp" | "gif" | "tiff"
    ) {
        return false;
    }
    let Some(id) = stem
        .strip_prefix("clipboard-")
        .or_else(|| stem.strip_prefix("screenshot-"))
    else {
        return false;
    };
    (6..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

pub(crate) fn display_name<'a>(name: &'a str, l: Language) -> Cow<'a, str> {
    if is_generated_image_name(name) {
        Cow::Borrowed(l.pick("截图", "Screenshot"))
    } else {
        Cow::Borrowed(name)
    }
}

impl Files {
    pub(crate) fn sent_previews(&self) -> Vec<Preview> {
        self.items
            .iter()
            .take(8)
            .map(|item| {
                let png = match item.part() {
                    Some(Part::Media {
                        pictures: Some(pictures),
                        ..
                    }) if pictures.thumbnail.bytes.len() <= 65536 => {
                        pictures.thumbnail.bytes.clone()
                    }
                    _ => vec![],
                };
                Preview {
                    name: rust_ops_common::opskey::mask(&item.name)
                        .chars()
                        .take(240)
                        .collect(),
                    png,
                }
            })
            .collect()
    }
}
pub(crate) fn snapshot(items: &[Preview]) -> Snapshot {
    Arc::new(
        items
            .iter()
            .map(|p| {
                let thumb = if p.png.len() <= 65536 && p.png.starts_with(b"\x89PNG\r\n\x1a\n") {
                    image::ImageReader::with_format(
                        std::io::Cursor::new(&p.png),
                        image::ImageFormat::Png,
                    )
                    .into_dimensions()
                    .ok()
                    .filter(|&(w, h)| (1..=512).contains(&w) && (1..=512).contains(&h))
                    .map(|(width, height)| Picture {
                        image: Arc::new(gpui::Image::from_bytes(
                            gpui::ImageFormat::Png,
                            p.png.clone(),
                        )),
                        width,
                        height,
                    })
                } else {
                    None
                };
                Sent {
                    name: p.name.clone(),
                    thumb,
                }
            })
            .collect(),
    )
}

fn split_marker(rest: &str) -> Option<(&str, &str)> {
    for sep in ["\n\n[本轮对话附件 · ", "\n[本轮对话附件 · "] {
        if let Some((body, last)) = rest.rsplit_once(sep) {
            if let Some(name) = last
                .strip_suffix(']')
                .filter(|s| !s.is_empty() && s.len() <= 1024 && !s.contains(['\r', '\n']))
            {
                return Some((body, name));
            }
        }
    }
    if let Some(last) = rest.strip_prefix("[本轮对话附件 · ") {
        if let Some(name) = last
            .strip_suffix(']')
            .filter(|s| !s.is_empty() && s.len() <= 1024 && !s.contains(['\r', '\n']))
        {
            return Some(("", name));
        }
    }
    None
}

fn extract(text: &str) -> (String, Vec<String>) {
    if let Some((body, rest)) = rust_ops_ai::message_file::unpack(text) {
        let (extra, names) = extract_attachments(rest);
        return (format!("{body}{extra}"), names);
    }
    extract_attachments(text)
}

fn extract_attachments(text: &str) -> (String, Vec<String>) {
    let mut names = Vec::new();
    let mut rest = text.trim_end();
    // Legacy dual-route messages emitted remote paths right after media markers.
    let mut trailing_paths = Vec::new();
    while let Some((head, path)) = rest.rsplit_once("\n\n服务器附件路径 ") {
        if path.is_empty() || path.contains(['\r', '\n']) {
            break;
        }
        trailing_paths.push(path);
        rest = head.trim_end();
        if trailing_paths.len() == 8 {
            break;
        }
    }
    trailing_paths.reverse();
    while let Some((body, name)) = split_marker(rest) {
        names.push(name.to_owned());
        rest = body;
        if names.len() == 8 {
            break;
        }
    }
    names.reverse();
    let mut cleaned = rest.to_owned();
    if names.is_empty() && !trailing_paths.is_empty() {
        return (text.to_owned(), names);
    }
    for path in trailing_paths {
        if !cleaned.is_empty() {
            cleaned.push_str("\n\n");
        }
        cleaned.push_str("服务器附件路径 ");
        cleaned.push_str(path);
    }
    (cleaned, names)
}

pub(crate) fn clean_text(text: &str) -> String {
    extract(text).0
}

pub(crate) fn render(
    text: &str,
    previews: &[Sent],
    p: &OpsPalette,
    l: Language,
    source: Option<(
        gpui::WeakEntity<super::DesktopApp>,
        super::viewer::Source<'_>,
    )>,
) -> (Option<String>, Option<Div>) {
    let (body, names) = extract(text);
    let fallback: Vec<_> = names
        .into_iter()
        .map(|name| Sent { name, thumb: None })
        .collect();
    let list = if previews.is_empty() {
        &fallback[..]
    } else {
        previews
    };
    if list.is_empty() {
        return (Some(body), None);
    }
    let only_images = list.iter().all(|item| item.thumb.is_some());
    let display_body = if body.trim().is_empty() {
        if only_images {
            None
        } else {
            Some(format!(
                "{} {}",
                list.len(),
                l.pick(
                    "个附件",
                    if list.len() == 1 {
                        "attachment"
                    } else {
                        "attachments"
                    }
                )
            ))
        }
    } else {
        Some(body)
    };
    let mut row = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(6.))
        .max_w(gpui::relative(0.82))
        .pb(px(3.));
    for (index, item) in list.iter().enumerate() {
        if let Some(thumb) = &item.thumb {
            let (tw, th) = (thumb.width.max(1) as f32, thumb.height.max(1) as f32);
            let factor = (240. / tw).min(160. / th).min(2.0);
            let w = (tw * factor).clamp(52., 240.);
            let h = (th * factor).clamp(44., 160.);
            row = row.child(
                div()
                    .id(format!(
                        "image-{}-{index}",
                        source.as_ref().map(|(_, s)| s.key()).unwrap_or_default()
                    ))
                    .when_some(source.as_ref(), |el, (owner, source)| {
                        let owner = owner.clone();
                        let photo = source.preview(index, &item.name, thumb);
                        let label = l.pick("放大查看", "View larger");
                        el.cursor_pointer()
                            .role(gpui::Role::Button)
                            .aria_label(label)
                            .tooltip(crate::gpui_chrome::hint(p, label))
                            .hover(|s| s.border_color(p.fg_muted))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = owner.update(cx, |app, cx| {
                                    app.workspace.pictures.open(photo.clone());
                                    cx.notify();
                                });
                            })
                    })
                    .w(p.text(w))
                    .h(p.text(h))
                    .rounded(px(10.))
                    .overflow_hidden()
                    .bg(p.surface1)
                    .border_1()
                    .border_color(p.line)
                    .child(
                        gpui::img(thumb.image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        } else {
            let label = display_name(&item.name, l).into_owned();
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w(px(0.))
                    .max_w(p.text(210.))
                    .px(px(9.))
                    .py(px(5.))
                    .bg(p.surface1)
                    .border_1()
                    .border_color(p.line)
                    .rounded(px(8.))
                    .child(crate::file_icons::file(
                        &item.name,
                        18. * p.scale,
                        p.fg_muted,
                    ))
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(p.text(12.))
                            .child(label),
                    ),
            );
        }
    }
    (display_body, Some(row))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_file_edits_round_trip_without_losing_whitespace_or_literal_markers() {
        let body = format!(
            "  {}\r\n\n[本轮对话附件 · example.png]\n  ",
            "文".repeat(2001)
        );
        let message = rust_ops_ai::message_file::pack(body.clone());
        assert_eq!(clean_text(&message), body);
        assert_eq!(
            extract(&(message + "\n\n[本轮对话附件 · photo.png]")),
            (body, vec!["photo.png".to_owned()])
        );
    }

    #[test]
    fn sent_media_keeps_order_without_opening_paths() {
        let (body, items) = extract("查看\n\n[本轮对话附件 · a.png]\n\n[本轮对话附件 · b.pdf]");
        assert_eq!(body, "查看");
        assert_eq!(items, ["a.png", "b.pdf"]);
        let (both_body, both_items) = extract(
            "看下\n\n[本轮对话附件 · clipboard-cd686e981ca8.bmp]\n\n服务器附件路径 /tmp/a.bmp",
        );
        assert_eq!(both_body, "看下\n\n服务器附件路径 /tmp/a.bmp");
        assert_eq!(both_items, ["clipboard-cd686e981ca8.bmp"]);
        assert_eq!(
            extract("\n\n[本轮对话附件 · clipboard-cd686e981ca8.bmp]"),
            (String::new(), vec!["clipboard-cd686e981ca8.bmp".into()])
        );
        assert_eq!(
            display_name("clipboard-cd686e981ca8.bmp", Language::Zh),
            "截图"
        );
        assert_eq!(
            display_name("screenshot-1234abcd.png", Language::En),
            "Screenshot"
        );
        assert_eq!(
            display_name("clipboard-notes.txt", Language::Zh),
            "clipboard-notes.txt"
        );
        assert_eq!(display_name("diagram.png", Language::Zh), "diagram.png");
        assert!(extract("示例\n\n[本轮对话附件 · a.png]\n后文").1.is_empty());
        assert!(snapshot(&[Preview {
            name: "a.png".into(),
            png: vec![0; 20]
        }])[0]
            .thumb
            .is_none());

        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(320, 180)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let snap = snapshot(&[Preview {
            name: "screenshot-abcdef01.png".into(),
            png: png.into_inner(),
        }]);
        assert!(snap[0]
            .thumb
            .as_ref()
            .is_some_and(|t| t.width == 320 && t.height == 180));
        let p = OpsPalette::light();
        let (body, view) = render(
            "\n\n[本轮对话附件 · screenshot-abcdef01.png]",
            &snap,
            &p,
            Language::Zh,
            None,
        );
        assert!(body.is_none() && view.is_some());
    }
}
