//! Native attachment artwork. A filename only selects a built-in icon, never a
//! path to load, a content type for the model or a decision to upload a file.
use gpui::{div, prelude::*, px, AnyElement, Div, Image, ImageFormat};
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

fn artwork(path: &str, dark: bool) -> Option<Arc<Image>> {
    let name = path.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    use crate::brands::technology::lookup;
    Some(match name.as_str() {
        "dockerfile" | "containerfile" => return lookup("docker", dark),
        "docker-compose.yml" | "docker-compose.yaml" | "compose.yml" | "compose.yaml" => {
            return lookup("dockercompose", dark)
        }
        "package.json" | ".nvmrc" | ".node-version" => return lookup("nodejs", dark),
        "package-lock.json" | ".npmrc" => return lookup("npm", dark),
        ".gitignore" | ".gitattributes" | ".gitconfig" | ".gitmodules" => {
            return lookup("git", dark)
        }
        "nginx.conf" => return lookup("nginx", dark),
        "redis.conf" => return Some(super::brands::database_image("redis", dark)),
        "postgresql.conf" | "pg_hba.conf" => {
            return Some(super::brands::database_image("postgres", dark))
        }
        "my.cnf" => return Some(super::brands::database_image("mysql", dark)),
        "makefile" => icon!("makefile"),
        "cmakelists.txt" => return lookup("cmake", dark),
        "go.mod" | "go.sum" | "go.work" => return lookup("go", dark),
        "cargo.toml" | "cargo.lock" => return lookup("rust", dark),
        "pom.xml" => return lookup("maven", dark),
        "requirements.txt" | "pyproject.toml" | "pipfile" => return lookup("python", dark),
        "yarn.lock" => return lookup("yarn", dark),
        "pnpm-lock.yaml" => return lookup("pnpm", dark),
        "tsconfig.json" => return lookup("typescript", dark),
        "jenkinsfile" => return lookup("jenkins", dark),
        "caddyfile" => return lookup("caddy", dark),
        "prometheus.yml" => return lookup("prometheus", dark),
        "grafana.ini" => return lookup("grafana", dark),
        _ if name.starts_with("dockerfile.") => return lookup("docker", dark),
        _ if name.starts_with("vite.config.") => return lookup("vite", dark),
        _ if name.starts_with("next.config.") => return lookup("nextjs", dark),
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
            "htm" | "html" | "xhtml" => return lookup("html5", dark),
            "scss" | "sass" => return lookup("sass", dark),
            "less" => return lookup("less", dark),
            "css" => return lookup("css3", dark),
            "mp4" | "mov" | "avi" | "webm" | "mkv" | "m4v" => icon!("video"),
            "mp3" | "flac" | "aac" | "m4a" | "wav" | "ogg" => icon!("audio"),
            "md" | "markdown" | "mdx" => return lookup("markdown", dark),
            "txt" | "text" => icon!("text"),
            "log" => icon!("log"),
            "json" | "jsonc" | "jsonl" => return lookup("json", dark),
            "xml" => return lookup("xml", dark),
            "yaml" | "yml" => return lookup("yaml", dark),
            "toml" => return lookup("toml", dark),
            "ini" => icon!("ini"),
            "env" => icon!("env"),
            "conf" | "cfg" | "config" | "properties" => icon!("config"),
            "service" | "timer" | "socket" => return lookup("systemd", dark),
            "sh" | "bash" => return lookup("bash", dark),
            "ps1" | "psm1" => return lookup("powershell", dark),
            "zsh" | "cmd" | "bat" => icon!("shell"),
            "sql" => icon!("sql"),
            "sqlite" | "sqlite3" => return Some(super::brands::database_image("sqlite", dark)),
            "db" => icon!("database"),
            "js" | "cjs" | "mjs" => return lookup("javascript", dark),
            "jsx" => return lookup("react", dark),
            "ts" | "cts" | "mts" => return lookup("typescript", dark),
            "tsx" => return lookup("react", dark),
            "vue" => return lookup("vuejs", dark),
            "py" => return lookup("python", dark),
            "rs" => return lookup("rust", dark),
            "go" => return lookup("go", dark),
            "java" => return lookup("java", dark),
            "jar" | "war" => return lookup("java", dark),
            "php" => return lookup("php", dark),
            "c" | "h" => return lookup("c", dark),
            "cpp" | "hpp" | "cc" => return lookup("cplusplus", dark),
            "cs" => return lookup("csharp", dark),
            "deb" | "rpm" | "msi" | "apk" => icon!("package"),
            _ => return lookup(language(ext)?, dark),
        },
    })
}

fn language(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "cmake" => "cmake",
        "csproj" | "fsproj" | "sln" => "dotnet",
        "graphql" | "gql" => "graphql",
        "code-workspace" => "vscode",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "rb" | "gemspec" => "ruby",
        "dart" => "dart",
        "scala" | "sc" => "scala",
        "lua" => "lua",
        "pl" | "pm" => "perl",
        "r" => "r",
        "groovy" => "groovy",
        "fs" | "fsx" => "fsharp",
        "ex" | "exs" => "elixir",
        "erl" | "hrl" => "erlang",
        "hs" => "haskell",
        "clj" | "cljs" => "clojure",
        "zig" | "zon" => "zig",
        "jl" => "julia",
        "ml" | "mli" => "ocaml",
        "sol" => "solidity",
        "nim" => "nim",
        "cr" => "crystal",
        "f90" | "f95" => "fortran",
        "coffee" => "coffeescript",
        "wat" | "wasm" => "webassembly",
        "gleam" => "gleam",
        "elm" => "elm",
        "vala" => "vala",
        "hx" => "haxe",
        "adb" | "ads" => "ada",
        "cbl" | "cob" => "cobol",
        "pas" => "pascal",
        "fnl" => "fennel",
        "fish" => "fish",
        "tcl" => "tcl",
        "lisp" => "lisp",
        "luau" => "luau",
        "mojo" => "mojo",
        "vhd" | "vhdl" => "vhdl",
        "tex" => "latex",
        "pyx" => "cython",
        "ahk" => "autohotkey",
        "awk" => "awk",
        "ipynb" => "jupyter",
        "svelte" => "svelte",
        "tf" | "tfvars" => "terraform",
        "gradle" => "gradle",
        _ => return None,
    })
}

#[test]
fn technology_files_keep_the_generic_fallback_for_unknown_types() {
    for file in [
        "demo.KT",
        "data.ipynb",
        "worker.swift",
        "main.tf",
        "app.rb",
        "build.gradle",
        "app.svelte",
        "pom.xml",
        "Cargo.lock",
        "yarn.lock",
        "pnpm-lock.yaml",
    ] {
        assert!(artwork(file, false).is_some(), "{file}");
    }
    for (file, key) in [
        ("index.js", "javascript"),
        ("App.java", "java"),
        ("package.json", "nodejs"),
        ("Dockerfile", "docker"),
        ("compose.yaml", "dockercompose"),
        ("Jenkinsfile", "jenkins"),
        ("Caddyfile", "caddy"),
        ("worker.PY", "python"),
        ("a.cpp", "cplusplus"),
        ("app.tsx", "react"),
    ] {
        for dark in [true, false] {
            assert!(
                Arc::ptr_eq(
                    &artwork(file, dark).unwrap(),
                    &crate::brands::technology::lookup(key, dark).unwrap()
                ),
                "{file}"
            );
        }
    }
    assert!(artwork("private.unrecognized", false).is_none());
}

fn fallback_icon(path: &str) -> Icon {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    match name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some(
            "png" | "jpg" | "jpeg" | "webp" | "svg" | "bmp" | "gif" | "tif" | "tiff" | "ico"
            | "avif" | "heic",
        ) => Icon::Image,
        Some("exe" | "bin" | "dll" | "so" | "dylib" | "o" | "dat" | "pdb") => Icon::FileBinary,
        Some("json5" | "jsonnet" | "ndjson" | "geojson" | "hcl") => Icon::Braces,
        _ => Icon::File,
    }
}

pub(crate) fn file(name: &str, size: f32, p: &rust_ops_ui::theme::OpsPalette) -> AnyElement {
    match artwork(name, p.dark) {
        Some(image) => gpui::img(image)
            .size(px(size))
            .flex_none()
            .into_any_element(),
        None => fallback_icon(name).symbol(size, p.fg_muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_shared_by_type_and_detected_using_only_the_basename() {
        let same = |a, b| Arc::ptr_eq(&artwork(a, false).unwrap(), &artwork(b, false).unwrap());
        assert!(same(r"C:\tmp\NEW-NE.ZIP", "release.tar.gz"));
        assert!(same("工作表.xlsx", "表格.XLS"));
        assert!(same("/srv/a.html", "A.HTM"));
        assert!(!same("a.zip", "a.xlsx"));
        assert!(!same("a.html", "a.xlsx"));
        assert!(!same("a.zip", "a.html"));
        assert!(artwork("/folder.zip/no_extension", false).is_none());
        assert!(artwork("book.xlsx.unknown", false).is_none());
        assert_eq!(fallback_icon("photo.PNG"), Icon::Image);
        assert_eq!(fallback_icon("module.dll"), Icon::FileBinary);
        assert_eq!(fallback_icon("data.ndjson"), Icon::Braces);
        assert_eq!(fallback_icon("folder.jpg/no_extension"), Icon::File);
    }
}
