use super::*;

// ---------------------------------------------------------------------------

impl Capability {
    /// How long this action may run before it is abandoned.
    ///
    /// Reads get the short default; actions that legitimately take a while
    /// (pulling an image, reloading Nginx, running a deploy step) get more.
    pub fn timeout(&self) -> Duration {
        match self {
            Capability::ServiceAction { action, .. } => match action {
                ServiceAction::Restart | ServiceAction::Stop => Duration::from_secs(30),
                _ => Duration::from_secs(15),
            },
            Capability::ContainerAction { action, .. } => match action {
                ContainerAction::Stop | ContainerAction::Remove => Duration::from_secs(60),
                _ => Duration::from_secs(30),
            },
            Capability::ImageRemove { .. } => Duration::from_secs(60),
            Capability::SystemPrune => Duration::from_secs(120),
            Capability::NginxTest | Capability::NginxReload => Duration::from_secs(30),
            Capability::DeployStep { .. } => Duration::from_secs(300),
            // 定向 marker 扫描的目录数少、深度浅，但大目录仍可能慢于默认超时。
            Capability::ProjectMarkerScan | Capability::ProjectDirMarkers { .. } => {
                Duration::from_secs(45)
            }
            Capability::NginxEffectiveConfig => Duration::from_secs(20),
            // 部署动作：耗时的都是"下载/构建/解包/签发"，超时给足，
            // 但不能无限 —— 引擎层还会再套一层动作级超时（取两者较小）。
            Capability::DockerBuild { .. } => Duration::from_secs(1800),
            Capability::DockerPull { .. } => Duration::from_secs(900),
            Capability::ComposeUp { .. } | Capability::ComposeDown { .. } => {
                Duration::from_secs(600)
            }
            Capability::ExtractArchive { .. } => Duration::from_secs(600),
            Capability::CertbotIssue { .. } | Capability::CertbotRenew { .. } => {
                Duration::from_secs(300)
            }
            Capability::Checksum { .. } => Duration::from_secs(120),
            Capability::HttpProbe { .. } => Duration::from_secs(90),
            Capability::RemoveDirectory { .. } => Duration::from_secs(120),
            _ => super::super::super::remote::DEFAULT_TIMEOUT,
        }
    }

    /// Builds the command line for this capability.
    ///
    /// Returns `Err` when a parameter fails validation, so a bad value never
    /// reaches the remote shell.
    pub fn command(&self) -> Result<String> {
        let quoted = |value: &str| shell_quote(value);

        Ok(match self {
            Capability::Uname => "uname -s".to_string(),
            Capability::OsRelease => "cat /etc/os-release".to_string(),

            Capability::Probe(tool) => {
                format!("command -v -- {} >/dev/null 2>&1", quoted(tool.name()))
            }
            Capability::ToolVersion(tool) => {
                // Only emit a version string when the tool exists; if it is
                // missing this command fails and `detect_version` records `None`.
                format!(
                    "command -v -- {} >/dev/null 2>&1 && {} {}",
                    quoted(tool.name()),
                    quoted(tool.name()),
                    tool.version_flag()
                )
            }

            // -- systemd -----------------------------------------------------
            Capability::ListServices => LIST_SERVICES.to_string(),
            Capability::ListUnitFiles => LIST_UNIT_FILES.to_string(),

            Capability::ServiceAction { action, unit } => {
                let unit = quoted(validate_unit(unit)?);
                // `--` ends option parsing, so a unit name can never be read
                // as a flag.
                format!("systemctl {} -- {}", action.verb(), unit)
            }

            Capability::ServiceStatus { unit } => {
                // Keep the portable systemctl form: status accepts options
                // after the verb, while `--` terminates unit-name parsing.
                format!(
                    "systemctl status --no-pager -- {}",
                    quoted(validate_unit(unit)?)
                )
            }

            // -- journald ----------------------------------------------------
            Capability::Journal {
                unit,
                lines,
                priority,
            } => {
                let lines = validate_lines(*lines)?;
                // `-p` filters on the server, so asking for errors only does
                // not ship the whole journal across the wire.
                let scope = match priority {
                    Some(level) if *level <= 7 => format!(" -p {level}"),
                    Some(level) => return Err(anyhow!("日志优先级必须在 0 到 7 之间：{level}")),
                    None => String::new(),
                };
                match unit {
                    Some(unit) => format!(
                        "journalctl -u {} -n {} --no-pager -o json{scope}",
                        quoted(validate_unit(unit)?),
                        lines
                    ),
                    None => format!("journalctl -n {lines} --no-pager -o json{scope}"),
                }
            }

            Capability::JournalDiskUsage => "journalctl --disk-usage".to_string(),

            // -- P4 command centre (read-only snapshots) ---------------------
            Capability::ProcessList => {
                // comm= executable name only: command lines often contain
                // passwords / connection strings and must never reach the UI.
                "ps -eo pid,comm,etimes,pcpu,pmem --no-headers --sort=-pcpu | head -n 80"
                    .to_string()
            }
            Capability::DiskFree => "df -hP".to_string(),
            Capability::MemoryInfo => "free -m".to_string(),
            Capability::UptimeInfo => "uptime".to_string(),
            Capability::GitStatus { path } => format!(
                "git -C {} status --porcelain=v2 -b --no-renames",
                quoted(validate_abs_path(path, "path")?)
            ),

            // -- Project discovery ------------------------------------------
            // Commands are fixed and bounded; their output is parsed as metadata
            // only. Both scans look for project markers exclusively — plain
            // files are never enumerated.
            Capability::ProjectMarkerScan => format!(
                "find /home /srv /opt /var/www /data -xdev -maxdepth 6 {} -printf '%h\\t%f\\n' 2>/dev/null | head -n 20000",
                PROJECT_MARKER_PREDICATE
            ),
            Capability::ProjectDirMarkers { paths } => {
                let paths = validate_remote_paths(paths)?;
                let list = paths
                    .iter()
                    .map(|path| quoted(path))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!(
                    "find {list} -xdev -maxdepth 4 {} -printf '%h\\t%f\\n' 2>/dev/null | head -n 5000",
                    PROJECT_MARKER_PREDICATE
                )
            }
            Capability::SystemdShowUnits { units } => {
                if units.is_empty() {
                    return Err(anyhow!("单元列表不能为空"));
                }
                if units.len() > 40 {
                    return Err(anyhow!("单次 systemctl show 不能超过 40 个单元"));
                }
                let mut list = String::new();
                for unit in units {
                    let quoted_unit = quoted(validate_unit(unit)?);
                    if !list.is_empty() {
                        list.push(' ');
                    }
                    list.push_str(&quoted_unit);
                }
                format!(
                    "systemctl show --no-pager -p Id -p FragmentPath -p WorkingDirectory -p ExecStart -p EnvironmentFiles -- {list}"
                )
            }
            Capability::NginxEffectiveConfig => "nginx -T 2>&1".to_string(),
            Capability::ListenSockets => "ss -tlnp 2>/dev/null | head -n 500".to_string(),
            Capability::ProcCwd { pid } => {
                if *pid == 0 {
                    return Err(anyhow!("PID 必须大于 0"));
                }
                format!("readlink -f /proc/{pid}/cwd")
            }

            Capability::KubeNodes => KUBE_NODES.to_string(),
            Capability::KubePods => KUBE_PODS.to_string(),

            // -- First-layer capability probe ---------------------------------
            // One fixed invocation that yields OS/arch/kernel/user/init/security/cgroup.
            // No Docker/Nginx command is ever present here by design.
            Capability::CapabilitySystemInfo => "printf 'OS=%s\\n' \"$(. /etc/os-release 2>/dev/null && echo \"${PRETTY_NAME:-$NAME $VERSION_ID}\")\"; printf 'ARCH=%s\\n' \"$(uname -m)\"; printf 'KERNEL=%s\\n' \"$(uname -r)\"; printf 'USER=%s\\n' \"$(id -un)\"; printf 'INIT=%s\\n' \"$(ps -p 1 -o comm= 2>/dev/null)\"; printf 'PKG=%s\\n' \"$(command -v apt-get >/dev/null && echo apt; command -v dnf >/dev/null && echo dnf; command -v yum >/dev/null && echo yum; command -v apk >/dev/null && echo apk; command -v pacman >/dev/null && echo pacman; command -v zypper >/dev/null && echo zypper; command -v brew >/dev/null && echo brew; command -v winget >/dev/null && echo winget; command -v choco >/dev/null && echo choco)\"; printf 'SECURITY=%s\\n' \"$(command -v getenforce >/dev/null && getenforce 2>/dev/null; command -v apparmor_status >/dev/null && echo apparmor)\"; printf 'CGROUP=%s\\n' \"$(stat -fc %T /sys/fs/cgroup 2>/dev/null)\"; printf 'SUDO=%s\\n' \"$(command -v sudo >/dev/null && echo yes || echo no)\"".to_string(),

            // -- Docker ------------------------------------------------------
            Capability::DockerPs => DOCKER_PS.to_string(),
            Capability::DockerImages => DOCKER_IMAGES.to_string(),
            Capability::DockerStats => DOCKER_STATS.to_string(),

            Capability::DockerLogs { container, lines } => format!(
                "docker logs --tail {} -- {}",
                validate_lines(*lines)?,
                quoted(validate_container(container)?)
            ),

            Capability::DockerInspect { container } => format!(
                "docker inspect --format '{{{{json .}}}}' -- {}",
                quoted(validate_container(container)?)
            ),

            Capability::DockerPsJson => "docker ps -a --no-trunc --format '{{json .}}'".to_string(),

            Capability::ContainerHasNginx { container } => {
                // `command -v` 在容器里跑，不需要交互终端；找不到时不报错，
                // 由调用方按"未知"处理（绝不假装有）。
                format!(
                    "docker exec -- {} sh -lc 'command -v -- nginx openresty >/dev/null 2>&1 && echo yes || echo no'",
                    quoted(validate_container(container)?)
                )
            }

            Capability::DockerInspectMany { containers } => {
                if containers.is_empty() {
                    return Err(anyhow!("容器列表不能为空"));
                }
                if containers.len() > 20 {
                    return Err(anyhow!("单次 docker inspect 不能超过 20 个容器"));
                }
                let mut list = String::new();
                for container in containers {
                    let quoted_container = quoted(validate_container(container)?);
                    if !list.is_empty() {
                        list.push(' ');
                    }
                    list.push_str(&quoted_container);
                }
                format!("docker inspect --format '{{{{json .}}}}' -- {list}")
            }

            Capability::ContainerAction { action, container } => {
                let verb = action.verb();
                let container = quoted(validate_container(container)?);
                // `docker rm -f` needs the flag before the target; every other
                // action is a plain verb followed by the container.
                if matches!(action, ContainerAction::Remove) {
                    format!("docker rm -f -- {container}")
                } else {
                    format!("docker {verb} -- {container}")
                }
            }

            Capability::ImageRemove { image } => {
                format!("docker rmi -- {}", quoted(validate_image(image)?))
            }

            Capability::SystemPrune => "docker system prune -f".to_string(),

            // -- Nginx -------------------------------------------------------
            Capability::NginxVersion => "nginx -v".to_string(),
            Capability::NginxListSites => NGINX_LIST_SITES.to_string(),

            Capability::NginxReadConfig { path } => {
                let path = validate_abs_path(path, "配置文件路径")?;
                require_nginx_path(path)?;
                format!("cat -- {}", quoted(path))
            }

            Capability::NginxBackup { path } => {
                let path = validate_abs_path(path, "配置文件路径")?;
                require_nginx_path(path)?;
                // The suffix goes inside the quotes, so the whole target is
                // one literal argument.
                format!(
                    "cp -- {} {}",
                    quoted(path),
                    quoted(&format!("{path}.blsops.bak"))
                )
            }

            Capability::NginxTest => "nginx -t".to_string(),
            Capability::NginxReload => "nginx -s reload".to_string(),

            Capability::NginxSetSiteEnabled { site, enable } => {
                let site = quoted(validate_site_name(site)?);
                if *enable {
                    format!(
                        "ln -sfn /etc/nginx/sites-available/{site} /etc/nginx/sites-enabled/{site}"
                    )
                } else {
                    format!("rm -f -- /etc/nginx/sites-enabled/{site}")
                }
            }

            // -- Files / deployments -----------------------------------------
            Capability::ReadFile { path } => {
                format!("cat -- {}", quoted(validate_abs_path(path, "文件路径")?))
            }

            Capability::TailFile { path, lines } => format!(
                "tail -n {} -- {}",
                validate_lines(*lines)?,
                quoted(validate_abs_path(path, "文件路径")?)
            ),

            Capability::DeployStep { step, root } => {
                validate_deploy_step(step, root)?;
                // Steps are recorded per project and validated above; the
                // shell only ever sees an allowlisted program with arguments.
                step.trim().to_string()
            }

            // -- P5.3 / P5.4 typed deployment actions ------------------------
            Capability::MakeDirs { path } => {
                format!("mkdir -p -- {}", quoted(validate_abs_path(path, "目录路径")?))
            }

            Capability::Chmod { path, mode } => format!(
                "chmod {} -- {}",
                validate_octal_mode(*mode)?,
                quoted(validate_abs_path(path, "文件路径")?)
            ),

            Capability::Checksum { path } => {
                // 输出是 "<hash>  <path>"：哈希由 Rust 侧比对，shell 不参与判定。
                format!(
                    "sha256sum -- {}",
                    quoted(validate_abs_path(path, "文件路径")?)
                )
            }

            Capability::SymlinkForce { link, target } => format!(
                "ln -sfn -- {} {}",
                quoted(validate_abs_path(target, "链接目标")?),
                quoted(validate_abs_path(link, "链接路径")?)
            ),

            Capability::ExtractArchive {
                archive,
                dest,
                format,
            } => {
                let archive = quoted(validate_abs_path(archive, "归档路径")?);
                let dest = quoted(validate_abs_path(dest, "解包目录")?);
                // 归档路径已在上面校验为绝对路径（不以 `-` 开头）且被引号包住，
                // 因此不需要 `--`；tar 的 `--` 反而会把后续选项当成成员名。
                match format {
                    ArchiveFormat::Zip => format!("unzip -o -q -d {dest} {archive}"),
                    ArchiveFormat::TarGz => format!("tar -xzf {archive} -C {dest}"),
                    ArchiveFormat::Tar => format!("tar -xf {archive} -C {dest}"),
                }
            }

            Capability::DockerBuild {
                context,
                dockerfile,
                tag,
            } => {
                let context = validate_abs_path(context, "构建上下文")?;
                let dockerfile = validate_abs_path(dockerfile, "Dockerfile 路径")?;
                if !is_within(dockerfile, context) {
                    return Err(anyhow!("Dockerfile 必须位于构建上下文目录内"));
                }
                format!(
                    "docker build -f {} -t {} -- {}",
                    quoted(dockerfile),
                    quoted(validate_image(tag)?),
                    quoted(context)
                )
            }

            Capability::DockerPull { image } => {
                format!("docker pull -- {}", quoted(validate_image(image)?))
            }

            Capability::ComposeUp {
                file,
                project,
                services,
            } => {
                if services.is_empty() {
                    return Err(anyhow!("compose up 至少需要指定一个服务"));
                }
                if services.len() > 64 {
                    return Err(anyhow!("compose up 一次最多指定 64 个服务"));
                }
                let file = quoted(validate_abs_path(file, "Compose 文件")?);
                let project = quoted(validate_container(project)?);
                let mut list = String::new();
                for service in services {
                    if !list.is_empty() {
                        list.push(' ');
                    }
                    list.push_str(&quoted(validate_container(service)?));
                }
                format!("docker compose -f {file} -p {project} up -d {list}")
            }

            Capability::ComposeDown { file, project } => format!(
                "docker compose -f {} -p {} down",
                quoted(validate_abs_path(file, "Compose 文件")?),
                quoted(validate_container(project)?)
            ),

            Capability::ResolveHost { hostname } => {
                // `getent` 不接受 `--`，所以主机名必须**先过白名单**再拼接。
                format!("getent ahosts {}", validate_hostname(hostname, "域名")?)
            }

            Capability::HttpProbe { url, timeout_secs } => {
                let url = validate_http_url(url)?;
                let seconds = (*timeout_secs).clamp(1, 120);
                format!(
                    "curl -sS -o /dev/null -w '%{{http_code}}' --max-time {seconds} -- {}",
                    quoted(url)
                )
            }

            Capability::CheckTcpPort { port } => format!(
                "ss -H -tln {}",
                quoted(&format!("sport = :{}", validate_port(*port)?))
            ),

            Capability::CertbotIssue {
                domains,
                email,
                webroot,
            } => {
                if domains.is_empty() {
                    return Err(anyhow!("签发证书至少需要一个域名"));
                }
                if domains.len() > 20 {
                    return Err(anyhow!("单张证书最多 20 个域名"));
                }
                let webroot = quoted(validate_abs_path(webroot, "webroot 目录")?);
                let email = quoted(validate_email(email)?);
                let mut list = String::new();
                for domain in domains {
                    list.push_str(&format!(" -d {}", quoted(validate_hostname(domain, "域名")?)));
                }
                // `--keep-until-expiring` 让它幂等：已有效的证书再跑一遍不会重签。
                format!(
                    "certbot certonly --non-interactive --agree-tos --email {email} \
                     --webroot --webroot-path {webroot} --keep-until-expiring{list}"
                )
            }

            Capability::ReadLink { path } => format!(
                "readlink -f -- {}",
                quoted(validate_abs_path(path, "链接路径")?)
            ),

            Capability::RemoveDirectory { path } => {
                // 这一条是整个枚举里唯一真正"删东西"的动作，因此多守一道：
                // 路径必须绝对、非根、且至少三层深（`/srv/app/releases/x`）。
                // 执行器还会再加"必须在发布根之下"的业务约束。
                let path = validate_abs_path(path, "目录路径")?;
                let depth = path.split('/').filter(|part| !part.is_empty()).count();
                if depth < 3 {
                    return Err(anyhow!("拒绝删除过浅的目录（至少 /a/b/c 的深度）：{path}"));
                }
                format!("rm -rf -- {}", quoted(path))
            }

            Capability::CertbotRenew { cert_name } => match cert_name {
                Some(name) => format!(
                    "certbot renew --non-interactive --cert-name {}",
                    quoted(validate_cert_name(name)?)
                ),
                None => "certbot renew --non-interactive".to_string(),
            },
        })
    }
}
