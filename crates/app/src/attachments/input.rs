//! Prepare the local snapshot on a worker. An unsupported model input must never
//! silently become an upload (and an explicit upload must never become model data).
use super::*;
use image::{ImageFormat, ImageReader};
use rust_ops_ai::ModelFile;
use rust_ops_ui::theme::Language;
use std::{
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

const FILE_LIMIT: usize = 12 * 1024 * 1024;
pub(super) const MEDIA_LIMIT: usize = 20 * 1024 * 1024;
const MAX_PIXELS: u64 = 24_000_000;

pub(super) enum Part {
    Text(String),
    Media {
        file: ModelFile,
        pictures: Option<Pictures>,
        original_size: u64,
    },
}

pub(super) struct Pictures {
    pub thumbnail: Arc<gpui::Image>,
    pub full: sent::Picture,
}

impl Part {
    pub(super) fn original_size(&self) -> u64 {
        match self {
            Self::Text(text) => text.len() as u64,
            Self::Media { original_size, .. } => *original_size,
        }
    }

    pub(super) fn budget(&self) -> (usize, usize) {
        match self {
            Self::Text(text) => (text.len(), 0),
            Self::Media { file, .. } => (0, file.size()),
        }
    }
}

pub(super) fn inspect(path: &Path, lang: Language, upload: bool) -> FileState {
    match inspect_file(path, lang, upload) {
        Ok(state) => state,
        Err(reason) => FileState::Error(reason.to_owned()),
    }
}

fn inspect_file(path: &Path, lang: Language, upload: bool) -> Result<FileState, &'static str> {
    let meta = path.symlink_metadata().map_err(|_| "文件无法访问")?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("请选择非空普通文件");
    }
    let filename = path.file_name().unwrap_or_default().to_string_lossy();
    let name = filename.to_lowercase();
    if matches!(
        name.as_str(),
        "id_rsa" | "id_ed25519" | "id_ecdsa" | ".env" | ".netrc"
    ) || [".pem", ".key", ".pfx", ".p12", ".ppk"]
        .iter()
        .any(|ext| name.ends_with(ext))
        || name.starts_with(".env.")
        || sensitive(&filename)
        || filename.chars().any(char::is_control)
    {
        return Err("请移除凭据或敏感文件名，密钥请通过专用设置管理");
    }
    let local = FileState::Local(meta.len());
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    if matches!(
        ext,
        "png" | "jpeg" | "jpg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "pdf"
    ) && !upload
    {
        if meta.len() > FILE_LIMIT as u64 {
            return Err("单个图片或 PDF 最大 12 MiB。请缩小文件或选择仅上传服务器。");
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        std::fs::File::open(path)
            .and_then(|f| f.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes))
            .map_err(|_| "读取附件失败")?;
        if bytes.is_empty() || bytes.len() > FILE_LIMIT {
            return Err("附件大小已变化，请重新选择");
        }
        let original_size = bytes.len() as u64;
        let (file, pictures) = if ext == "pdf" {
            if !bytes.starts_with(b"%PDF-")
                || !bytes[bytes.len().saturating_sub(1024)..]
                    .windows(5)
                    .any(|b| b == b"%%EOF")
            {
                return Err("PDF 文件格式不正确或不完整");
            }
            (ModelFile::pdf(&filename, &bytes), None)
        } else {
            let (file, preview) = image_part(&bytes)?;
            (file, Some(preview))
        };
        return Ok(FileState::Model(Part::Media {
            file,
            pictures,
            original_size,
        }));
    }
    if meta.len() > TEXT_LIMIT as u64 || ext == "zip" {
        return if upload {
            Ok(local)
        } else {
            Err("对话附件支持图片、PDF 和 64 KiB 以内的文本。其他文件可选择仅上传服务器。")
        };
    }
    match crate::gpui_workspace::read_attachment(path, lang) {
        Ok((_, s)) if sensitive(&s) => Err("检测到凭据信息，请先脱敏"),
        _ if upload => Ok(local),
        Ok((_, s)) => Ok(FileState::Model(Part::Text(s))),
        Err(_) => Err("无法作为文本读取，请选择图片、PDF、UTF-8 文本，或仅上传服务器。"),
    }
}

fn sensitive(text: &str) -> bool {
    (text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----"))
        || rust_ops_common::redact::redact_str(text) != text
        || rust_ops_common::opskey::mask(text) != text
}

pub(super) fn clipboard_image(bytes: &[u8]) -> FileState {
    match image_part(bytes) {
        Ok((file, pictures)) => FileState::Model(Part::Media {
            file,
            pictures: Some(pictures),
            original_size: bytes.len() as u64,
        }),
        Err(reason) => FileState::Error(reason.into()),
    }
}

fn image_part(bytes: &[u8]) -> Result<(ModelFile, Pictures), &'static str> {
    let invalid = "无法解码图片，请换用 PNG、JPEG、WebP、GIF、BMP 或 TIFF。";
    let kind = image::guess_format(bytes).map_err(|_| invalid)?;
    if !matches!(
        kind,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Gif
            | ImageFormat::Bmp
            | ImageFormat::Tiff
    ) {
        return Err(invalid);
    }
    let reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), kind);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(160 * 1024 * 1024);
        reader.limits(limits);
        reader
    };
    let (w, h) = reader().into_dimensions().map_err(|_| invalid)?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("图片分辨率过高或尺寸无效，请缩小后重试。");
    }
    // Decode only the first frame, respect camera orientation and strip metadata.
    use image::ImageDecoder;
    let mut decoder = reader().into_decoder().map_err(|_| invalid)?;
    let orientation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|_| invalid)?;
    if let Some(o) = orientation {
        image.apply_orientation(o)
    }
    let mut preview_bytes = Vec::new();
    for edge in [320, 240, 180, 128, 96] {
        let mut preview = Cursor::new(Vec::new());
        if image
            .thumbnail(edge, edge)
            .write_to(&mut preview, ImageFormat::Png)
            .is_ok()
        {
            preview_bytes = preview.into_inner();
            if preview_bytes.len() <= 65_536 {
                break;
            }
        }
    }
    if preview_bytes.is_empty() || preview_bytes.len() > 65_536 {
        let mut preview = Cursor::new(Vec::new());
        image
            .thumbnail(64, 64)
            .write_to(&mut preview, ImageFormat::Png)
            .map_err(|_| invalid)?;
        preview_bytes = preview.into_inner();
    }
    let thumbnail = Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Png,
        preview_bytes,
    ));
    let mut output = Cursor::new(Vec::new());
    let jpeg = kind == ImageFormat::Jpeg;
    if jpeg {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, 92)
            .encode_image(&image)
            .map_err(|_| invalid)?;
    } else {
        image
            .write_to(&mut output, ImageFormat::Png)
            .map_err(|_| invalid)?;
    }
    if output.get_ref().len() > FILE_LIMIT {
        return Err("转换后的图片超过 12 MiB，请缩小后重试。");
    }
    let file = ModelFile::image(output.get_ref(), jpeg);
    let format = if jpeg {
        gpui::ImageFormat::Jpeg
    } else {
        gpui::ImageFormat::Png
    };
    let full = sent::Picture {
        image: Arc::new(gpui::Image::from_bytes(format, output.into_inner())),
        width: image.width(),
        height: image.height(),
    };
    Ok((file, Pictures { thumbnail, full }))
}
