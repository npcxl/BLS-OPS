//! The closed set of management actions BLS-OPS will ever run on a server.
//!
//! This enum is the complete list — it is intentionally closed, and no variant
//! accepts a free-form command string. Adding an action means touching this
//! file, which is the point: the audit surface is one `match`.

use std::fmt;
use std::time::Duration;

use anyhow::{anyhow, Result};

use super::deploy::validate_deploy_step;
use super::validate::{
    is_within, shell_quote, validate_abs_path, validate_cert_name, validate_container,
    validate_email, validate_hostname, validate_http_url, validate_image, validate_lines,
    validate_octal_mode, validate_port, validate_remote_paths, validate_site_name, validate_unit,
};

// -- Fixed command constants --------------------------------------------------

const LIST_SERVICES: &str =
    "systemctl list-units --type=service --all --no-legend --no-pager --plain";
const LIST_UNIT_FILES: &str = "systemctl list-unit-files --type=service --no-legend --no-pager";

/// find 谓词：只匹配项目标志（清单/部署文件），以及 `.git`/`src`/`app` 目录。
/// 两次 marker 扫描（固定根目录与定向目录）共用，保证评分语义一致。
// 项目标志的 `find` 谓词：只匹配"像项目"的名字 —— 构建清单、容器/进程编排
// 描述、锁文件、说明文件、入口文件与源码目录，**从不枚举普通文件**。
// 注意 `.sln` / `.csproj` / `.fsproj` 的前缀是任意项目名，只能按后缀匹配；
// 这些名字会原样进入 `score_candidate`，后者统一转小写后再比对。
const PROJECT_MARKER_PREDICATE: &str = "\
\\( -type f \\( \
-name pom.xml -o -name build.gradle -o -name build.gradle.kts \
-o -name package.json -o -name Cargo.toml -o -name go.mod \
-o -name pyproject.toml -o -name setup.py -o -name requirements.txt \
-o -name composer.json -o -name Dockerfile -o -name docker-compose.yml \
-o -name compose.yaml -o -name compose.yml -o -name Procfile \
-o -name nginx.conf -o -name package-lock.json -o -name pnpm-lock.yaml \
-o -name yarn.lock -o -name Cargo.lock -o -name poetry.lock \
-o -name README.md -o -name .env.example \
-o -name index.js -o -name main.go -o -name main.py -o -name Application.java \
-o -name '*.sln' -o -name '*.csproj' -o -name '*.fsproj' \
\\) -o -type d \\( \
-name .git -o -name src -o -name app -o -name .github -o -name systemd \
\\) \\)";

// NOTE: these `--format` templates are **quoted**. They contain `|`, which the
// remote shell would otherwise read as a pipe — `docker ps … --format {{.ID}}|
// {{.Names}}` would pipe the listing into a command called `{{.Names}}` and
// fail with "command not found" (exit 127). Single quotes keep the whole
// Go template as one literal argument.
const DOCKER_PS: &str =
    "docker ps -a --no-trunc --format '{{.ID}}|{{.Names}}|{{.Image}}|{{.Status}}|{{.State}}|{{.Ports}}|{{.CreatedAt}}'";
const DOCKER_IMAGES: &str =
    "docker images --format '{{.ID}}|{{.Repository}}|{{.Tag}}|{{.Size}}|{{.CreatedSince}}'";
const DOCKER_STATS: &str =
    "docker stats --no-stream --format '{{.Name}}|{{.CPUPerc}}|{{.MemUsage}}|{{.MemPerc}}|{{.NetIO}}|{{.BlockIO}}'";
const NGINX_LIST_SITES: &str =
    "sh -c 'ls -1 /etc/nginx/sites-available 2>/dev/null; echo ---AVAILABLE---; ls -1 /etc/nginx/conf.d 2>/dev/null; echo ---CONFD---; ls -1 /etc/nginx/sites-enabled 2>/dev/null; echo ---ENABLED---'";

// Kubernetes。两条都是**只读**命令，且带 `-o custom-columns` 固定列，不依赖
// jq 之类的额外工具。列名前缀（CUSTOM-CONNECTION 之类）由 kubectl 自动生成，
// 解析侧只按空白切分取值，不认表头。
// `--no-headers` 省掉表头；`2>/dev/null` 让"连不上集群"表现为非零退出，
// 而不是把报错文本喂给解析器。
const KUBE_NODES: &str = "kubectl get nodes --no-headers 2>/dev/null";
const KUBE_PODS: &str = "kubectl get pods --all-namespaces --no-headers -o custom-columns=NS:.metadata.namespace,NAME:.metadata.name,STATUS:.status.phase,IMAGES:.spec.containers[*].image 2>/dev/null";

/// Directories an Nginx capability may touch.
const NGINX_ROOTS: &[&str] = &["/etc/nginx", "/usr/local/nginx/conf"];

pub fn require_nginx_path(path: &str) -> Result<()> {
    if NGINX_ROOTS.iter().any(|root| is_within(path, root)) {
        Ok(())
    } else {
        Err(anyhow!(
            "只能操作 Nginx 配置目录（{}）下的文件：{path}",
            NGINX_ROOTS.join("、")
        ))
    }
}

// -- Actions -----------------------------------------------------------------

/// A management action the WebView may request.
#[derive(Debug, Clone)]
pub enum Capability {
    // Discovery
    /// `uname -s` — the authoritative "is this Linux" check.
    Uname,
    /// Reads `/etc/os-release` for a human-readable distribution name.
    OsRelease,
    /// `command -v <tool>` for an optional tool.
    Probe(ProbeTool),
    /// Prints `<tool> --version` only if the tool exists. Used to collect
    /// runtime/build-tool versions during capability recognition.
    ToolVersion(ProbeTool),
    /// First-layer capability probe: OS/arch/kernel/user/init/security/cgroup in
    /// one fixed invocation. Never runs any Docker/Nginx command — those only
    /// run once their capability is confirmed by `probe_capabilities`.
    CapabilitySystemInfo,

    // systemd
    ListServices,
    /// Enabled-at-boot state for every service, in one call.
    ListUnitFiles,
    ServiceAction {
        action: ServiceAction,
        unit: String,
    },
    /// `systemctl status` for one unit.
    ServiceStatus {
        unit: String,
    },

    // journald
    /// `priority` is the maximum syslog level to include (0 emerg … 7 debug).
    Journal {
        unit: Option<String>,
        lines: u32,
        priority: Option<u8>,
    },
    JournalDiskUsage,

    // Docker
    DockerPs,
    DockerImages,
    DockerStats,
    DockerLogs {
        container: String,
        lines: u32,
    },
    DockerInspect {
        container: String,
    },
    /// `docker ps` 的**结构化**输出：一行一个 JSON 对象，含 labels、端口
    /// 映射与挂载。环境探测（`env_probe`）用它替代"解析 `docker ps` 文本"——
    /// 容器名与挂载路径都可能带空格，文本切分不可靠。只读。
    DockerPsJson,
    /// 问一句"容器里有没有 nginx 可执行文件"。只读，且只对候选容器执行。
    ContainerHasNginx {
        container: String,
    },
    /// `docker inspect` for a batch of containers (≤ 20 per call), one JSON
    /// object per line. Used by the deployment-instance collector to deep-query
    /// every container listed by `docker ps`.
    DockerInspectMany {
        containers: Vec<String>,
    },
    ContainerAction {
        action: ContainerAction,
        container: String,
    },
    ImageRemove {
        image: String,
    },
    /// Removes stopped containers and dangling images.
    SystemPrune,

    // Nginx
    NginxVersion,
    NginxListSites,
    /// Reads one config file. `path` must live under an Nginx directory.
    NginxReadConfig {
        path: String,
    },
    /// Copies a config aside before an edit, so a mistake is recoverable.
    NginxBackup {
        path: String,
    },
    NginxTest,
    NginxReload,
    /// Adds or removes the `sites-enabled` symlink for a site.
    NginxSetSiteEnabled {
        site: String,
        enable: bool,
    },

    // Project discovery — deployment-instance-first (read-only).
    //
    // 第一轮"部署实例优先发现"：先由 `deployment_collector` 枚举真实部署实例
    // （Docker/systemd/Nginx，仅当能力探测确认安装后才执行其命令），再对实例给出
    // 的候选路径做**定向** marker 扫描（`ProjectDirMarkers`）。第二轮用固定根目录
    // 的 marker-only 扫描（`ProjectMarkerScan`）补充"已上传但未部署"的源码。
    // 任何命令都不再全量枚举普通文件。
    /// 第二轮补充扫描：只在固定源码根目录中查找项目标志文件，不枚举普通文件。
    ProjectMarkerScan,
    /// 第一轮定向扫描：对部署实例给出的候选目录做 marker-only find。
    /// 路径必须是已校验的绝对路径（来自服务器上真实实例的输出）。
    ProjectDirMarkers {
        paths: Vec<String>,
    },
    /// `systemctl show` 一批服务单元（仅 systemd 能力确认后执行）。
    /// 输出 Id/FragmentPath/WorkingDirectory/ExecStart/EnvironmentFiles。
    SystemdShowUnits {
        units: Vec<String>,
    },
    /// `nginx -T`：读取生效配置（仅 nginx 能力确认后执行）。
    NginxEffectiveConfig,
    /// `ss -tlnp`：监听端口 → PID 关联（Nginx proxy_pass 反查进程 cwd）。
    ListenSockets,
    /// `readlink -f /proc/<pid>/cwd`：把监听端口解析到项目目录。
    ProcCwd {
        pid: u32,
    },
    /// `kubectl get nodes --no-headers`：确认 kubectl **真的连得上**一个集群。
    /// 只装了 kubectl 客户端不等于这台机器在集群里，所以收集前必须先问一句。
    KubeNodes,
    /// `kubectl get pods --all-namespaces` 的自定义列：
    /// 命名空间 / Pod / 状态 / 镜像列表。用于枚举 k8s 工作负载。
    KubePods,

    // Files / deployments
    /// Reads a text file (log tailing, config viewing).
    ReadFile {
        path: String,
    },
    /// Last `lines` lines of a file.
    TailFile {
        path: String,
        lines: u32,
    },
    /// One validated deployment step.
    DeployStep {
        step: String,
        root: String,
    },

    // P5.3 / P5.4 — typed deployment actions.
    //
    // 这些是"部署执行器"能做的**全部**远程写操作。每个变体只接受结构化参数，
    // 命令文本仍然只在这个文件的 `command()` 里生成一次（见模块文档的三条规则）。
    // 部署动作枚举（`deployment::action::DeploymentAction`）到 capability 的映射
    // 是显式的、穷尽的，因此"新增一种部署动作"必然触碰这里 —— 审计面没有扩大。
    /// `mkdir -p` —— 建目录与提升版本的"准备发布目录"。
    MakeDirs {
        path: String,
    },
    /// `chmod <octal>` —— 只允许 600/640/644/700/750/755，防止把配置放成 777。
    Chmod {
        path: String,
        mode: u32,
    },
    /// `sha256sum` —— 制品上传后校验内容。判定在 Rust 侧做，shell 只报数。
    Checksum {
        path: String,
    },
    /// `ln -sfn` —— 原子切换版本软链（先指新目录，再删旧链接）。
    SymlinkForce {
        link: String,
        target: String,
    },
    /// 解包归档到目录（unzip / tar），格式是显式枚举。
    ExtractArchive {
        archive: String,
        dest: String,
        format: ArchiveFormat,
    },
    /// `docker build` —— 上下文与 Dockerfile 都必须是绝对路径，且后者在上下文内。
    DockerBuild {
        context: String,
        dockerfile: String,
        tag: String,
    },
    /// `docker pull` —— 镜像引用走 `validate_image`。
    DockerPull {
        image: String,
    },
    /// `docker compose up -d` —— 只起指定服务，不做全栈 `up`。
    ComposeUp {
        file: String,
        project: String,
        services: Vec<String>,
    },
    /// `docker compose down` —— 回滚时收掉本次起来的栈。
    ComposeDown {
        file: String,
        project: String,
    },
    /// `getent ahosts` —— DNS 解析验证（V1 只做验证，不调用任何 DNS 服务商 API）。
    ResolveHost {
        hostname: String,
    },
    /// `curl -o /dev/null -w '%{http_code}'` —— HTTP 健康检查，返回状态码。
    HttpProbe {
        url: String,
        timeout_secs: u32,
    },
    /// `ss -H -tln 'sport = :<port>'` —— TCP 健康检查（只判本机是否在监听）。
    ///
    /// 刻意不支持任意远端地址：`ss` 只能看本机，而"用 bash 的 /dev/tcp 探远端"
    /// 会把命令文本变成可变的东西。远端可达性交给 HTTP 检查或 Nginx 侧。
    CheckTcpPort {
        port: u16,
    },
    /// `certbot certonly --webroot` —— HTTP-01 签发。泛域名不允许走这里（见
    /// `deployment::exec::ssl` 的策略判定：泛域名只允许 DNS-01，而 DNS-01 在 V1
    /// 只产出人工指引 + 解析验证）。
    CertbotIssue {
        domains: Vec<String>,
        email: String,
        webroot: String,
    },
    /// `certbot renew` —— 续期（幂等：未到期时 certbot 自己跳过）。
    CertbotRenew {
        cert_name: Option<String>,
    },
    /// `readlink -f` —— 读出"当前版本"软链指向哪里（回滚要靠它定位上一版）。
    ReadLink {
        path: String,
    },
    /// `rm -rf` —— **只用于清理发布目录里的旧版本**。参数校验之外，
    /// 执行器还会要求路径落在发布根之下且是一个版本目录名。
    RemoveDirectory {
        path: String,
    },

    // P4 command centre — read-only system snapshots (knowledge base exec).
    /// `ps` with **comm only** — never `args`, which would leak passwords and
    /// connection strings from other users' command lines into the UI.
    ProcessList,
    /// `df -hP` — POSIX output so the columns are stable across distros.
    DiskFree,
    /// `free -m` for the memory summary line.
    MemoryInfo,
    /// Single-line `uptime` (load average + uptime).
    UptimeInfo,
    /// `git -C <path> status --porcelain=v2 -b`. Path is a validated absolute
    /// path; output is machine-readable, no paging.
    GitStatus {
        path: String,
    },
}

/// Tools that `probe_capabilities` may detect. Each maps to a fixed command
/// name used by `Capability::Probe` (existence check) and `Capability::ToolVersion`
/// (version string). All are whitelisted — no free-form command is ever built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeTool {
    // 包管理器
    Apt,
    Dnf,
    Yum,
    Apk,
    Pacman,
    Zypper,
    Brew,
    Winget,
    Choco,
    // 运行时
    Java,
    Node,
    Python,
    Go,
    Rustc,
    Php,
    Dotnet,
    Ruby,
    // 版本管理器
    Nvm,
    Fnm,
    Pyenv,
    Uv,
    Sdkman,
    Rustup,
    // 构建工具
    Maven,
    Gradle,
    Npm,
    Pnpm,
    Yarn,
    Cargo,
    Pip,
    Poetry,
    Composer,
    // 服务管理
    Systemctl,
    Openrc,
    Supervisor,
    Pm2,
    Runit,
    Sc,
    // 容器与编排
    Docker,
    DockerCompose,
    Podman,
    Containerd,
    Kubectl,
    K3s,
    Helm,
    Nomad,
    // 网关
    Nginx,
    Apache,
    Caddy,
    Traefik,
    Haproxy,
    Iis,
    // 数据中间件
    Mysql,
    Psql,
    Redis,
    Mongo,
    Elasticsearch,
    Rabbitmq,
    Kafka,
    // 其他
    Git,
    Journalctl,
    // P5.4 部署执行需要的工具（探测存在性，命令本身仍是固定模板）
    Curl,
    Certbot,
    Unzip,
    Tar,
    Dig,
    /// `sha256sum`（coreutils）—— 制品校验用。
    Sha256Sum,
}

/// 归档格式（解包用）。显式枚举，不做"MIME/扩展名推断"。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    TarGz,
}

impl ProbeTool {
    /// The binary name used by `command -v` and version probes.
    pub fn name(self) -> &'static str {
        match self {
            ProbeTool::Apt => "apt-get",
            ProbeTool::Dnf => "dnf",
            ProbeTool::Yum => "yum",
            ProbeTool::Apk => "apk",
            ProbeTool::Pacman => "pacman",
            ProbeTool::Zypper => "zypper",
            ProbeTool::Brew => "brew",
            ProbeTool::Winget => "winget",
            ProbeTool::Choco => "choco",
            ProbeTool::Java => "java",
            ProbeTool::Node => "node",
            ProbeTool::Python => "python3",
            ProbeTool::Go => "go",
            ProbeTool::Rustc => "rustc",
            ProbeTool::Php => "php",
            ProbeTool::Dotnet => "dotnet",
            ProbeTool::Ruby => "ruby",
            ProbeTool::Nvm => "nvm",
            ProbeTool::Fnm => "fnm",
            ProbeTool::Pyenv => "pyenv",
            ProbeTool::Uv => "uv",
            ProbeTool::Sdkman => "sdk",
            ProbeTool::Rustup => "rustup",
            ProbeTool::Maven => "mvn",
            ProbeTool::Gradle => "gradle",
            ProbeTool::Npm => "npm",
            ProbeTool::Pnpm => "pnpm",
            ProbeTool::Yarn => "yarn",
            ProbeTool::Cargo => "cargo",
            ProbeTool::Pip => "pip3",
            ProbeTool::Poetry => "poetry",
            ProbeTool::Composer => "composer",
            ProbeTool::Systemctl => "systemctl",
            ProbeTool::Openrc => "openrc",
            ProbeTool::Supervisor => "supervisorctl",
            ProbeTool::Pm2 => "pm2",
            ProbeTool::Runit => "runsv",
            ProbeTool::Sc => "sc",
            ProbeTool::Docker => "docker",
            ProbeTool::DockerCompose => "docker-compose",
            ProbeTool::Podman => "podman",
            ProbeTool::Containerd => "containerd",
            ProbeTool::Kubectl => "kubectl",
            ProbeTool::K3s => "k3s",
            ProbeTool::Helm => "helm",
            ProbeTool::Nomad => "nomad",
            ProbeTool::Nginx => "nginx",
            ProbeTool::Apache => "apache2",
            ProbeTool::Caddy => "caddy",
            ProbeTool::Traefik => "traefik",
            ProbeTool::Haproxy => "haproxy",
            ProbeTool::Iis => "iisreset",
            ProbeTool::Mysql => "mysql",
            ProbeTool::Psql => "psql",
            ProbeTool::Redis => "redis-server",
            ProbeTool::Mongo => "mongod",
            ProbeTool::Elasticsearch => "elasticsearch",
            ProbeTool::Rabbitmq => "rabbitmqctl",
            ProbeTool::Kafka => "kafka-server-start",
            ProbeTool::Git => "git",
            ProbeTool::Journalctl => "journalctl",
            ProbeTool::Curl => "curl",
            ProbeTool::Certbot => "certbot",
            ProbeTool::Unzip => "unzip",
            ProbeTool::Tar => "tar",
            ProbeTool::Dig => "dig",
            ProbeTool::Sha256Sum => "sha256sum",
        }
    }

    /// The flag used to request a version string. Most tools accept `--version`;
    /// a few (Go) require a subcommand.
    pub fn version_flag(self) -> &'static str {
        match self {
            ProbeTool::Go => "version",
            ProbeTool::Sdkman => "--version",
            _ => "--version",
        }
    }
}

impl fmt::Display for ProbeTool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    Reload,
    Enable,
    Disable,
}

impl ServiceAction {
    /// The systemd verb. Not user-facing: this is what reaches the shell.
    pub fn verb(self) -> &'static str {
        match self {
            ServiceAction::Start => "start",
            ServiceAction::Stop => "stop",
            ServiceAction::Restart => "restart",
            ServiceAction::Reload => "reload",
            ServiceAction::Enable => "enable",
            ServiceAction::Disable => "disable",
        }
    }

    /// Chinese label for audit logs.
    pub fn label(self) -> &'static str {
        match self {
            ServiceAction::Start => "启动",
            ServiceAction::Stop => "停止",
            ServiceAction::Restart => "重启",
            ServiceAction::Reload => "重载",
            ServiceAction::Enable => "设为开机自启",
            ServiceAction::Disable => "取消开机自启",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
    Remove,
}

impl ContainerAction {
    pub fn verb(self) -> &'static str {
        match self {
            ContainerAction::Start => "start",
            ContainerAction::Stop => "stop",
            ContainerAction::Restart => "restart",
            ContainerAction::Remove => "rm",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ContainerAction::Start => "启动",
            ContainerAction::Stop => "停止",
            ContainerAction::Restart => "重启",
            ContainerAction::Remove => "删除",
        }
    }
}

mod commands;
