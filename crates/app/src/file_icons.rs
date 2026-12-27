//! Native attachment artwork. A filename only selects a built-in icon, never a
//! path to load, a content type for the model or a decision to upload a file.
use gpui::{div, prelude::*, px, AnyElement, Div, Image, ImageFormat, Rgba};
use rust_ops_ui::icons::Icon;
use std::sync::{Arc, OnceLock};

// Keep a short extension visible even when the base name needs an ellipsis.
pub(crate) fn name_parts(name: &str) -> (&str, &str) {
    let Some(dot) = name.rfind('.') else {
        return (name, "");
    };
    let suffix = &name[dot + 1..];
    if dot == 0
        || !(1..=8).contains(&suffix.len())
        || !suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return (name, "");
    }
    name.split_at(dot)
}

pub(crate) fn filename(name: &str) -> Div {
    let (stem, suffix) = name_parts(name);
    div()
        .flex()
        .min_w_0()
        .items_center()
        .overflow_hidden()
        .child(div().min_w_0().truncate().child(stem.to_owned()))
        .when(!suffix.is_empty(), |d| {
            d.child(div().flex_none().child(suffix.to_owned()))
        })
}

macro_rules! icon {
    ($name:literal) => {{
        static CACHE: OnceLock<Arc<Image>> = OnceLock::new();
        CACHE
            .get_or_init(|| {
                let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/icons/", $name, ".svg"));
                Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
            })
            .clone()
    }};
}

fn artwork(path: &str) -> Option<Arc<Image>> {
    let name = path.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    Some(match name.as_str() {
        "dockerfile"
        | "docker-compose.yml"
        | "docker-compose.yaml"
        | "compose.yml"
        | "compose.yaml" => icon!("docker"),
        "package.json" | "package-lock.json" => icon!("npm"),
        ".gitignore" | ".gitattributes" | ".gitconfig" => icon!("git"),
        "nginx.conf" => icon!("nginx"),
        "makefile" => icon!("makefile"),
        _ if name.starts_with(".env.") => icon!("env"),
        _ => match ext {
            "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "txz" | "cab" => {
                icon!("archive")
            }
            "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" | "et" | "xsxl" => icon!("sheet"),
            "csv" | "tsv" => icon!("csv"),
            "doc" | "docx" | "docm" | "odt" | "rtf" | "wps" => icon!("doc"),
            "ppt" | "pptx" | "pptm" | "odp" | "dps" => icon!("slides"),
            "pdf" => icon!("pdf"),
            "htm" | "html" | "xhtml" => icon!("html"),
            "css" | "scss" | "sass" | "less" => icon!("css"),
            "png" | "jpg" | "jpeg" | "webp" | "svg" | "bmp" | "gif" | "tif" | "tiff" | "ico"
            | "avif" | "heic" => icon!("image"),
            "mp4" | "mov" | "avi" | "webm" | "mkv" | "m4v" => icon!("video"),
            "mp3" | "flac" | "aac" | "m4a" | "wav" | "ogg" => icon!("audio"),
            "md" | "markdown" | "mdx" => icon!("markdown"),
            "txt" | "text" => icon!("text"),
            "log" => icon!("log"),
            "json" | "jsonc" | "jsonl" => icon!("json"),
            "xml" => icon!("xml"),
            "yaml" | "yml" => icon!("yaml"),
            "toml" => icon!("toml"),
            "ini" => icon!("ini"),
            "env" => icon!("env"),
            "conf" | "cfg" | "config" | "properties" => icon!("config"),
            "service" | "timer" | "socket" => icon!("systemd"),
            "sh" | "bash" | "zsh" | "ps1" | "cmd" | "bat" => icon!("shell"),
            "sql" => icon!("sql"),
            "sqlite" | "sqlite3" | "db" => icon!("database"),
            "js" | "cjs" | "mjs" => icon!("javascript"),
            "jsx" => icon!("jsx"),
            "ts" | "cts" | "mts" => icon!("typescript"),
            "tsx" => icon!("tsx"),
            "vue" => icon!("vue"),
            "py" => icon!("python"),
            "rs" => icon!("rust"),
            "go" => icon!("go"),
            "java" => icon!("java"),
            "jar" | "war" => icon!("jar"),
            "php" => icon!("php"),
            "c" | "h" => icon!("c"),
            "cpp" | "hpp" | "cc" => icon!("cpp"),
            "cs" => icon!("csharp"),
            "deb" | "rpm" | "msi" | "apk" => icon!("package"),
            "exe" | "bin" | "dll" | "so" => icon!("binary"),
            _ => return None,
        },
    })
}

pub(crate) fn file(name: &str, size: f32, muted: Rgba) -> AnyElement {
    match artwork(name) {
        Some(image) => gpui::img(image)
            .size(px(size))
            .flex_none()
            .into_any_element(),
        None => Icon::File.symbol(size, muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_shared_by_type_and_detected_using_only_the_basename() {
        let same = |a, b| Arc::ptr_eq(&artwork(a).unwrap(), &artwork(b).unwrap());
        assert!(same(r"C:\tmp\NEW-NE.ZIP", "release.tar.gz"));
        assert!(same("工作表.xlsx", "表格.XLS"));
        assert!(same("/srv/a.html", "A.HTM"));
        assert!(!same("a.zip", "a.xlsx"));
        assert!(!same("a.html", "a.xlsx"));
        assert!(!same("a.zip", "a.html"));
        assert!(artwork("/folder.zip/no_extension").is_none());
        assert!(artwork("book.xlsx.unknown").is_none());
    }
}
