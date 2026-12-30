//! A deployment of a pre-built static directory. This reuses the existing
//! checked release operation without linking Tauri or running project scripts.
use super::{endpoint, Publication, ServerId, ServerService};
use anyhow::{bail, ensure, Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Bundle {
    pub branch: String,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<crate::work_git::Grant>,
}
static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)(?:https?://|git@)[^\s，。；、\x60）),]+"#).unwrap());
static PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[\s，、,\x60：])(/[^\s，。；、\x60）),]+)").unwrap());
static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(分支|branch|产物目录|产物路径|产物|输出目录|output|目标目录|发布目录|部署到|发布到|目标|target|压缩包|zip文件)\s*(?:改为|改成|为|是|[:=：])?\s*[\x60]?([a-zA-Z0-9_./-][^\s，。；、\x60）),]*)").unwrap()
});
pub(crate) fn segment(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && !s.ends_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}
pub(crate) fn repo_ok(s: &str) -> bool {
    let path = if let Some(rest) = s.strip_prefix("https://") {
        let Ok(u) = url::Url::parse(s) else {
            return false;
        };
        if s.contains(['@', '\\'])
            || s.chars().any(char::is_control)
            || u.host().is_none()
            || u.password().is_some()
            || !u.username().is_empty()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return false;
        }
        let Some((_, p)) = rest.split_once('/') else {
            return false;
        };
        p
    } else if let Some(rest) = s.strip_prefix("git@") {
        let Some((host, p)) = rest.split_once(':') else {
            return false;
        };
        if !host.split('.').all(segment) {
            return false;
        }
        p
    } else {
        return false;
    };
    path.contains('/') && path.split('/').all(segment)
}
fn safe_path(s: &str) -> bool {
    s.starts_with('/') && s[1..].split('/').all(segment) && s.len() < 1024
}
impl Bundle {
    pub fn revise(
        &mut self,
        raw: &str,
        src: &mut String,
        dst: &mut String,
        url: &mut Option<String>,
    ) {
        let mut sources = vec![];
        let mut targets = vec![];
        let mut branches = vec![];
        let mut outputs = vec![];
        let mut checks = vec![];
        let masked = ADDRESS.replace_all(raw, |m: &regex::Captures<'_>| {
            let value = m[0].trim_end_matches('/');
            let is_check = raw[..m.get(0).unwrap().start()]
                .trim_end_matches([' ', ':', '：', '\x60'])
                .ends_with("健康检查");
            if is_check || value.starts_with("http://") {
                checks.push(m[0].to_owned());
            } else if repo_ok(value) {
                sources.push(if value.ends_with(".git") {
                    value.to_owned()
                } else {
                    format!("{value}.git")
                });
            } else {
                sources.push(String::new());
            }
            "，"
        });
        let rest = FIELD.replace_all(&masked, |caps: &regex::Captures<'_>| {
            let v = caps[2].trim_end_matches('/').to_string();
            match caps[1].to_ascii_lowercase().as_str() {
                "branch" | "分支" => branches.push(v),
                "产物目录" | "产物路径" | "产物" | "输出目录" | "output" => {
                    outputs.push(v)
                }
                "压缩包" | "zip文件" => sources.push(v),
                _ => targets.push(v),
            }
            "，"
        });
        for caps in PATH.captures_iter(&rest) {
            let path = caps[1].trim_end_matches('/').to_string();
            if path.ends_with(".zip") {
                sources.push(path)
            } else {
                targets.push(path)
            }
        }
        for (field, mut values) in [
            (src as &mut String, sources),
            (dst, targets),
            (&mut self.branch, branches),
            (&mut self.output, outputs),
        ] {
            values.sort();
            values.dedup();
            if !values.is_empty() {
                *field = if values.len() == 1 {
                    values.pop().unwrap()
                } else {
                    String::new()
                };
            }
        }
        if raw.contains("取消健康检查") {
            *url = None;
        } else if !checks.is_empty() {
            *url = Some(if checks.len() == 1 {
                checks.pop().unwrap()
            } else {
                String::new()
            });
        }
        if src.starts_with('/') {
            self.branch.clear()
        }
    }
    pub fn validate(&self, src: &str, dst: &str, url: Option<&str>) -> Result<()> {
        let mut issues = Vec::new();
        let zip = src.starts_with('/');
        if zip {
            if !safe_path(src) || !src.ends_with(".zip") {
                issues.push("请输入服务器上 ZIP 文件的绝对路径。");
            }
        } else if !repo_ok(src) {
            issues.push("请指定无凭据的 HTTPS 或 git@ 仓库地址，或已上传的 ZIP 文件路径。");
        } else if self.branch.len() > 200
            || !self
                .branch
                .split('/')
                .all(|s| segment(s) && !s.ends_with(".lock"))
        {
            issues.push("请指定 Git 分支，例如「分支 main」。");
        }
        if self.output != "." && !self.output.split('/').all(segment) {
            issues.push(
                "请指定已构建的产物目录，如「产物目录 dist」。使用根目录请填「产物目录 .」。",
            );
        }
        let allowed = ["/opt/", "/srv/", "/var/www/", "/home/", "/data/", "/www/"];
        if dst.is_empty() {
            issues.push("请指定现有站点目录，例如「目标 /srv/site/dist」。");
        } else if !safe_path(dst) || !allowed.iter().any(|p| dst.starts_with(p)) {
            issues.push("目标须为 /opt、/srv、/var/www、/home、/data 或 /www 下的独立站点绝对路径，仅使用英文、数字、点、下划线和短横线。");
        } else if dst.matches('/').count() < 3 {
            issues.push("目标目录层级过浅。为避免替换整个项目，请指定至少三级的站点目录，如「目标 /srv/site/dist」。");
        } else if zip && (src == dst || src.starts_with(&format!("{dst}/"))) {
            issues.push("压缩包不能放在待替换的站点内。");
        }
        ensure!(issues.is_empty(), "{}", issues.join("\n"));
        if let Some(raw) = url {
            let u = super::site::address(raw)?;
            ensure!(
                u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.port() != Some(0),
                "健康检查请使用服务器本机地址，例如 http://127.0.0.1:8080/"
            );
        }
        Ok(())
    }
}
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn program() -> Result<String> {
    let operation = include_str!("../../../../src-tauri/src/commands/work_automation/release.py")
        .replace("\r\n", "\n");
    let old = r#"GIT_SSH_COMMAND="ssh -o BatchMode=yes -o StrictHostKeyChecking=yes""#;
    ensure!(operation.matches(old).count() == 1, "发布脚本版本不兼容");
    let operation = operation.replace(old, "GIT_SSH_COMMAND=ssh_options()");
    let insert = operation
        .rfind("\ntry:\n    status, detail = run()")
        .context("发布操作版本不兼容")?;
    Ok(format!(
        "{}\n{}\n{}",
        &operation[..insert],
        include_str!("check_release.py").replace("\r\n", "\n"),
        &operation[insert..]
    ))
}
#[derive(Deserialize)]
struct Report {
    status: String,
    detail: String,
}

impl Publication {
    pub(crate) fn bundle_command(&self, preview: bool) -> Result<String> {
        let spec = self.bundle.as_ref().context("缺少发布参数")?;
        let input = serde_json::json!({"target":self.destination,"source":if self.source.starts_with('/'){"zip"}else{"git"},
            "ref":spec.branch,"path":self.source,"repo":spec.grant.as_ref().map(|g|&g.repo).unwrap_or(&self.source),"key":spec.grant.as_ref().map(|g|&g.key_path),"output":spec.output,"health":self.verify_url.as_deref().unwrap_or(""),
            "previous":self.previous,"version":self.version,"preview":preview});
        Ok(format!(
            "python3 -I -c {} {}",
            quote(&program()?),
            quote(&input.to_string())
        ))
    }
    async fn bundle_operation(
        &self,
        ssh: &ServerService,
        id: ServerId,
        preview: bool,
    ) -> Result<String> {
        let spec = self.bundle.as_ref().context("缺少发布参数")?;
        spec.validate(&self.source, &self.destination, self.verify_url.as_deref())?;
        ensure!(
            endpoint(ssh, id).await? == self.endpoint,
            "服务器身份变化，请重新核对"
        );
        if let Some(grant) = &spec.grant {
            ensure!(grant.valid_for(&self.source), "Git 授权与仓库不匹配");
        }
        let command = self.bundle_command(preview)?;
        let r = ssh
            .exec(
                id,
                &command,
                Duration::from_secs(if preview { 28 } else { 600 }),
            )
            .await
            .context("连接中断，请核对现场后再安排")?;
        ensure!(r.exit_code != Some(127), "远端未找到 python3");
        ensure!(
            r.exit_code == Some(0) && !r.truncated,
            "远端没有返回完整的发布结果，请核对现场"
        );
        let report: Report = serde_json::from_str(&r.stdout).context("没有收到有效的发布回执")?;
        if report.status != if preview { "preview" } else { "success" } {
            bail!("{}", rust_ops_common::redact::redact_str(&report.detail))
        }
        Ok(report.detail)
    }
    pub async fn preview_bundle(
        ssh: &ServerService,
        id: ServerId,
        spec: Bundle,
        source: String,
        destination: String,
        verify_url: Option<String>,
    ) -> Result<Self> {
        let mut p = Publication {
            source,
            destination,
            version: String::new(),
            previous: String::new(),
            test_id: None,
            endpoint: endpoint(ssh, id).await?,
            reviewed_identity: None,
            verify_url: verify_url
                .as_deref()
                .map(super::normalize_url)
                .transpose()?,
            bundle: Some(spec),
        };
        let value = p.bundle_operation(ssh, id, true).await?;
        let (old, new) = value.split_once(':').context("无法核对文件版本")?;
        ensure!(
            old.len() == 64
                && matches!(new.len(), 40 | 64)
                && old
                    .bytes()
                    .chain(new.bytes())
                    .all(|c| c.is_ascii_hexdigit()),
            "无法确认部署版本"
        );
        p.previous = old.into();
        p.version = new.into();
        Ok(p)
    }
    pub(super) async fn deploy_bundle(&self, ssh: &ServerService, id: ServerId) -> Result<String> {
        ensure!(
            !self.previous.is_empty() && !self.version.is_empty(),
            "请先核对版本"
        );
        self.bundle_operation(ssh, id, false).await
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zip_hints_report_missing_fields_together_without_a_false_collision() {
        let b = Bundle::default();
        let source = "/home/demo/publish.zip";
        let hint = b.validate(source, "", None).unwrap_err().to_string();
        assert!(hint.contains("产物目录") && hint.contains("目标"));
        assert!(!hint.contains("不能放在"));
        let hint = b
            .validate(source, "/srv/demo", None)
            .unwrap_err()
            .to_string();
        assert!(hint.contains("层级过浅"));
        let b = Bundle {
            output: ".".into(),
            ..Default::default()
        };
        assert!(b
            .validate("/srv/demo/live/publish.zip", "/srv/demo/live", None)
            .is_err());
        assert!(b.validate(source, "/srv/demo/live", None).is_ok());
    }
    #[test]
    fn git_and_zip_require_explicit_static_target() {
        let mut b = Bundle::default();
        let mut src = String::new();
        let mut dst = String::new();
        let mut url = None;
        b.revise("发布 https://example.org/team/web，分支 main，产物目录 dist，目标 /srv/site/live，健康检查 http://127.0.0.1:9001/",&mut src,&mut dst,&mut url);
        assert_eq!(src, "https://example.org/team/web.git");
        assert_eq!(dst, "/srv/site/live");
        assert!(b.validate(&src, &dst, url.as_deref()).is_ok());
        assert!(b.validate(&src, "/etc/nginx/site", None).is_err());
        assert!(b.validate(&src, &dst, Some("http://web.invalid/")).is_err());
        assert!(b
            .validate("https://user:pwd@host.invalid/one.git", &dst, None)
            .is_err());
        assert!(b
            .validate("git@host.invalid:team/web.git", &dst, None)
            .is_ok());
        b.revise(
            "发布 /opt/in/new.zip，产物目录 .",
            &mut src,
            &mut dst,
            &mut url,
        );
        assert!(b.validate(&src, &dst, None).is_ok());
        assert!(program().unwrap().contains("original_run = run"));
    }
}
