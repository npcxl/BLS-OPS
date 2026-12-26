//! 技术栈 / 构建 / 启动 / 端口 / 健康检查 / 环境变量名 / 依赖 / **多服务候选**识别。
//!
//! # 输入输出
//!
//! 输入是 [`ContentSource`]（本地目录 / ZIP / TAR / 单文件 —— 三种来源共用同一套
//! 识别逻辑），输出是 [`ArtifactInspection`]。
//!
//! # 五条纪律
//!
//! 1. **只给结构化建议**：`BuildStep` / `StartOption` 是判别枚举，字段只有脚本名、
//!    目标名、入口路径这类受校验的短标识。**没有任何字段能装下一条命令行。**
//! 2. **相对路径以 `/` 开头占位**：识别时还不知道服务器上的部署根目录，
//!    `StaticNginx { root }` 这类绝对路径字段用 `/相对目录` 占位（`/dist`），
//!    并写进 `open_questions` 让用户确认。落库前仍会被
//!    `validate::validate_under_root` 挡一道。
//! 3. **猜出来的一定标**：`confidence` 只用证据算，不做"感觉很准"；
//!    证据不足时对应检查项落 `Unknown`，绝不默认 `Ready`。
//! 4. **环境变量只有名字**：值永远不进模型 —— 这里连字段都没有。
//! 5. **尽力而为**：缺一个文件不该让整次识别失败，缺什么如实写进检查项。

use std::collections::{BTreeMap, BTreeSet};

use super::limits;
use super::model::{
    ArtifactInspection, BuildStep, DependencyGuess, DependencyKind, EnvKeyGuess, HealthGuess,
    HealthKind, InspectionCheck, Language, PackageManager, PortGuess, ServiceCandidate,
    StackProfile, StartOption,
};
use super::secrets::secret_like_key;
use super::source::{decode_text, ContentSource, SourceEntry};
use crate::deployment::model::{
    ArtifactKind, ArtifactSourceKind, PortMapping, PortProtocol, ServiceKind, ServiceRole,
    ServiceRuntime,
};
use crate::project_readiness::CheckState;

/// 需要读内容的小清单文件（识别全靠它们）。
const WANTED_NAMES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "go.mod",
    "requirements.txt",
    "pyproject.toml",
    "Pipfile",
    "manage.py",
    "composer.json",
    "Gemfile",
    "Cargo.toml",
    "Procfile",
    "dockerfile",
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
    "nginx.conf",
    "application.properties",
    "application.yml",
    "application.yaml",
];

/// 一致性检查用的固定条目（id 稳定，前端按 id 排布）。
const CHECK_RUNTIME: &str = "runtime";
const CHECK_ENTRY: &str = "entry";
const CHECK_PORT: &str = "port";
const CHECK_ENV: &str = "env";
const CHECK_SECRETS: &str = "secrets";
const CHECK_COVERAGE: &str = "coverage";

/// 识别入口。
pub fn inspect(
    source: &dyn ContentSource,
    artifact_kind: ArtifactKind,
    source_kind: ArtifactSourceKind,
    display_name: &str,
    now: i64,
    scan_truncated: bool,
) -> ArtifactInspection {
    let texts = load_texts(source);
    let view = View {
        entries: source.entries(),
        texts,
    };

    let stack = detect_stack(&view);
    let mut services = Vec::new();
    for root in candidate_roots(&view) {
        services.extend(candidates_in_root(&view, &root, display_name));
    }
    if services.is_empty() {
        services.push(fallback_candidate(&view, artifact_kind, display_name));
    }
    dedupe_candidates(&mut services);
    services.truncate(limits::MAX_SERVICE_CANDIDATES);
    for (position, candidate) in services.iter_mut().enumerate() {
        if candidate.id.is_empty() {
            candidate.id = format!("candidate-{}", position + 1);
        }
    }

    let build = detect_build(&view, &stack);
    let start: Vec<StartOption> = services.iter().map(start_option_of).collect();
    let ports = collect_ports(&services);
    let health: Vec<HealthGuess> = services
        .iter()
        .flat_map(|candidate| candidate.health.clone())
        .collect();
    let env_keys = collect_env_keys(&view, &services);
    let dependencies = detect_dependencies(&view);

    let truncated = scan_truncated || services.len() >= limits::MAX_SERVICE_CANDIDATES;
    let open_questions = open_questions(&view, &services, artifact_kind);
    let checks = build_checks(&view, &services, truncated, scan_truncated);

    ArtifactInspection {
        artifact_kind,
        source_kind,
        stack,
        build,
        start,
        ports,
        health,
        env_keys,
        dependencies,
        services,
        checks,
        open_questions,
        files_seen: view.entries.len() as u64,
        truncated,
        inspected_at: now,
    }
}

// -- 只读视图 ---------------------------------------------------------------

/// 清单 + 少量文本内容。识别代码只依赖它，因此三种来源行为一致。
struct View<'a> {
    entries: &'a [SourceEntry],
    texts: BTreeMap<String, String>,
}

impl<'a> View<'a> {
    fn text(&self, path: &str) -> Option<&str> {
        self.texts.get(path).map(String::as_str)
    }

    fn has(&self, path: &str) -> bool {
        self.entries.iter().any(|entry| entry.path == path)
    }

    /// 某目录下（`root` 为空 = 清单根）名字匹配的第一个条目。
    fn under(&self, root: &str, name: &str) -> Option<&'a SourceEntry> {
        let lower = name.to_ascii_lowercase();
        self.entries.iter().find(|entry| {
            parent_of(&entry.path) == root && entry.lower_name() == lower && !entry.is_dir
        })
    }

    fn text_under(&self, root: &str, name: &str) -> Option<(&'a str, &str)> {
        let entry = self.under(root, name)?;
        let text = self.text(&entry.path)?;
        Some((entry.path.as_str(), text))
    }

    /// 某子树下第一个扩展名匹配的文件（递归：`target/release/app.jar` 也算）。
    fn first_with_extension(&self, root: &str, extension: &str) -> Option<&'a SourceEntry> {
        self.entries.iter().find(|entry| {
            !entry.is_dir
                && under_root(&entry.path, root)
                && entry.path.to_ascii_lowercase().ends_with(extension)
        })
    }

    /// 某子树下的所有文件（递归、按路径排序，浅的在前）。
    fn files_in(&self, root: &str) -> Vec<&'a SourceEntry> {
        let mut files: Vec<&SourceEntry> = self
            .entries
            .iter()
            .filter(|entry| !entry.is_dir && under_root(&entry.path, root))
            .collect();
        files.sort_by(|left, right| left.path.cmp(&right.path));
        files
    }
}

/// `path` 是否位于 `root` 之下（`root` 为空 = 整个清单）。
fn under_root(path: &str, root: &str) -> bool {
    if root.is_empty() {
        return true;
    }
    path.starts_with(&format!("{root}/"))
}

fn parent_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent,
        None => "",
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn leaf(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_string()
}

/// 读一小批清单文件的内容（有文件数与单文件上限）。
fn load_texts(source: &dyn ContentSource) -> BTreeMap<String, String> {
    let mut wanted: Vec<String> = Vec::new();
    for entry in source.entries() {
        if entry.is_dir || wanted.len() >= limits::MAX_INSPECT_FILES {
            continue;
        }
        if entry.size as usize > limits::MAX_INSPECT_BYTES_PER_FILE {
            continue;
        }
        if !is_wanted_name(&entry.path) {
            continue;
        }
        wanted.push(entry.path.clone());
    }
    let mut texts = BTreeMap::new();
    for (path, bytes) in source.read_many(&wanted, limits::MAX_INSPECT_BYTES_PER_FILE) {
        if let Some(text) = decode_text(&bytes) {
            texts.insert(path, text);
        }
    }
    texts
}

fn is_wanted_name(path: &str) -> bool {
    let lower = basename(path).to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env") {
        return true;
    }
    if lower.starts_with("dockerfile") || lower.starts_with("docker-compose") {
        return true;
    }
    if lower.starts_with("compose.") || lower.starts_with("compose-") {
        return true;
    }
    if lower.starts_with("application.") {
        return true;
    }
    WANTED_NAMES.contains(&lower.as_str())
}

// -- 技术栈 -----------------------------------------------------------------

fn detect_stack(view: &View<'_>) -> StackProfile {
    let mut markers: Vec<String> = Vec::new();
    let mut language = Language::Unknown;
    let mut package_manager = None;
    let mut framework = None;

    if view
        .entries
        .iter()
        .any(|entry| entry.path == "package.json")
        || view
            .entries
            .iter()
            .any(|entry| entry.lower_name() == "package.json")
    {
        language = Language::Node;
        markers.push("package.json".to_string());
        if view.has("pnpm-lock.yaml") {
            package_manager = Some(PackageManager::Pnpm);
            markers.push("pnpm-lock.yaml".to_string());
        } else if view.has("yarn.lock") {
            package_manager = Some(PackageManager::Yarn);
            markers.push("yarn.lock".to_string());
        } else {
            package_manager = Some(PackageManager::Npm);
        }
        if let Some((_, text)) = view.text_under("", "package.json") {
            framework = node_framework(text);
        }
    } else if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_name() == "pom.xml")
    {
        language = Language::Java;
        package_manager = Some(PackageManager::Maven);
        markers.push(entry.path.clone());
        if let Some(text) = view.text(&entry.path) {
            if text.contains("spring-boot") || text.contains("springframework") {
                framework = Some("spring-boot".to_string());
            }
        }
    } else if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_name().starts_with("build.gradle"))
    {
        language = Language::Java;
        package_manager = Some(PackageManager::Gradle);
        markers.push(entry.path.clone());
    } else if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_name() == "go.mod")
    {
        language = Language::Go;
        markers.push(entry.path.clone());
    } else if let Some(entry) = view.entries.iter().find(|entry| {
        matches!(
            entry.lower_name().as_str(),
            "requirements.txt" | "pyproject.toml" | "manage.py"
        )
    }) {
        language = Language::Python;
        package_manager = Some(if entry.lower_name() == "pyproject.toml" {
            PackageManager::Poetry
        } else {
            PackageManager::Pip
        });
        markers.push(entry.path.clone());
    } else if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_name() == "cargo.toml")
    {
        language = Language::Rust;
        package_manager = Some(PackageManager::Cargo);
        markers.push(entry.path.clone());
    } else if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| matches!(entry.lower_name().as_str(), "composer.json"))
    {
        language = Language::Php;
        package_manager = Some(PackageManager::Composer);
        markers.push(entry.path.clone());
    } else if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_name() == "gemfile")
    {
        language = Language::Ruby;
        package_manager = Some(PackageManager::Bundler);
        markers.push(entry.path.clone());
    } else if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_path().ends_with(".csproj"))
    {
        language = Language::Dotnet;
        package_manager = Some(PackageManager::Nuget);
        markers.push(entry.path.clone());
    } else if has_static_assets(view) {
        language = Language::Static;
    }

    StackProfile {
        language,
        package_manager,
        framework,
        markers,
    }
}

/// 从 `package.json` 里读"决定产物形态"的那个名字。
///
/// 既可能是框架（`next` / `vue`），也可能是打包器（`vite`）—— 对"这个 dist
/// 是怎么来的"这个问题，两者都是答案，所以放在同一个字段里，UI 按字符串展示。
fn node_framework(text: &str) -> Option<String> {
    for (needle, name) in [
        ("\"next\"", "next"),
        ("\"nuxt\"", "nuxt"),
        ("\"@nestjs/core\"", "nestjs"),
        ("\"vite\"", "vite"),
        ("\"vue\"", "vue"),
        ("\"react\"", "react"),
        ("\"express\"", "express"),
        ("\"koa\"", "koa"),
        ("\"fastify\"", "fastify"),
    ] {
        if text.contains(needle) {
            return Some(name.to_string());
        }
    }
    None
}

fn has_static_assets(view: &View<'_>) -> bool {
    view.entries
        .iter()
        .any(|entry| entry.lower_name() == "index.html")
}

// -- 候选根 -----------------------------------------------------------------

/// 项目根：**所有直接含项目标记的目录**，去掉被更浅的根包含的那些。
///
/// 这样 monorepo（`apps/web/package.json` + `apps/api/pom.xml`）会得到两个根、
/// 两个服务候选，而不会退化成"整包一个服务"。空串（包根）不遮蔽任何子目录 ——
/// 一个仓库同时有根 `package.json` 与子包是很常见的。
fn candidate_roots(view: &View<'_>) -> Vec<String> {
    let mut roots: BTreeSet<String> = BTreeSet::new();
    for entry in view.entries {
        if entry.is_dir || !is_marker_name(&entry.path) {
            continue;
        }
        roots.insert(parent_of(&entry.path).to_string());
    }
    let candidates: Vec<String> = roots.iter().cloned().collect();
    let mut kept: Vec<String> = Vec::new();
    for root in candidates {
        let nested_inside = kept
            .iter()
            .any(|other| root.starts_with(&format!("{other}/")));
        if !nested_inside {
            kept.push(root);
        }
    }
    if kept.is_empty() {
        kept.push(String::new());
    }
    kept
}

/// 哪些文件名算"这里是一个项目"。
fn is_marker_name(path: &str) -> bool {
    let lower = basename(path).to_ascii_lowercase();
    if lower.ends_with(".jar") {
        return true;
    }
    if lower.starts_with("dockerfile") || lower.starts_with("compose") {
        return true;
    }
    matches!(
        lower.as_str(),
        "package.json"
            | "pom.xml"
            | "build.gradle"
            | "build.gradle.kts"
            | "go.mod"
            | "requirements.txt"
            | "pyproject.toml"
            | "manage.py"
            | "composer.json"
            | "gemfile"
            | "cargo.toml"
            | "index.html"
    )
}

fn candidates_in_root(view: &View<'_>, root: &str, display_name: &str) -> Vec<ServiceCandidate> {
    let base = sanitize_name(&leaf(display_name));
    let prefix = if root.is_empty() {
        base.clone()
    } else {
        sanitize_name(&format!("{base}-{root}"))
    };
    let mut out = Vec::new();

    // 1) Docker Compose：一个 compose 文件的每个 service 各成一个候选。
    let compose = [
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
    ]
    .iter()
    .find_map(|name| view.under(root, name));
    if let Some(entry) = compose {
        let text = view.text(&entry.path).unwrap_or("");
        let parsed = parse_compose(text);
        if !parsed.services.is_empty() {
            let project = sanitize_name(&if root.is_empty() {
                base.clone()
            } else {
                root.to_string()
            });
            for service in &parsed.services {
                let external = service.external_kind.is_some();
                let role = role_for(&service.name, service.image.as_deref(), external);
                let runtime = if let Some((_, port)) = service.external_kind {
                    ServiceRuntime::External {
                        endpoint: format!("{}:{}", sanitize_name(&service.name), port),
                    }
                } else {
                    ServiceRuntime::DockerCompose {
                        compose_path: format!("/{}", entry.path),
                        project_name: project.clone(),
                        service: service.name.clone(),
                    }
                };
                out.push(ServiceCandidate {
                    id: format!("{}/{}/{}", entry.path, project, service.name),
                    name: sanitize_name(&format!("{project}-{}", service.name)),
                    role,
                    service_kind: if external {
                        ServiceKind::ExternalManaged
                    } else {
                        ServiceKind::DockerCompose
                    },
                    runtime,
                    artifact_kind: ArtifactKind::ComposeFile,
                    source_path: root.to_string(),
                    ports: service
                        .ports
                        .iter()
                        .map(|port| PortMapping {
                            host_port: port.0,
                            container_port: port.1,
                            protocol: PortProtocol::Tcp,
                        })
                        .collect(),
                    env_keys: service.env_keys.clone(),
                    dependencies: service.depends_on.clone(),
                    health: Vec::new(),
                    confidence: if external { 90 } else { 95 },
                    evidence: vec![entry.path.clone()],
                    selected_by_default: !external,
                });
            }
            return out;
        }
    }

    // 2) JAR。
    if let Some(entry) = view.first_with_extension(root, ".jar") {
        out.push(ServiceCandidate {
            id: entry.path.clone(),
            name: sanitize_name(&format!("{prefix}-app")),
            role: ServiceRole::Api,
            service_kind: ServiceKind::JavaJar,
            runtime: ServiceRuntime::NativeProcess {
                entry: format!("/{}", entry.path),
                args: Vec::new(),
            },
            artifact_kind: ArtifactKind::Jar,
            source_path: root.to_string(),
            ports: vec![PortMapping {
                host_port: 8080,
                container_port: 8080,
                protocol: PortProtocol::Tcp,
            }],
            env_keys: Vec::new(),
            dependencies: Vec::new(),
            health: vec![HealthGuess {
                kind: HealthKind::Http,
                target: "/actuator/health".to_string(),
                evidence: format!("{}（Spring Boot 惯用）", entry.path),
            }],
            confidence: 80,
            evidence: vec![entry.path.clone()],
            selected_by_default: true,
        });
        return out;
    }

    // 3) 静态站点（含 dist / build / out / public）。
    if let Some((html, static_root, is_build)) = static_site(view, root) {
        let mut build_evidence = vec![html.clone()];
        if is_build {
            if let Some(marker) = view
                .entries
                .iter()
                .find(|entry| entry.lower_name() == "package.json")
            {
                build_evidence.push(marker.path.clone());
            }
        }
        out.push(ServiceCandidate {
            id: format!("{static_root}/index.html"),
            name: sanitize_name(&format!("{prefix}-web")),
            role: ServiceRole::Static,
            service_kind: ServiceKind::StaticNginx,
            runtime: ServiceRuntime::StaticNginx {
                site_name: sanitize_name(&format!("{prefix}-web")),
                root: format!("/{static_root}"),
            },
            artifact_kind: if is_build {
                ArtifactKind::Dist
            } else {
                ArtifactKind::Folder
            },
            source_path: static_root.clone(),
            ports: vec![PortMapping {
                host_port: 80,
                container_port: 80,
                protocol: PortProtocol::Tcp,
            }],
            env_keys: Vec::new(),
            dependencies: Vec::new(),
            health: vec![HealthGuess {
                kind: HealthKind::Http,
                target: "/".to_string(),
                evidence: html.clone(),
            }],
            confidence: 90,
            evidence: build_evidence,
            selected_by_default: true,
        });
        return out;
    }

    // 4) Node。
    if let Some((path, text)) = view.text_under(root, "package.json") {
        let scripts = json_script_names(text);
        let has_start = scripts.iter().any(|name| name == "start");
        out.push(ServiceCandidate {
            id: path.to_string(),
            name: sanitize_name(&format!("{prefix}-api")),
            role: ServiceRole::Api,
            service_kind: ServiceKind::NodeProcess,
            runtime: ServiceRuntime::NativeProcess {
                entry: "node".to_string(),
                args: Vec::new(),
            },
            artifact_kind: ArtifactKind::Folder,
            source_path: root.to_string(),
            ports: vec![PortMapping {
                host_port: 3000,
                container_port: 3000,
                protocol: PortProtocol::Tcp,
            }],
            env_keys: Vec::new(),
            dependencies: Vec::new(),
            health: vec![HealthGuess {
                kind: HealthKind::Tcp,
                target: "3000".to_string(),
                evidence: "Node 默认端口（请确认）".to_string(),
            }],
            confidence: if has_start { 75 } else { 60 },
            evidence: vec![path.to_string()],
            selected_by_default: true,
        });
        return out;
    }

    // 5) Python。
    if let Some((path, _)) = ["requirements.txt", "pyproject.toml", "manage.py"]
        .iter()
        .find_map(|name| view.text_under(root, name))
    {
        out.push(ServiceCandidate {
            id: path.to_string(),
            name: sanitize_name(&format!("{prefix}-app")),
            role: ServiceRole::Api,
            service_kind: ServiceKind::PythonVenv,
            runtime: ServiceRuntime::NativeProcess {
                entry: "python3".to_string(),
                args: Vec::new(),
            },
            artifact_kind: ArtifactKind::Folder,
            source_path: root.to_string(),
            ports: vec![PortMapping {
                host_port: 8000,
                container_port: 8000,
                protocol: PortProtocol::Tcp,
            }],
            env_keys: Vec::new(),
            dependencies: Vec::new(),
            health: vec![HealthGuess {
                kind: HealthKind::Tcp,
                target: "8000".to_string(),
                evidence: "Python/WSGI 惯用端口（请确认）".to_string(),
            }],
            confidence: 65,
            evidence: vec![path.to_string()],
            selected_by_default: true,
        });
        return out;
    }

    // 6) 只有 Dockerfile：交给镜像构建。**必须排在"原生二进制"前面** ——
    //    `Dockerfile` 本身没有扩展名，否则会被误判成一个可执行文件。
    if let Some((path, text)) = view.text_under(root, "Dockerfile") {
        let name = sanitize_name(&format!("{prefix}-app"));
        out.push(ServiceCandidate {
            id: path.to_string(),
            name: name.clone(),
            role: ServiceRole::Api,
            service_kind: ServiceKind::DockerImage,
            runtime: ServiceRuntime::DockerImage {
                image: name.clone(),
                tag: "latest".to_string(),
                container_name: name,
                ports: Vec::new(),
            },
            artifact_kind: ArtifactKind::Dockerfile,
            source_path: root.to_string(),
            ports: dockerfile_expose(text)
                .into_iter()
                .map(|port| PortMapping {
                    host_port: port,
                    container_port: port,
                    protocol: PortProtocol::Tcp,
                })
                .collect(),
            env_keys: Vec::new(),
            dependencies: Vec::new(),
            health: Vec::new(),
            confidence: 85,
            evidence: vec![path.to_string()],
            selected_by_default: true,
        });
        return out;
    }

    // 7) 原生二进制（无扩展名、不带清单语义的文件）。
    if let Some(entry) = view.files_in(root).into_iter().find(|entry| {
        !entry.lower_name().contains('.')
            && entry.size > 0
            && !is_wanted_name(&entry.path)
            && !is_marker_name(&entry.path)
    }) {
        out.push(ServiceCandidate {
            id: entry.path.clone(),
            name: sanitize_name(&format!("{prefix}-app")),
            role: ServiceRole::Api,
            service_kind: ServiceKind::NativeBinary,
            runtime: ServiceRuntime::NativeProcess {
                entry: format!("/{}", entry.path),
                args: Vec::new(),
            },
            artifact_kind: ArtifactKind::Binary,
            source_path: root.to_string(),
            ports: Vec::new(),
            env_keys: Vec::new(),
            dependencies: Vec::new(),
            health: Vec::new(),
            confidence: 55,
            evidence: vec![entry.path.clone()],
            selected_by_default: true,
        });
        return out;
    }

    out
}

fn static_site(view: &View<'_>, root: &str) -> Option<(String, String, bool)> {
    for dir in ["", "dist", "build", "out", "public", "www"] {
        let candidate = match (root.is_empty(), dir.is_empty()) {
            (_, true) => root.to_string(),
            (true, false) => dir.to_string(),
            (false, false) => format!("{root}/{dir}"),
        };
        if let Some(entry) = view
            .entries
            .iter()
            .find(|entry| parent_of(&entry.path) == candidate && entry.lower_name() == "index.html")
        {
            return Some((entry.path.clone(), candidate, !dir.is_empty()));
        }
    }
    None
}

fn fallback_candidate(
    _view: &View<'_>,
    artifact_kind: ArtifactKind,
    display_name: &str,
) -> ServiceCandidate {
    let name = sanitize_name(&leaf(display_name));
    ServiceCandidate {
        id: "candidate-fallback".to_string(),
        name: name.clone(),
        role: ServiceRole::Other,
        service_kind: ServiceKind::NativeBinary,
        runtime: ServiceRuntime::NativeProcess {
            entry: format!("/{name}"),
            args: Vec::new(),
        },
        artifact_kind,
        source_path: String::new(),
        ports: Vec::new(),
        env_keys: Vec::new(),
        dependencies: Vec::new(),
        health: Vec::new(),
        confidence: 10,
        evidence: Vec::new(),
        selected_by_default: false,
    }
}

fn dedupe_candidates(candidates: &mut Vec<ServiceCandidate>) {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    candidates.retain(|candidate| seen.insert(candidate.name.clone()));
}

fn start_option_of(candidate: &ServiceCandidate) -> StartOption {
    match &candidate.runtime {
        ServiceRuntime::StaticNginx { root, .. } => StartOption::NginxSite {
            site_name: candidate.name.clone(),
            root: root.clone(),
        },
        ServiceRuntime::SystemdUnit { unit } => StartOption::SystemdUnit { unit: unit.clone() },
        ServiceRuntime::DockerImage {
            image, tag, ports, ..
        } => StartOption::DockerImage {
            image: image.clone(),
            tag: tag.clone(),
            ports: ports.clone(),
        },
        ServiceRuntime::DockerCompose {
            compose_path,
            project_name,
            service,
        } => StartOption::DockerCompose {
            compose_path: compose_path.clone(),
            project_hint: project_name.clone(),
            services: vec![service.clone()],
        },
        ServiceRuntime::NativeProcess { entry, .. } => match candidate.service_kind {
            ServiceKind::JavaJar => StartOption::Jar { jar: entry.clone() },
            ServiceKind::NodeProcess => StartOption::Node {
                entry: entry.clone(),
                manager: PackageManager::Npm,
            },
            ServiceKind::PythonVenv => StartOption::Python {
                entry: entry.clone(),
                module: false,
            },
            _ => StartOption::Binary {
                entry: entry.clone(),
            },
        },
        ServiceRuntime::External { endpoint } => StartOption::External {
            endpoint_hint: endpoint.clone(),
        },
    }
}

// -- 构建 / 端口 / 环境变量 / 依赖 ------------------------------------------

fn detect_build(view: &View<'_>, stack: &StackProfile) -> Vec<BuildStep> {
    let mut steps = Vec::new();

    if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_name() == "package.json")
    {
        if let Some(text) = view.text(&entry.path) {
            // 只认脚本**名**：`build` / `compile` 都能产出可部署产物。
            if let Some(script) = json_script_names(text)
                .into_iter()
                .find(|name| name == "build" || name == "compile")
            {
                steps.push(BuildStep::NpmScript {
                    manager: stack.package_manager.unwrap_or(PackageManager::Npm),
                    script,
                });
            }
        }
    }
    if view
        .entries
        .iter()
        .any(|entry| entry.lower_name() == "pom.xml")
    {
        steps.push(BuildStep::Maven {
            goals: vec!["package".to_string()],
            wrapper: view
                .entries
                .iter()
                .any(|entry| entry.lower_name() == "mvnw"),
        });
    }
    if view
        .entries
        .iter()
        .any(|entry| entry.lower_name().starts_with("build.gradle"))
    {
        steps.push(BuildStep::Gradle {
            tasks: vec!["build".to_string()],
            wrapper: view
                .entries
                .iter()
                .any(|entry| entry.lower_name() == "gradlew"),
        });
    }
    if view
        .entries
        .iter()
        .any(|entry| entry.lower_name() == "cargo.toml")
    {
        steps.push(BuildStep::Cargo {
            release: true,
            target: None,
        });
    }
    if view
        .entries
        .iter()
        .any(|entry| entry.lower_name() == "go.mod")
    {
        steps.push(BuildStep::GoBuild {
            package: "./...".to_string(),
            output: None,
        });
    }
    if let Some(entry) = view
        .entries
        .iter()
        .find(|entry| entry.lower_name() == "requirements.txt")
    {
        steps.push(BuildStep::PythonVenv {
            requirements: entry.path.clone(),
        });
    }
    if let Some((path, _)) = view.text_under("", "Dockerfile") {
        steps.push(BuildStep::DockerBuild {
            dockerfile: path.to_string(),
            context: parent_of(path).to_string(),
        });
    }

    if steps.is_empty() {
        steps.push(BuildStep::None);
    }
    steps
}

mod checks;
pub use checks::*;
