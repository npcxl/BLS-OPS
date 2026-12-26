//! 本机 MCP 运行环境解析（uv / uvx / Node.js / npx / Docker）。
//!
//! 设计要点：
//! * **检测与启动共用同一套解析**：`Resolver::resolve` 只做文件系统查找，返回绝对
//!   路径；`launch_command` 用同一结果构造进程。检测阶段在这个路径上再跑一次带
//!   超时的版本命令，所以"市场显示就绪"与"真正启动时用的路径"不可能不一致。
//! * **不只依赖当前进程的 PATH**：Windows 进程在启动时继承环境块，用户装完 uv /
//!   Node / Docker 后不会自动获得新目录。这里额外读取用户级、系统级 PATH 注册表
//!   值，再加上常见安装位置（例如 `%USERPROFILE%\.local\bin`）。
//! * **只做安全的探测**：版本命令（`--version`）有超时与输出上限，不下载包、不跑
//!   安装脚本、不启动用户没有配置过的服务。所有探测都是"程序 + 参数"分开传递，
//!   只有 Windows 的 `.cmd` / `.bat` 才经 `cmd.exe`，且命令行为自行转义。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Map, Value};
use tokio::process::Command;
use tokio::time::timeout;

/// 单个版本探测的预算。慢机器上 `npx --version` 冷启动也要一两秒。
const VERSION_TIMEOUT: Duration = Duration::from_secs(6);
/// `docker info` 要等 daemon 回应；服务没起时通常很快失败，启动中可能慢一些。
const DOCKER_INFO_TIMEOUT: Duration = Duration::from_secs(8);
/// 探测输出只留开头，避免异常程序刷屏。
const OUTPUT_LIMIT: usize = 4096;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const WINDOWS_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

/// 运行环境状态。前端的 `McpRuntimeStatus` 与这里一一对应。
///
/// * `ready`        —— 找到并且能跑；
/// * `missing`      —— 所有搜索位置都没有这个文件；
/// * `unavailable`  —— 找到了，但运行失败（权限 / 损坏 / 非零退出码）；
/// * `not_running`  —— 只有 Docker：CLI 在，但 daemon 没起；
/// * `unknown`      —— 探测超时或无法确定（**不能**当成未安装）。
pub mod status {
    pub const READY: &str = "ready";
    pub const MISSING: &str = "missing";
    pub const UNAVAILABLE: &str = "unavailable";
    pub const NOT_RUNNING: &str = "not_running";
    pub const UNKNOWN: &str = "unknown";
}

/// 搜索目录的来源，用于诊断（"是在用户级 PATH 里找到的"）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    ProcessPath,
    UserPath,
    SystemPath,
    CommonDir,
    AppPath,
    Custom,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::ProcessPath => "process-path",
            Source::UserPath => "user-path",
            Source::SystemPath => "system-path",
            Source::CommonDir => "common-dir",
            Source::AppPath => "app-paths",
            Source::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchDir {
    pub path: PathBuf,
    pub source: Source,
}

/// 生产入口：用系统解析器解析一个命令。
///
/// 检测（`probe_runtime` / `probe_command`）与启动（`stdio_session`）都走这里，
/// 保证"看到的状态"和"真正启动的路径"是同一个结果。
pub fn resolve_program(command: &str) -> Option<ResolvedProgram> {
    Resolver::system().resolve(command)
}

/// 解析出来的可执行文件。`prefix` 用于等价命令（例如 `uvx` 缺失时用 `uv tool run`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProgram {
    pub path: PathBuf,
    /// Windows 的 `.cmd` / `.bat` 必须经 `cmd.exe` 启动。
    pub via_cmd: bool,
    /// 启动时插在用户参数前面的固定参数。
    pub prefix: Vec<String>,
    pub source: Source,
}

impl ResolvedProgram {
    /// 真正要传给进程的参数：固定前缀 + 用户配置。
    pub fn arguments(&self, args: &[String]) -> Vec<String> {
        let mut all = self.prefix.clone();
        all.extend(args.iter().cloned());
        all
    }
}

#[derive(Debug, Clone)]
pub struct Resolver {
    dirs: Vec<SearchDir>,
    extensions: Vec<String>,
}

impl Resolver {
    /// 生产环境：当前进程 PATH → 用户级 PATH → 系统级 PATH → 常见安装位置。
    pub fn system() -> Self {
        let mut dirs: Vec<SearchDir> = Vec::new();
        if let Some(raw) = std::env::var_os("PATH") {
            dirs.extend(split_path_list(&raw.to_string_lossy(), Source::ProcessPath));
        }
        #[cfg(windows)]
        {
            if let Some(raw) = registry_value(windows_registry::CURRENT_USER, "Environment", "Path")
            {
                dirs.extend(split_path_list(&expand_env(&raw), Source::UserPath));
            }
            if let Some(raw) = registry_value(
                windows_registry::LOCAL_MACHINE,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
                "Path",
            ) {
                dirs.extend(split_path_list(&expand_env(&raw), Source::SystemPath));
            }
        }
        for path in common_dirs() {
            dirs.push(SearchDir {
                path,
                source: Source::CommonDir,
            });
        }
        Self {
            dirs: dedupe_dirs(dirs),
            extensions: extensions(),
        }
    }

    /// 测试或特殊场景：只用给定目录。
    pub fn from_dirs(dirs: Vec<SearchDir>) -> Self {
        Self {
            dirs: dedupe_dirs(dirs),
            extensions: extensions(),
        }
    }

    pub fn dirs(&self) -> &[SearchDir] {
        &self.dirs
    }

    /// 解析命令：绝对路径 / 带分隔符的路径原样验证，裸名字按搜索目录 + PATHEXT 查找。
    ///
    /// 找不到时返回 `None`，由调用方决定文案（检测显示"未安装"，启动直接报错）。
    pub fn resolve(&self, command: &str) -> Option<ResolvedProgram> {
        // 用户从资源管理器"复制路径"会带引号，这里去掉，但不对内容做其它加工。
        let name = command.trim().trim_matches('"').trim();
        if name.is_empty() {
            return None;
        }
        let expanded = expand_env(name);
        let looks_like_path =
            expanded.contains('/') || expanded.contains('\\') || Path::new(&expanded).is_absolute();
        if looks_like_path {
            let path = home_relative(&expanded)?;
            let found = self.complete_path(&path)?;
            return Some(ResolvedProgram {
                via_cmd: needs_cmd_shim(&found),
                path: found,
                prefix: Vec::new(),
                source: Source::Custom,
            });
        }

        if let Some((path, source)) = self.find_bare(&expanded) {
            return Some(ResolvedProgram {
                via_cmd: needs_cmd_shim(&path),
                path,
                prefix: Vec::new(),
                source,
            });
        }
        // `uvx` 与 `uv tool run` 完全等价：只装了 uv 的环境也能跑 pypi 包，
        // 这时显式给出回退参数，启动与检测都不会因为"没有 uvx.exe"直接失败。
        if is_name(&expanded, "uvx") {
            if let Some((path, source)) = self.find_bare("uv") {
                return Some(ResolvedProgram {
                    via_cmd: needs_cmd_shim(&path),
                    path,
                    prefix: vec!["tool".to_string(), "run".to_string()],
                    source,
                });
            }
        }
        None
    }

    /// 所有可能命中的候选（诊断用，最多 5 个）。
    pub fn candidates(&self, command: &str) -> Vec<ResolvedProgram> {
        let name = command.trim();
        if name.is_empty() {
            return Vec::new();
        }
        let expanded = expand_env(name);
        if expanded.contains('/') || expanded.contains('\\') || Path::new(&expanded).is_absolute() {
            return self.resolve(&expanded).into_iter().collect();
        }
        let mut out = Vec::new();
        for dir in &self.dirs {
            if let Some(path) = self.find_in(dir, &expanded) {
                out.push(ResolvedProgram {
                    via_cmd: needs_cmd_shim(&path),
                    path,
                    prefix: Vec::new(),
                    source: dir.source,
                });
                if out.len() >= 5 {
                    break;
                }
            }
        }
        out
    }

    fn find_bare(&self, name: &str) -> Option<(PathBuf, Source)> {
        for dir in &self.dirs {
            if let Some(path) = self.find_in(dir, name) {
                return Some((path, dir.source));
            }
        }
        #[cfg(windows)]
        if let Some(path) = app_paths(name) {
            return Some((path, Source::AppPath));
        }
        None
    }

    fn find_in(&self, dir: &SearchDir, name: &str) -> Option<PathBuf> {
        // 名字自带扩展名（npx.cmd / uv.exe）就只按原样找。
        if name.contains('.') {
            let direct = dir.path.join(name);
            return direct.is_file().then_some(direct);
        }
        /*
         * 与 cmd / CreateProcess 的查找顺序一致：先按 PATHEXT 找 `.exe` / `.cmd` /
         * `.bat`，最后才看没有扩展名的同名文件（那种文件通常不可执行）。
         */
        for ext in &self.extensions {
            if ext.is_empty() {
                continue;
            }
            let candidate = dir.path.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let direct = dir.path.join(name);
        direct.is_file().then_some(direct)
    }

    fn complete_path(&self, path: &Path) -> Option<PathBuf> {
        if path.is_file() {
            return Some(path.to_path_buf());
        }
        if path.extension().is_some() {
            return None;
        }
        for ext in &self.extensions {
            if ext.is_empty() {
                continue;
            }
            let mut raw = path.as_os_str().to_os_string();
            raw.push(ext);
            let candidate = PathBuf::from(raw);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    /// 子进程用的 PATH：当前 PATH 在前，补上用户级 / 系统级 PATH 与常见目录。
    ///
    /// 这样 `npx.cmd` 能找到同目录的 `node.exe`，`uvx.exe` 能找到 `uv.exe`，
    /// 用户也不需要在每条 MCP 配置里手写绝对路径。
    pub fn search_path(&self) -> OsString {
        let mut joined = OsString::new();
        for (index, dir) in self.dirs.iter().enumerate() {
            if index > 0 {
                joined.push(if cfg!(windows) { ";" } else { ":" });
            }
            joined.push(dir.path.as_os_str());
        }
        joined
    }

    /// 诊断摘要：查了哪些来源、多少个目录。不包含目录内容。
    pub fn summary(&self) -> String {
        let count = |source: Source| self.dirs.iter().filter(|dir| dir.source == source).count();
        let mut parts = Vec::new();
        if count(Source::ProcessPath) > 0 {
            parts.push(format!("应用 PATH {} 个目录", count(Source::ProcessPath)));
        }
        if count(Source::UserPath) > 0 {
            parts.push(format!("用户 PATH {} 个", count(Source::UserPath)));
        }
        if count(Source::SystemPath) > 0 {
            parts.push(format!("系统 PATH {} 个", count(Source::SystemPath)));
        }
        if count(Source::CommonDir) > 0 {
            parts.push(format!("常见安装位置 {} 个", count(Source::CommonDir)));
        }
        parts.join("，")
    }
}

/* ------------------------------------------------------------------ */
/* PATH 与环境                                                          */
/* ------------------------------------------------------------------ */

fn split_path_list(raw: &str, source: Source) -> Vec<SearchDir> {
    let separator = if cfg!(windows) { ';' } else { ':' };
    raw.split(separator)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| SearchDir {
            path: PathBuf::from(expand_env(item)),
            source,
        })
        .collect()
}

fn dedupe_dirs(dirs: Vec<SearchDir>) -> Vec<SearchDir> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for dir in dirs {
        if !dir.path.is_dir() {
            continue;
        }
        let key = directory_key(&dir.path);
        if !seen.insert(key) {
            continue;
        }
        out.push(dir);
    }
    out
}

fn directory_key(path: &Path) -> String {
    let raw = path.to_string_lossy().to_string();
    #[cfg(windows)]
    {
        raw.replace('/', "\\").trim_end_matches('\\').to_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.trim_end_matches('/').to_string()
    }
}

/// `%VAR%` 展开（Windows）。只读当前进程已有的环境变量，不执行任何 shell。
fn expand_env(raw: &str) -> String {
    #[cfg(windows)]
    {
        let chars: Vec<char> = raw.chars().collect();
        let mut out = String::with_capacity(raw.len());
        let mut index = 0;
        while index < chars.len() {
            if chars[index] == '%' {
                if let Some(offset) = chars[index + 1..].iter().position(|c| *c == '%') {
                    let name: String = chars[index + 1..index + 1 + offset].iter().collect();
                    if !name.is_empty() {
                        if let Some(value) = std::env::var_os(&name) {
                            out.push_str(&value.to_string_lossy());
                            index = index + offset + 2;
                            continue;
                        }
                    }
                }
            }
            out.push(chars[index]);
            index += 1;
        }
        out
    }
    #[cfg(not(windows))]
    {
        raw.to_string()
    }
}

fn home_relative(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"));
    match rest {
        Some(rest) => dirs::home_dir().map(|home| home.join(rest)),
        None => Some(PathBuf::from(trimmed)),
    }
}

fn extensions() -> Vec<String> {
    let mut out = vec![String::new()];
    #[cfg(windows)]
    {
        let raw = std::env::var("PATHEXT").unwrap_or_else(|_| WINDOWS_PATHEXT.to_string());
        for ext in raw.split(';') {
            let ext = ext.trim();
            if ext.is_empty() {
                continue;
            }
            let ext = if ext.starts_with('.') {
                ext.to_string()
            } else {
                format!(".{ext}")
            };
            if !out.iter().any(|item| item.eq_ignore_ascii_case(&ext)) {
                out.push(ext);
            }
        }
        if out.len() == 1 {
            for ext in WINDOWS_PATHEXT.split(';') {
                out.push(ext.to_string());
            }
        }
    }
    out
}

fn common_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let home = dirs::home_dir();
    #[cfg(windows)]
    {
        // uv 官方安装器的默认目录（也是本次故障的核心：它常常不在应用 PATH 里）。
        if let Some(home) = home.clone() {
            out.push(home.join(".local").join("bin"));
            out.push(home.join(".cargo").join("bin"));
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let appdata = PathBuf::from(appdata);
            out.push(appdata.join("npm"));
        }
        // nvm-windows：node 的软链接目录与版本目录。
        for key in ["NVM_SYMLINK", "NVM_HOME", "NVM_DIR"] {
            if let Some(value) = std::env::var_os(key) {
                out.push(PathBuf::from(value));
            }
        }
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            let base = PathBuf::from(program_files);
            out.push(base.join("nodejs"));
            out.push(
                base.join("Docker")
                    .join("Docker")
                    .join("resources")
                    .join("bin"),
            );
        }
        if let Some(program_files) = std::env::var_os("ProgramFiles(x86)") {
            out.push(PathBuf::from(program_files).join("nodejs"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local);
            out.push(base.join("Microsoft").join("WindowsApps"));
            out.push(base.join("Programs").join("nodejs"));
            out.push(
                base.join("Programs")
                    .join("Docker")
                    .join("Docker")
                    .join("resources")
                    .join("bin"),
            );
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = home {
            out.push(home.join(".local").join("bin"));
            out.push(home.join(".cargo").join("bin"));
            out.push(home.join("bin"));
        }
        out.push(PathBuf::from("/usr/local/bin"));
        out.push(PathBuf::from("/opt/homebrew/bin"));
        out.push(PathBuf::from("/opt/local/bin"));
        out.push(PathBuf::from("/usr/bin"));
        out.push(PathBuf::from("/bin"));
    }
    out
}

#[cfg(windows)]
fn registry_value(root: &windows_registry::Key, path: &str, name: &str) -> Option<String> {
    root.open(path).ok()?.get_string(name).ok()
}

#[cfg(windows)]
fn app_paths(name: &str) -> Option<PathBuf> {
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
    let file = if name.to_ascii_lowercase().ends_with(".exe") {
        name.to_string()
    } else {
        format!("{name}.exe")
    };
    let roots = [CURRENT_USER, LOCAL_MACHINE];
    let bases = [
        r"Software\Microsoft\Windows\CurrentVersion\App Paths",
        r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
    ];
    for root in roots {
        for base in bases {
            let Ok(key) = root.open(format!("{base}\\{file}")) else {
                continue;
            };
            let Ok(value) = key.get_string("") else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            if value.is_empty() {
                continue;
            }
            let path = PathBuf::from(value);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn needs_cmd_shim(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn is_name(value: &str, expected: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let trimmed = lower
        .trim_end_matches(".exe")
        .trim_end_matches(".cmd")
        .trim_end_matches(".bat");
    trimmed == expected
}

/* ------------------------------------------------------------------ */
/* 启动                                                                 */
/* ------------------------------------------------------------------ */

/// 用解析结果构造启动命令。检测阶段不调用这里，但两者用的是同一个 `ResolvedProgram`。
pub fn launch_command(program: &ResolvedProgram, args: &[String]) -> Command {
    build_command(program, args, true)
}

fn build_command(program: &ResolvedProgram, args: &[String], with_prefix: bool) -> Command {
    let all = if with_prefix {
        program.arguments(args)
    } else {
        args.to_vec()
    };
    #[cfg(windows)]
    if program.via_cmd {
        // cmd 只用来执行 `.cmd` / `.bat`；命令行完全由我们拼接并转义，不经过 shell
        // 字符串插值。`/D` 跳过 AutoRun，`/S` 让 cmd 只剥掉最外层引号。
        let mut command = Command::new("cmd");
        command
            .raw_arg("/D")
            .raw_arg("/S")
            .raw_arg("/C")
            .raw_arg(format!("\"{}\"", windows_command_line(&program.path, &all)));
        command.creation_flags(CREATE_NO_WINDOW);
        return command;
    }
    let mut command = Command::new(&program.path);
    command.args(&all);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(windows)]
fn windows_command_line(program: &Path, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(quote_cmd_token(&program.to_string_lossy()));
    for arg in args {
        parts.push(quote_cmd_token(arg));
    }
    parts.join(" ")
}

/// cmd 的引号规则与 `CommandLineToArgvW` 不同：只有含空格或元字符的 token 才加引号，
/// 内部的 `"` 用 `\"`（MSVC 运行时会还原）。`\` 不做特殊处理。
#[cfg(windows)]
fn quote_cmd_token(token: &str) -> String {
    if token.is_empty() {
        return "\"\"".to_string();
    }
    let needs_quotes = token.chars().any(|c| {
        c.is_whitespace() || matches!(c, '"' | '&' | '<' | '>' | '(' | ')' | '@' | '^' | '|')
    });
    if !needs_quotes {
        return token.to_string();
    }
    let mut out = String::with_capacity(token.len() + 2);
    out.push('"');
    for ch in token.chars() {
        if ch == '"' {
            out.push_str("\\\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

/// 子进程继承的 PATH（已补全用户级 / 系统级目录）。
pub fn child_path() -> OsString {
    Resolver::system().search_path()
}

/* ------------------------------------------------------------------ */
/* 探测                                                                 */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeProbe {
    pub id: String,
    pub label: String,
    pub status: String,
    /// 脱敏后的绝对路径（`~` / `<user>`）。
    pub path: Option<String>,
    pub version: Option<String>,
    pub source: Option<String>,
    pub message: String,
    pub detail: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandProbe {
    pub command: String,
    pub resolved: bool,
    pub status: String,
    pub path: Option<String>,
    pub version: Option<String>,
    pub message: String,
    pub detail: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeReport {
    pub checked_at: u64,
    pub statuses: Value,
    pub runtimes: Vec<RuntimeProbe>,
}

struct ExecOutput {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

impl ExecOutput {
    fn combined(&self) -> String {
        let mut text = self.stdout.clone();
        if !self.stderr.trim().is_empty() {
            if !text.trim().is_empty() {
                text.push('\n');
            }
            text.push_str(&self.stderr);
        }
        text
    }

    fn first_line(&self) -> Option<String> {
        let text = if self.stdout.trim().is_empty() {
            self.stderr.clone()
        } else {
            self.stdout.clone()
        };
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(|line| line.chars().take(120).collect())
    }
}

/// 跑一次短命令。`args` 是版本参数，**不**包含 `ResolvedProgram::prefix`。
async fn run(
    program: &ResolvedProgram,
    args: &[String],
    budget: Duration,
) -> std::io::Result<ExecOutput> {
    // 版本探测不带 prefix：uvx 回退到 uv 时，`uv tool run --version` 不是版本命令。
    let mut command = build_command(program, args, false);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command.env("PATH", child_path());
    let child = command.spawn()?;
    match timeout(budget, child.wait_with_output()).await {
        Ok(Ok(output)) => Ok(ExecOutput {
            code: output.status.code(),
            stdout: clip(String::from_utf8_lossy(&output.stdout).to_string()),
            stderr: clip(String::from_utf8_lossy(&output.stderr).to_string()),
            timed_out: false,
        }),
        Ok(Err(error)) => Err(error),
        Err(_) => Ok(ExecOutput {
            code: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: true,
        }),
    }
}

mod probes;
pub use probes::*;
