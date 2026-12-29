//! Diagnose runtimes without invoking them. Resolve one executable when a user
//! saves a configuration, never re-resolve a saved executable during invocation.
use anyhow::{anyhow, bail, ensure, Result};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub(crate) struct Detected {
    pub name: &'static str,
    pub path: Option<String>,
}

#[cfg(windows)]
fn registered(paths: &mut Vec<PathBuf>) {
    use winreg::{
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
        RegKey,
    };
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
        .ok();
    let user = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Environment")
        .ok();
    let keys: Vec<_> = [machine, user].into_iter().flatten().collect();
    let read = |name: &str| {
        keys.iter()
            .rev()
            .find_map(|k| k.get_value::<String, _>(name).ok())
            .or_else(|| std::env::var(name).ok())
    };
    let expand = |value: &str| {
        let mut text = value.to_owned();
        for _ in 0..6 {
            let Some((start, rest)) = text.split_once('%') else {
                break;
            };
            let Some((name, end)) = rest.split_once('%') else {
                break;
            };
            if name.eq_ignore_ascii_case("PATH") || name.is_empty() {
                break;
            }
            let Some(replacement) = read(name) else { break };
            if start.len() + replacement.len() + end.len() > 32768 {
                break;
            }
            text = format!("{start}{replacement}{end}");
        }
        PathBuf::from(text)
    };
    for k in &keys {
        if let Ok(path) = k.get_value::<OsString, _>("Path") {
            paths.extend(std::env::split_paths(&path).map(|s| expand(&s.to_string_lossy())));
        }
    }
    if let Some(value) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&value))
    }
    for (name, child) in [
        ("NVM_SYMLINK", ""),
        ("VOLTA_HOME", "bin"),
        ("FNM_MULTISHELL_PATH", ""),
        ("FNM_DIR", "aliases/default/installation"),
        ("SCOOP", "shims"),
        ("SCOOP", "apps/nodejs/current"),
        ("SCOOP", "apps/nodejs-lts/current"),
        ("npm_config_prefix", ""),
        ("APPDATA", "npm"),
        ("LOCALAPPDATA", "Volta/bin"),
        ("APPDATA", "fnm/aliases/default/installation"),
        ("LOCALAPPDATA", "fnm/aliases/default/installation"),
        ("USERPROFILE", "scoop/shims"),
        ("USERPROFILE", "scoop/apps/nodejs/current"),
        ("USERPROFILE", "scoop/apps/nodejs-lts/current"),
        ("USERPROFILE", ".local/bin"),
        ("ProgramFiles", "nodejs"),
        ("ProgramFiles", "Docker/Docker/resources/bin"),
    ] {
        if let Some(dir) = read(name) {
            paths.push(expand(&dir).join(child))
        }
    }
}
fn search_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(windows)]
    registered(&mut paths);
    #[cfg(not(windows))]
    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&path))
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|p| {
        p.is_absolute()
            && !p.to_string_lossy().starts_with(['\\', '%'])
            && !p.to_string_lossy().starts_with("//")
            && !p.to_string_lossy().contains('%')
            && seen.insert(p.to_string_lossy().to_ascii_lowercase())
    });
    paths
}
pub(crate) fn child_path(program: &Path) -> Option<OsString> {
    let mut paths = search_paths();
    if let Some(directory) = program.parent() {
        paths.retain(|p| p != directory);
        paths.insert(0, directory.into());
    }
    std::env::join_paths(paths).ok()
}

fn safe_batch(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_alphanumeric() || r"/:\-._=+@ ".contains(c))
}
fn batch(command: &Path, args: &mut Vec<String>) -> Result<PathBuf> {
    let path = command.to_str().ok_or_else(|| anyhow!("程序路径无效"))?;
    ensure!(
        safe_batch(path) && args.iter().all(|s| safe_batch(s)),
        "批处理路径或参数包含特殊字符，请改用 .exe"
    );
    args.splice(
        ..0,
        [
            "/d".into(),
            "/v:off".into(),
            "/s".into(),
            "/c".into(),
            path.into(),
        ],
    );
    Ok(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(|| anyhow!("未找到 Windows"))?)
            .join("System32/cmd.exe"),
    )
}
/// cmd /s /c strips exactly one outer pair. Never quote arbitrary input here.
/// Each validated argument has its own quotes; no command interpolation allowed.
#[cfg(windows)]
fn batch_line(args: &[String]) -> Result<String> {
    ensure!(
        !args.is_empty() && args.iter().all(|v| safe_batch(v)),
        "批处理参数不安全"
    );
    Ok(format!("\"\"{}\"\"", args.join("\" \"")))
}
pub(crate) fn configure_args(
    command: &mut tokio::process::Command,
    program: &Path,
    args: &[String],
) -> Result<()> {
    #[cfg(windows)]
    if program
        .file_name()
        .is_some_and(|p| p.eq_ignore_ascii_case("cmd.exe"))
        && args.len() >= 5
        && args[..4] == ["/d", "/v:off", "/s", "/c"]
    {
        use std::os::windows::process::CommandExt;
        command.args(&args[..4]);
        command.as_std_mut().raw_arg(batch_line(&args[4..])?);
        return Ok(());
    }
    #[cfg(not(windows))]
    let _ = program;
    command.args(args);
    Ok(())
}
fn find_in(paths: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    paths
        .iter()
        .flat_map(|dir| names.iter().map(move |exe| dir.join(exe)))
        .find(|p| p.is_file())
}
fn npx(paths: &[PathBuf], args: &mut Vec<String>) -> Result<PathBuf> {
    let node = find_in(paths, &["node.exe"]);
    for dir in paths {
        let shim = dir.join("npx.exe");
        if shim.is_file() {
            return Ok(shim);
        }
        let cli = dir.join("node_modules/npm/bin/npx-cli.js");
        if cli.is_file() {
            if let Some(runtime) =
                find_in(std::slice::from_ref(dir), &["node.exe"]).or_else(|| node.clone())
            {
                args.insert(0, cli.to_string_lossy().into_owned());
                return Ok(runtime);
            }
        }
        if let Some(wrapper) = find_in(std::slice::from_ref(dir), &["npx.cmd", "npx.bat"]) {
            return batch(&wrapper, args);
        }
    }
    bail!("未找到 npx，请安装 Node.js 和 npm 后刷新运行环境")
}
fn locate(address: &str, paths: &[PathBuf], args: &mut Vec<String>) -> Result<PathBuf> {
    let execs: &[&str] = match address {
        "npx" => return npx(paths, args),
        "node" => &["node.exe"],
        "python" | "python3" => &["python.exe", "python3.exe"],
        "uvx" => &["uvx.exe"],
        "uv" => &["uv.exe"],
        "docker" => &["docker.exe"],
        "bun" => &["bun.exe"],
        _ => bail!("请填写本机程序路径、npx、node、uvx、python 或 HTTPS 地址"),
    };
    find_in(paths, execs).ok_or_else(|| anyhow!("未找到 {address}，请安装后刷新运行环境"))
}
pub(crate) fn resolve(address: &str, args: &mut Vec<String>) -> Result<String> {
    let path = Path::new(address);
    let exe = if path.is_absolute() {
        ensure!(
            !address.starts_with(r"\\") && !address.starts_with("//") && path.is_file(),
            "请选择本机可执行文件"
        );
        match path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "exe" => path.to_owned(),
            "cmd" | "bat" => batch(path, args)?,
            _ => bail!("需要 .exe、.cmd 或 .bat 文件；Python 脚本请用 python 和参数启动"),
        }
    } else {
        locate(address, &search_paths(), args)?
    };
    ensure!(exe.is_absolute() && exe.is_file(), "没有可用的本地运行环境");
    Ok(exe.to_string_lossy().into_owned())
}
pub(crate) fn scan() -> Vec<Detected> {
    let paths = search_paths();
    ["node", "npx", "uvx", "python", "docker"]
        .into_iter()
        .map(|name| {
            let mut args = Vec::new();
            let path = locate(name, &paths, &mut args)
                .ok()
                .filter(|p| p.is_file())
                .map(|p| {
                    args.last()
                        .cloned()
                        .unwrap_or_else(|| p.to_string_lossy().into_owned())
                });
            Detected { name, path }
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn quote_batch_paths_and_reject_shell_tokens() {
        assert_eq!(
            batch_line(&[
                r"C:\Programs Here\runner.cmd".into(),
                r"C:\测试 数据\src".into()
            ])
            .unwrap(),
            r#"""C:\Programs Here\runner.cmd" "C:\测试 数据\src"""#
        );
        for bad in ["&", "^", "|", "%", ">", "!", "\"", "\r", "\n"] {
            assert!(batch_line(&[format!("a{bad}b")]).is_err());
        }
    }
    #[test]
    fn npx_uses_volta_or_scoop_shim_and_alternate_npm_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let paths = [dir.path().join("volta"), dir.path().join("npm")];
        let cli = paths[1].join("node_modules/npm/bin/npx-cli.js");
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&paths[0]).unwrap();
        let shim = paths[0].join("npx.exe");
        std::fs::write(&shim, b"").unwrap();
        assert_eq!(npx(&paths, &mut Vec::new()).unwrap(), shim);
        std::fs::remove_file(&shim).unwrap();
        let node = paths[0].join("node.exe");
        std::fs::write(&node, b"").unwrap();
        std::fs::write(&cli, b"").unwrap();
        let mut args = vec!["-y".into(), "safe".into()];
        assert_eq!(npx(&paths, &mut args).unwrap(), node);
        assert_eq!(args[0], cli.to_string_lossy());
    }
}
