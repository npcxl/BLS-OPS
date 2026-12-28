use super::*;
use gpui::{Image, ImageFormat};
use rust_ops_ui::text_area::PasteAttachment;

const MAX_IMAGE: usize = 32 * 1024 * 1024;

fn image_name(key: Uuid, format: ImageFormat) -> String {
    let ext = match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Png => "png",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Svg => "svg",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    };
    format!("clipboard-{}.{ext}", &key.simple().to_string()[..12])
}

fn stage_image(key: Uuid, data: &Image) -> std::io::Result<Origin> {
    let dir = tempfile::Builder::new().prefix("bls-paste-").tempdir()?;
    let path = dir.path().join(image_name(key, data.format));
    std::fs::write(&path, &data.bytes)?;
    Ok(Origin::Clipboard { path, _dir: dir })
}

impl DesktopApp {
    pub(crate) fn subscribe_paste(&mut self, cx: &mut Context<Self>) {
        cx.subscribe(&self.composer, Self::receive_paste).detach();
    }
    fn receive_paste(
        app: &mut Self,
        _: gpui::Entity<rust_ops_ui::text_area::TextArea>,
        event: &PasteAttachment,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = app.chat.current_session else {
            return;
        };
        if app.workspace.loading.is_some()
            || app.settings_open
            || app.workspace.picker.is_some()
            || app.workspace.native.page.is_some()
        {
            return;
        }
        match event {
            PasteAttachment::Paths(paths) => app.attach_paths(id, paths.clone(), true, cx),
            PasteAttachment::Image(image) => {
                if image.bytes.is_empty() || image.bytes.len() > MAX_IMAGE {
                    app.notify_error(app.lang().pick(
                        "剪贴板图片为空或超过 32 MiB，请改用文件附件。",
                        "Clipboard image is empty or larger than 32 MiB. Attach a file instead.",
                    ));
                    return;
                }
                if app
                    .workspace
                    .attachments
                    .get(&id)
                    .is_some_and(|list| list.items.len() >= MAX_FILES)
                {
                    app.notify_error(app.lang().pick(
                        "每次最多添加 8 个附件。",
                        "Attach up to eight files at a time.",
                    ));
                    return;
                }
                let key = Uuid::new_v4();
                app.cancel_send_intent(id);
                app.workspace.error = None;
                app.workspace
                    .attachments
                    .entry(id)
                    .or_default()
                    .items
                    .push(Item {
                        key,
                        name: image_name(key, image.format),
                        origin: Origin::PreparingImage,
                        state: FileState::Reading,
                    });
                cx.notify();
                let data = image.clone();
                run_background(
                    cx,
                    async move {
                        stage_image(key, &data).map(|origin| (origin, data.bytes.len() as u64))
                    },
                    move |a, result, _| {
                        let Some(item) = a
                            .workspace
                            .attachments
                            .get_mut(&id)
                            .and_then(|list| list.items.iter_mut().find(|i| i.key == key))
                        else {
                            return;
                        };
                        match result {
                            Ok((origin, size)) => {
                                item.origin = origin;
                                item.state = FileState::Local(size);
                            }
                            Err(_) => {
                                item.state =
                                    FileState::Error("暂存图片失败，请移除后重新粘贴。".into())
                            }
                        }
                    },
                );
            }
        }
    }
}

#[test]
fn pasted_image_is_a_local_attachment_and_removed_with_its_owner() {
    let img = Image {
        format: ImageFormat::Png,
        bytes: vec![137, 80, 78, 71],
        id: 42,
    };
    let origin = stage_image(Uuid::new_v4(), &img).unwrap();
    let path = origin.local().unwrap().clone();
    assert_eq!(path.extension().unwrap(), "png");
    assert_eq!(std::fs::read(&path).unwrap(), img.bytes);
    drop(origin);
    assert!(!path.exists());
}
