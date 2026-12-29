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
    format!("screenshot-{}.{ext}", &key.simple().to_string()[..8])
}

pub(super) struct Staged {
    pub(super) path: PathBuf,
    _dir: tempfile::TempDir,
}

// The name is generated from a UUID and the clipboard image format. A plain
// model request should never write the user's screenshot to a temporary file.
fn stage_image(name: &str, data: &Image) -> std::io::Result<Staged> {
    let dir = tempfile::Builder::new().prefix("bls-paste-").tempdir()?;
    let path = dir.path().join(name);
    let mut file = std::fs::File::create_new(&path)?;
    std::io::Write::write_all(&mut file, &data.bytes)?;
    Ok(Staged { path, _dir: dir })
}

pub(super) fn prepare(image: &Image, name: &str, route: Route) -> (FileState, Option<Staged>) {
    let state = if route == Route::Server {
        FileState::Local(image.bytes.len() as u64)
    } else {
        input::clipboard_image(&image.bytes)
    };
    if route == Route::Chat || matches!(state, FileState::Error(_)) {
        return (state, None);
    }
    match stage_image(name, image) {
        Ok(staged) => (state, Some(staged)),
        Err(_) => (FileState::Error("暂存上传图片失败，请重试。".into()), None),
    }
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
            PasteAttachment::Paths(paths) => app.attach_paths(id, paths.clone(), false, cx),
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
                        route: Route::Chat,
                        also: None,
                        origin: Origin::Clipboard {
                            image: image.clone(),
                            staged: None,
                        },
                        state: FileState::Reading,
                    });
                cx.notify();
                app.load_item(id, key, cx);
            }
        }
    }
}

#[test]
fn pasted_image_stays_in_memory_until_server_is_chosen() {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(5, 3)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let img = Image {
        format: ImageFormat::Png,
        bytes: bytes.into_inner(),
        id: 42,
    };
    let name = image_name(Uuid::new_v4(), img.format);
    let (model, none) = prepare(&img, &name, Route::Chat);
    assert!(matches!(model, FileState::Model(Part::Media { .. })));
    assert!(none.is_none());
    for route in [Route::Both, Route::Server] {
        let (state, staged) = prepare(&img, &name, route);
        assert_eq!(matches!(state, FileState::Model(_)), route == Route::Both);
        let staged = staged.unwrap();
        let path = staged.path.clone();
        assert_eq!(path.file_name().unwrap().to_string_lossy(), name);
        assert_eq!(std::fs::read(&path).unwrap(), img.bytes);
        drop(staged);
        assert!(!path.exists());
    }
}
