impl SystemUnit {
    fn matches(&self, base: &str) -> bool {
        self.aliases.iter().any(|a| a.eq_ignore_ascii_case(base))
            || self
                .prefixes
                .iter()
                .any(|p| base.to_ascii_lowercase().starts_with(p))
    }
}

fn unit_basename(unit: &str) -> String {
    unit.trim()
        .trim_end_matches(".service")
        .trim_end_matches(".timer")
        .trim_end_matches(".socket")
        .split('@')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// 从**镜像名**识别服务（docker / k8s 容器共用）。
///
/// 归一化 basename 后**精确匹配**目录别名。识别不出返回 `None` ——
/// `company/redis-proxy-api` 这类业务镜像绝不因为包含 "redis" 被误判。
pub fn identify_image(image: &str) -> Option<ServiceIdentity> {
    find_by_image(image).map(|entry| ServiceIdentity {
        id: entry.id,
        label: entry.label,
        group: entry.group,
    })
}

/// 从 **systemd 单元名**识别服务。识别不出返回 `None`。
///
/// 先查"操作系统自带"表（明确不属于用户项目），再查产品目录。
pub fn identify_unit(unit: &str) -> Option<ServiceIdentity> {
    let base = unit_basename(unit);
    if base.is_empty() {
        return None;
    }
    if let Some(sys) = SYSTEM_UNITS.iter().find(|sys| sys.matches(&base)) {
        return Some(ServiceIdentity {
            id: sys.id,
            label: sys.label,
            group: sys.group,
        });
    }
    find_by_unit(unit).map(|entry| ServiceIdentity {
        id: entry.id,
        label: entry.label,
        group: entry.group,
    })
}

/// 从**可执行文件路径**识别服务（`/usr/bin/redis-server` → Redis）。
pub fn identify_executable(exec_path: &str) -> Option<ServiceIdentity> {
    find_by_executable(exec_path).map(|entry| ServiceIdentity {
        id: entry.id,
        label: entry.label,
        group: entry.group,
    })
}

/// 语言运行时 / 进程管理器技术（**不是**基础设施类别，用于应用实例标注）。
///
/// 镜像 `node:20-alpine`、单元 `pm2-root.service`、可执行 `/usr/bin/pm2`
/// 都指向"这是一个业务运行时"，但它们本身不构成基础设施。
/// 第四列是**明确命名空间前缀**（仅 `pm2-` 这类固定命名约定：
/// PM2 为每个用户生成 `pm2-<user>.service`）。
static RUNTIME_TECH: &[(&str, &[&str], &str, &[&str])] = &[
    (
        "node",
        &[
            "node",
            "nodejs",
            "node20",
            "node18",
            "node22",
            "bun",
            "deno",
            "pm2",
            "pm2-runtime",
            "tsx",
        ],
        "Node.js",
        &["pm2-"],
    ),
    (
        "java",
        &[
            "java",
            "openjdk",
            "temurin",
            "eclipse-temurin",
            "adoptopenjdk",
            "jdk",
            "zulu",
            "bellsoft",
            "graalvm",
            "jre",
        ],
        "Java",
        &[],
    ),
    (
        "python",
        &[
            "python", "python3", "pypy", "uvicorn", "gunicorn", "uwsgi", "celery",
        ],
        "Python",
        &[],
    ),
    ("go", &["go", "golang"], "Go", &[]),
    ("rust", &["rust"], "Rust", &[]),
    ("php", &["php", "php-fpm"], "PHP", &[]),
    ("dotnet", &["dotnet", "aspnet", "aspnetcore"], ".NET", &[]),
    (
        "ruby",
        &["ruby", "puma", "puma-worker", "rails"],
        "Ruby",
        &[],
    ),
];

/// 识别**语言运行时技术**。输入可以是镜像名 / 单元名 / 可执行路径，
/// 内部统一归一化成 basename 后精确匹配（外加 `pm2-` 等固定命名前缀）。
pub fn identify_runtime_tech(raw: &str) -> Option<DetectedTechnology> {
    // 统一归一化：镜像去 registry/tag，单元去后缀，路径取末段。
    let mut name = raw.trim();
    if let Some((head, _)) = name.split_once('@') {
        name = head;
    }
    let name = match name.rsplit_once(':') {
        Some((head, tail)) if !tail.contains('/') => head,
        _ => name,
    };
    let base = name
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim_end_matches(".service")
        .trim_end_matches(".timer")
        .split('@')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if base.is_empty() {
        return None;
    }
    RUNTIME_TECH
        .iter()
        .find(|(_, aliases, _, prefixes)| {
            aliases.iter().any(|a| a.eq_ignore_ascii_case(&base))
                || prefixes.iter().any(|p| base.starts_with(p))
        })
        .map(|(id, _, label, _)| DetectedTechnology {
            id: (*id).to_string(),
            label: (*label).to_string(),
        })
}

/// systemd 单元文件路径是否属于**包管理器安装的系统单元**。
///
/// `/usr/lib/systemd/system` 与 `/lib/systemd/system` 是发行版/包管理器的目录；
/// `/etc/systemd/system` 才是管理员自建服务的位置。这条比单元名更可靠 ——
/// 同一个名字 `redis.service` 可能是系统装的，也可能是管理员手写的。
pub fn is_system_unit_path(fragment_path: &str) -> bool {
    fragment_path.starts_with("/usr/lib/systemd/system/")
        || fragment_path.starts_with("/lib/systemd/system/")
        || fragment_path.starts_with("/usr/share/systemd/")
        || fragment_path.starts_with("/snap/")
}

/// 该 systemd 单元是否为**操作系统自带**（不是管理员自建的业务服务）。
pub fn is_os_unit(unit: &str) -> bool {
    let base = unit_basename(unit);
    if base.is_empty() {
        return false;
    }
    SYSTEM_UNITS.iter().any(|sys| sys.matches(&base))
}

/// 从**端口**猜测服务。只在没有镜像/单元线索时使用，且只认极少数"事实上
/// 已成标准"的端口。识别不出返回 `None` —— 端口可以任意改，绝不硬猜。
pub fn identify_port(port: u16) -> Option<ServiceIdentity> {
    find_catalog_entry_by_port(port).map(|entry| ServiceIdentity {
        id: entry.id,
        label: entry.label,
        group: entry.group,
    })
}

/// 端口辅助识别：只查目录表里的"事实上标准"端口。
fn find_catalog_entry_by_port(port: u16) -> Option<&'static ServiceCatalogEntry> {
    match port {
        3306 | 3307 => find_catalog_entry("mysql"),
        5432 | 5433 => find_catalog_entry("postgres"),
        6379 | 6380 => find_catalog_entry("redis"),
        11211 => find_catalog_entry("memcached"),
        27017 => find_catalog_entry("mongodb"),
        5672 | 15672 => find_catalog_entry("rabbitmq"),
        9092 => find_catalog_entry("kafka"),
        2181 => find_catalog_entry("zookeeper"),
        9200 | 9300 => find_catalog_entry("elasticsearch"),
        2379 | 2380 => find_catalog_entry("etcd"),
        _ => None,
    }
}

/// 从配置文件路径猜测服务（`/etc/mysql/my.cnf`、`/etc/nginx/nginx.conf` …）。
///
/// **只是辅助证据**：管理员可以把 MySQL 配置放到任何地方，端口/配置永远
/// 不能单独决定业务角色。
pub fn identify_config_path(path: &str) -> Option<ServiceIdentity> {
    let lower = path.to_ascii_lowercase();
    CATALOG
        .iter()
        .find(|entry| {
            entry
                .config_patterns
                .iter()
                .any(|pattern| lower.contains(pattern))
        })
        .map(|entry| ServiceIdentity {
            id: entry.id,
            label: entry.label,
            group: entry.group,
        })
}

/// 端口的常见用途（用于 UI 着色与 tooltip），识别不出返回 `None`。
pub fn port_hint(port: u16) -> Option<&'static str> {
    identify_port(port).map(|service| service.label)
}

/// 镜像名归一化：去掉 registry 主机、命名空间前缀与 tag/digest，
/// 只留"软件名"那一段，便于精确匹配。
///
/// `docker.io/library/nginx:1.24` → `nginx`
/// `registry.k8s.io/pause:3.9`    → `pause`
/// `bitnami/mysql:8.0`            → `mysql`
fn image_name(image: &str) -> String {
    let mut value = image.trim();
    // 去掉 digest / tag。
    if let Some((head, _)) = value.split_once('@') {
        value = head;
    }
    let without_tag = match value.rsplit_once(':') {
        // 只有形如 `host:5000/repo` 里的端口冒号才会被误伤：冒号后必须不含 `/`。
        Some((head, tail)) if !tail.contains('/') => head,
        _ => value,
    };
    // 取最后一段路径作为软件名。
    without_tag
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

// ---------------------------------------------------------------------------
// 宿主路径归属判定
// ---------------------------------------------------------------------------

/// **操作系统自带**的路径前缀。落在这些前缀下的目录属于发行版/包管理器，
/// 不是用户的项目 —— 即使里面躺着 `package.json`。
///
/// 注意：`/usr/local` 本身是合法的项目根（`/usr/local/myapp` 很常见），所以
/// 这里列的是它的**子目录** `/usr/local/lib`、`/usr/local/share`。
const SYSTEM_PREFIXES: &[&str] = &[
    "/usr/lib",
    "/usr/lib32",
    "/usr/lib64",
    "/usr/libexec",
    "/usr/share",
    "/usr/src",
    "/usr/include",
    "/usr/local/lib",
    "/usr/local/share",
    "/usr/local/include",
    "/lib",
    "/lib32",
    "/lib64",
    "/libexec",
    "/bin",
    "/sbin",
    "/etc",
    "/boot",
    "/proc",
    "/sys",
    "/dev",
    "/run",
    "/snap",
    "/var/lib",
    "/var/cache",
    "/var/log",
    "/var/spool",
    "/var/snap",
    "/var/tmp",
    "/tmp",
    "/lost+found",
    "/nix",
    "/gnu",
    "/sysroot",
    "/cdrom",
    "/media",
];

/// 语言运行时 / 包管理器的缓存与依赖目录。出现在路径**任何一层**都说明这个
/// 目录是依赖树的一部分，而不是项目根。
const RUNTIME_DIR_NAMES: &[&str] = &[
    "node_modules",
    "site-packages",
    "dist-packages",
    "__pycache__",
    ".venv",
    "venv",
    ".cache",
    ".cargo",
    ".rustup",
    ".nvm",
    ".pyenv",
    ".rbenv",
    ".sdkman",
    ".gradle",
    ".m2",
    ".npm",
    ".yarn",
    ".pnpm-store",
    ".composer",
    ".gem",
    ".bundle",
    ".terraform",
    ".vscode-server",
    ".local/share",
];

/// 该路径是否属于**操作系统自带的目录**（不是用户的项目）。
pub fn is_system_path(path: &str) -> bool {
    if !path.starts_with('/') {
        return false;
    }
    SYSTEM_PREFIXES
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")))
}

/// 该路径是否位于语言运行时 / 包管理器的依赖或缓存目录里。
pub fn is_runtime_dependency_path(path: &str) -> bool {
    path.split('/').any(|segment| {
        RUNTIME_DIR_NAMES
            .iter()
            .any(|name| segment.eq_ignore_ascii_case(name))
    })
}

/// 该路径能否作为"项目候选"的根。
///
/// 返回 `false` 的理由会写入 `reason`，供前端解释"为什么没列出它"。
pub fn is_plausible_project_root(path: &str) -> Result<(), String> {
    if is_system_path(path) {
        return Err("属于操作系统自带目录，不是业务项目".to_string());
    }
    if is_runtime_dependency_path(path) {
        return Err("位于语言依赖或缓存目录内".to_string());
    }
    Ok(())
}

/// 实例运行的**位置**：宿主机进程 / Docker / Kubernetes。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceRuntime {
    /// 直接跑在宿主机上（systemd / 裸进程 / 宿主机 Nginx）。
    Host,
    /// Docker / Podman 容器（含 Compose）。
    Container,
    /// Kubernetes 工作负载（Pod 里的容器）。
    Kubernetes,
}

impl Default for InstanceRuntime {
    /// 缺省值取"宿主机"：在容器归属被追踪之前，所有实例都按直接跑在机器上处理，
    /// 这与历史数据的语义一致。
    fn default() -> Self {
        InstanceRuntime::Host
    }
}

impl InstanceRuntime {
    pub fn label(self) -> &'static str {
        match self {
            InstanceRuntime::Host => "宿主机",
            InstanceRuntime::Container => "Docker 容器",
            InstanceRuntime::Kubernetes => "Kubernetes",
        }
    }
}

/// Kubernetes 容器名前缀。kubelet 用 docker/containerd 运行时创建的容器名形如
/// `k8s_<容器名>_<Pod 名>_<命名空间>_<UID>_<重启次数>`；Pod 沙箱容器则叫
/// `k8s_POD_<Pod>_<ns>_...`。**仅凭容器名就能判断它归属 k8s**，不需要额外命令。
const K8S_CONTAINER_PREFIX: &str = "k8s_";

/// 从容器名判断是否属于 Kubernetes 工作负载，并解析出 pod / namespace。
///
/// 这解答了"Docker 里跑的到底是普通容器还是 k8s 的 Pod"：同一台机器上
/// `docker ps` 会同时看到两者，容器名是唯一的区分依据。
pub fn parse_k8s_container_name(name: &str) -> Option<K8sContainer> {
    let rest = name.strip_prefix(K8S_CONTAINER_PREFIX)?;
    let mut parts = rest.splitn(5, '_');
    let container = parts.next()?.to_string();
    let pod = parts.next()?.to_string();
    let namespace = parts.next()?.to_string();
    if container.is_empty() || pod.is_empty() || namespace.is_empty() {
        return None;
    }
    Some(K8sContainer {
        // `k8s_POD_...` 是 Pod 的沙箱（pause）容器，它没有业务进程，
        // 不代表任何服务。
        is_sandbox: container == "POD",
        container,
        pod,
        namespace,
    })
}

/// 从 `k8s_` 容器名解析出的归属信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct K8sContainer {
    pub container: String,
    pub pod: String,
    pub namespace: String,
    /// `true` = Pod 的 pause 沙箱容器，不代表具体服务。
    pub is_sandbox: bool,
}

impl K8sContainer {
    /// k8s 里的稳定实例名：`namespace/pod[/container]`。
    pub fn qualified_name(&self) -> String {
        if self.is_sandbox {
            format!("{}/{}", self.namespace, self.pod)
        } else {
            format!("{}/{}/{}", self.namespace, self.pod, self.container)
        }
    }
}
