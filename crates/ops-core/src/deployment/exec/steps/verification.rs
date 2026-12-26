use super::*;

// -- 域名与证书 ---------------------------------------------------------------

pub(super) async fn verify_dns(
    input: &VerifyDnsRecordInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    let output = cap(
        ctx,
        &Capability::ResolveHost {
            hostname: input.domain.clone(),
        },
    )
    .await
    .map_err(|error| format!("域名 {} 解析失败：{error}", input.domain))?;
    let addresses = parse_addresses(&output);
    if addresses.is_empty() {
        return Err(format!("域名 {} 没有解析到任何地址", input.domain));
    }
    if let Some(expected) = input.expected_ip.as_deref() {
        if !addresses.iter().any(|address| address == expected) {
            return Err(format!(
                "域名 {} 解析到 {}，与期望的 {} 不一致（DNS 可能还没生效）",
                input.domain,
                addresses.join("、"),
                expected
            ));
        }
    }
    ctx.note(format!(
        "域名 {} 解析到 {}",
        input.domain,
        addresses.join("、")
    ));
    Ok(ExecOutcome::done(format!(
        "域名 {} 解析正常（{}）",
        input.domain,
        addresses.join("、")
    )))
}

pub(super) async fn issue_certificate(
    input: &IssueCertificateInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    match input.challenge {
        CertificateChallenge::Dns01 => {
            // V1：DNS-01 只给人工指引 + 解析验证，**不调用任何服务商 API**。
            // 这里不假装成功：证书还没有签发，必须由人加完记录后再继续。
            let records: Vec<String> = input
                .domains
                .iter()
                .map(|domain| {
                    let base = domain.trim_start_matches("*.");
                    format!("_acme-challenge.{base} TXT <由 certbot 输出的值>")
                })
                .collect();
            let mut verified: Vec<String> = Vec::new();
            for domain in &input.domains {
                let base = domain.trim_start_matches("*.").to_string();
                if let Ok(output) = cap(
                    ctx,
                    &Capability::ResolveHost {
                        hostname: base.clone(),
                    },
                )
                .await
                {
                    if !parse_addresses(&output).is_empty() {
                        verified.push(base);
                    }
                }
            }
            Ok(ExecOutcome {
                summary: format!(
                    "DNS-01 需要人工操作：请在权威 DNS 添加以下记录 —— {}。已确认可解析的域名：{}。\
                     添加完成后由人工确认继续，本工具不调用任何 DNS 服务商 API。",
                    records.join("；"),
                    if verified.is_empty() {
                        "无".to_string()
                    } else {
                        verified.join("、")
                    }
                ),
                needs_acknowledgement: true,
            })
        }
        CertificateChallenge::Http01 => {
            // HTTP-01 的硬前提：域名必须已经解析到本机，否则 CA 回调不到。
            let primary = input
                .domains
                .first()
                .ok_or_else(|| "签发证书缺少域名".to_string())?
                .clone();
            let output = cap(
                ctx,
                &Capability::ResolveHost {
                    hostname: primary.clone(),
                },
            )
            .await
            .map_err(|error| {
                format!("无法验证 {primary} 的解析（HTTP-01 需要它已生效）：{error}")
            })?;
            if parse_addresses(&output).is_empty() {
                return Err(format!(
                    "域名 {primary} 尚未解析到任何地址，不能申请 HTTP-01 证书"
                ));
            }
            cap(
                ctx,
                &Capability::MakeDirs {
                    path: input.webroot.clone(),
                },
            )
            .await?;
            let output = cap(
                ctx,
                &Capability::CertbotIssue {
                    domains: input.domains.clone(),
                    email: input.email.clone(),
                    webroot: input.webroot.clone(),
                },
            )
            .await?;
            Ok(ExecOutcome::done(format!(
                "证书已签发/确认有效：{}{}",
                input.domains.join("、"),
                if output.trim().is_empty() {
                    String::new()
                } else {
                    format!("（{}）", last_lines(&output, 2))
                }
            )))
        }
    }
}

pub(super) async fn renew_certificate(
    input: &RenewCertificateInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    let output = cap(
        ctx,
        &Capability::CertbotRenew {
            cert_name: input.cert_name.clone(),
        },
    )
    .await?;
    Ok(ExecOutcome::done(format!(
        "证书续期检查完成：{}",
        if output.trim().is_empty() {
            "未到期，无需续期".to_string()
        } else {
            last_lines(&output, 2)
        }
    )))
}

// -- 健康检查 -----------------------------------------------------------------

pub(super) async fn http_health(
    input: &HttpHealthCheckInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    let mut last = String::new();
    for attempt in 1..=input.attempts.max(1) {
        ctx.check_cancel()?;
        let output = cap(
            ctx,
            &Capability::HttpProbe {
                url: input.url.clone(),
                timeout_secs: input.timeout_secs,
            },
        )
        .await;
        match output {
            Ok(text) => {
                let status = parse_http_status(&text);
                if status == Some(input.expected_status) {
                    return Ok(ExecOutcome::done(format!(
                        "HTTP 健康检查通过：{} → {}",
                        input.url, input.expected_status
                    )));
                }
                last = match status {
                    Some(code) => format!("HTTP {code}"),
                    None => format!("无法解析状态码（{}）", text.trim()),
                };
            }
            Err(error) => last = error,
        }
        if attempt < input.attempts.max(1) {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    Err(format!(
        "HTTP 健康检查失败：{}（期望 {}，最后一次：{last}）",
        input.url, input.expected_status
    ))
}

pub(super) async fn tcp_health(
    input: &TcpHealthCheckInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    for attempt in 1..=input.attempts.max(1) {
        ctx.check_cancel()?;
        let output = cap(ctx, &Capability::CheckTcpPort { port: input.port }).await;
        if let Ok(text) = output {
            if !text.trim().is_empty() {
                return Ok(ExecOutcome::done(format!(
                    "TCP 健康检查通过：端口 {} 正在监听",
                    input.port
                )));
            }
        }
        if attempt < input.attempts.max(1) {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    Err(format!(
        "TCP 健康检查失败：{}:{} 没有监听（本机）",
        input.host, input.port
    ))
}

// -- 提升与回滚 ---------------------------------------------------------------

pub(super) async fn switch_symlink(
    input: &SwitchReleaseSymlinkInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    ctx.ssh
        .sftp_stat(ctx.session_id, &input.target_dir)
        .await
        .map_err(|error| format!("目标目录不存在（{}）：{error}", input.target_dir))?;
    cap(
        ctx,
        &Capability::SymlinkForce {
            link: input.link_path.clone(),
            target: input.target_dir.clone(),
        },
    )
    .await?;
    Ok(ExecOutcome::done(format!(
        "{} → {}",
        input.link_path, input.target_dir
    )))
}

pub(super) async fn promote(
    input: &PromoteReleaseInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    let target = format!(
        "{}/{}",
        input.release_root.trim_end_matches('/'),
        input.version_label
    );
    ctx.ssh
        .sftp_stat(ctx.session_id, &target)
        .await
        .map_err(|error| format!("发布目录不存在（{target}）：{error}"))?;
    let previous = current_release(&input.current_link, ctx).await;
    cap(
        ctx,
        &Capability::SymlinkForce {
            link: input.current_link.clone(),
            target: target.clone(),
        },
    )
    .await?;
    Ok(ExecOutcome::done(match previous {
        Some(previous) => format!("已激活 {target}（上一版：{previous}）"),
        None => format!("已激活 {target}（首次部署，没有上一版）"),
    }))
}

pub(super) async fn stop_previous(
    input: &StopPreviousReleaseInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    match &input.target {
        StopTarget::Container { container } => {
            cap(
                ctx,
                &Capability::ContainerAction {
                    action: ContainerAction::Stop,
                    container: container.clone(),
                },
            )
            .await?;
            Ok(ExecOutcome::done(format!("旧容器已停止：{container}")))
        }
        StopTarget::SystemdUnit { unit } => {
            cap(
                ctx,
                &Capability::ServiceAction {
                    action: ServiceAction::Stop,
                    unit: unit.clone(),
                },
            )
            .await?;
            Ok(ExecOutcome::done(format!("旧服务单元已停止：{unit}")))
        }
        StopTarget::ComposeStack {
            compose_path,
            project_name,
        } => {
            cap(
                ctx,
                &Capability::ComposeDown {
                    file: compose_path.clone(),
                    project: project_name.clone(),
                },
            )
            .await?;
            Ok(ExecOutcome::done(format!(
                "旧 Compose 栈已停止：{project_name}"
            )))
        }
    }
}

pub(super) async fn rollback(
    input: &RollbackReleaseInput,
    ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    // 编译期不知道"上一版"是哪个目录（那是运行时事实），因此这里解析：
    // 1) 若给出的目标目录存在，就用它；2) 否则按 current 软链定位上一版。
    let target = if ctx
        .ssh
        .sftp_stat(ctx.session_id, &input.target_dir)
        .await
        .is_ok()
    {
        input.target_dir.clone()
    } else {
        previous_release(&input.current_link, ctx).await?
    };
    cap(
        ctx,
        &Capability::SymlinkForce {
            link: input.current_link.clone(),
            target: target.clone(),
        },
    )
    .await?;
    let data_note = input
        .data_note
        .clone()
        .unwrap_or_else(|| "数据侧未回退（服务版本回滚不还原数据库）".to_string());
    Ok(ExecOutcome::done(format!(
        "已回滚：{} → {}；{data_note}",
        input.current_link, target
    )))
}

pub(super) fn manual_step(
    input: &RequireManualStepInput,
    _ctx: &ExecContext<'_>,
) -> Result<ExecOutcome, String> {
    if input.acknowledged {
        Ok(ExecOutcome::done(format!(
            "人工步骤已确认：{}",
            input.reason
        )))
    } else {
        Ok(ExecOutcome {
            summary: format!("需要人工完成并确认：{}", input.reason),
            needs_acknowledgement: true,
        })
    }
}

// -- 解析助手（纯函数，全部有单测）--------------------------------------------

/// `sha256sum` 输出 → 哈希。
pub fn parse_checksum(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .next()
        .filter(|token| token.len() == 64 && token.chars().all(|ch| ch.is_ascii_hexdigit()))
        .map(|token| token.to_ascii_lowercase())
}

/// `getent ahosts` 输出 → IP 列表（去重，保持出现顺序）。
pub fn parse_addresses(output: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in output.lines() {
        let Some(first) = line.split_whitespace().next() else {
            continue;
        };
        if first.parse::<std::net::IpAddr>().is_err() {
            continue;
        }
        if !out.iter().any(|existing| existing == first) {
            out.push(first.to_string());
        }
    }
    out
}

/// `curl -w '%{http_code}'` 输出 → 状态码。
pub fn parse_http_status(output: &str) -> Option<u16> {
    output.trim().parse::<u16>().ok()
}

/// 容器健康状态（从 `docker inspect` 的 JSON 里读）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthState {
    Healthy,
    Starting,
    Unhealthy(String),
    /// 没有配置 healthcheck，但容器在跑。
    Running,
    NotFound,
}

/// 解析 `docker inspect --format '{{json .}}'` 的输出。
pub fn container_health(json: &str) -> HealthState {
    let value: serde_json::Value = match serde_json::from_str(json.trim()) {
        Ok(value) => value,
        Err(_) => return HealthState::NotFound,
    };
    let state = &value["State"];
    if state.is_null() {
        return HealthState::NotFound;
    }
    if let Some(health) = state.get("Health") {
        let status = health["Status"].as_str().unwrap_or("");
        return match status {
            "healthy" => HealthState::Healthy,
            "unhealthy" => HealthState::Unhealthy(
                health["Log"]
                    .as_array()
                    .and_then(|log| log.last())
                    .and_then(|entry| entry["Output"].as_str())
                    .map(|text| text.trim().to_string())
                    .unwrap_or_else(|| "无日志".to_string()),
            ),
            _ => HealthState::Starting,
        };
    }
    match state["Running"].as_bool() {
        Some(true) => HealthState::Running,
        Some(false) => HealthState::Unhealthy("容器已退出".to_string()),
        None => HealthState::NotFound,
    }
}

/// `readlink -f` 输出 → 当前版本目录名（末段）。
pub fn release_name_from_link(output: &str) -> Option<String> {
    let path = output.trim();
    if path.is_empty() {
        return None;
    }
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

pub(super) async fn current_release(current_link: &str, ctx: &ExecContext<'_>) -> Option<String> {
    let output = cap(
        ctx,
        &Capability::ReadLink {
            path: current_link.to_string(),
        },
    )
    .await
    .ok()?;
    release_name_from_link(&output)
}

/// 找"上一版"：当前版本在发布目录里的前一个。
pub(super) async fn previous_release(
    current_link: &str,
    ctx: &ExecContext<'_>,
) -> Result<String, String> {
    let current = current_release(current_link, ctx)
        .await
        .ok_or_else(|| format!("{current_link} 还没有指向任何版本，无法回滚"))?;
    let root = current_link
        .trim_end_matches('/')
        .rsplit_once('/')
        .map(|(parent, _)| format!("{parent}/releases"))
        .ok_or_else(|| format!("无法从 {current_link} 推导发布根目录"))?;
    let (_, entries) = ctx
        .ssh
        .sftp_list_dir(ctx.session_id, Some(root.clone()))
        .await
        .map_err(|error| error.to_string())?;
    let mut versions: Vec<String> = entries
        .iter()
        .filter(|entry| entry.kind == KIND_DIRECTORY && !entry.hidden)
        .map(|entry| entry.name.clone())
        .collect();
    versions.sort_by(|left, right| crate::ssh::natural_cmp(left, right));
    let position = versions.iter().position(|name| name == &current);
    let previous = position
        .and_then(|position| position.checked_sub(1))
        .and_then(|index| versions.get(index).cloned())
        .ok_or_else(|| format!("发布目录里没有比 {current} 更早的版本，无法回滚"))?;
    Ok(format!("{root}/{previous}"))
}

pub(super) fn last_lines(output: &str, count: usize) -> String {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let start = lines.len().saturating_sub(count);
    lines[start..].join(" / ")
}

pub(super) fn short_hash(hash: &str) -> String {
    hash.chars().take(12).collect()
}

/// 跑一条能力：命令构造失败即失败（坏参数永远不会变成 shell 文本）。
pub(super) async fn cap(ctx: &ExecContext<'_>, capability: &Capability) -> Result<String, String> {
    crate::remote::run_capability(ctx.ssh, ctx.session_id, capability)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn checksum_output_is_parsed_strictly() {
        let hash = "a".repeat(64);
        assert_eq!(
            parse_checksum(&format!("{hash}  /srv/app/releases/1/app.zip")),
            Some(hash.clone())
        );
        // 大写也要接受（sha256sum 有时是大小写混合的输出环境）。
        assert_eq!(
            parse_checksum(&format!("{}  x", hash.to_uppercase())),
            Some(hash)
        );
        assert_eq!(parse_checksum("no hash here"), None);
        assert_eq!(parse_checksum("abc  file"), None);
    }

    #[test]
    fn addresses_are_deduplicated_and_validated() {
        let output =
            "203.0.113.10  STREAM app.example.com\n203.0.113.10  DGRAM\n2001:db8::1  STREAM\n";
        assert_eq!(
            parse_addresses(output),
            vec!["203.0.113.10".to_string(), "2001:db8::1".to_string()]
        );
        assert!(parse_addresses("not-an-ip whatever").is_empty());
    }

    #[test]
    fn http_status_is_read_from_curl_output() {
        assert_eq!(parse_http_status("200"), Some(200));
        assert_eq!(parse_http_status("404\n"), Some(404));
        assert_eq!(parse_http_status("curl: (7) failed"), None);
    }

    #[test]
    fn container_health_understands_both_shapes() {
        let healthy = r#"{"State":{"Health":{"Status":"healthy","Log":[]},"Running":true}}"#;
        assert_eq!(container_health(healthy), HealthState::Healthy);

        let starting = r#"{"State":{"Health":{"Status":"starting","Log":[]},"Running":true}}"#;
        assert_eq!(container_health(starting), HealthState::Starting);

        let unhealthy = r#"{"State":{"Health":{"Status":"unhealthy","Log":[{"Output":"probe failed\n"}]},"Running":true}}"#;
        assert_eq!(
            container_health(unhealthy),
            HealthState::Unhealthy("probe failed".to_string())
        );

        // 没有 healthcheck 的容器按运行状态判定。
        let running = r#"{"State":{"Running":true}}"#;
        assert_eq!(container_health(running), HealthState::Running);

        // 已退出 = 不健康（绝不当作"OK"）。
        let exited = r#"{"State":{"Running":false}}"#;
        assert!(matches!(
            container_health(exited),
            HealthState::Unhealthy(_)
        ));

        assert_eq!(container_health("not json"), HealthState::NotFound);
    }

    #[test]
    fn release_name_is_the_last_path_segment() {
        assert_eq!(
            release_name_from_link("/srv/app/releases/1.2.3\n"),
            Some("1.2.3".to_string())
        );
        assert_eq!(release_name_from_link(""), None);
    }
}
