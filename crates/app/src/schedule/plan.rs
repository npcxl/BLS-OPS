//! Work drafts are typed local records. Only a reviewed, validated record can enter the scheduler.
use super::{
    time::{self, Start},
    Job, Page, Publication,
};
use anyhow::{ensure, Result};
use chrono::{DateTime, Local};
use regex::Regex;
use rust_ops_common::ids::{MessageId, ServerId};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Debug)]
pub enum Kind {
    Inspect,
    Security,
    // Reviewed drafts are compared byte-for-byte before commit. Keep their wire tag.
    #[serde(rename = "Html")]
    File,
    Site,
    Clarify,
}
#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Debug)]
pub enum Stage {
    Draft,
    Scheduled,
    Cancelled,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Plan {
    pub key: MessageId,
    pub server: Option<ServerId>,
    pub kind: Kind,
    pub stage: Stage,
    pub title: String,
    pub request: String,
    pub start: Option<Start>,
    pub every: i64,
    pub ai: bool,
    pub source: String,
    pub destination: String,
    pub test: bool,
    pub url: Option<String>,
    pub wants_web: bool,
    pub review: Option<Publication>,
    #[serde(default)]
    pub bundle: Option<crate::publication::Bundle>,
    pub timing_error: Option<String>,
    pub path_error: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    New,
    Change,
    Confirm,
    Cancel,
    Status,
    Explain,
    Choose,
}
fn has(s: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| s.contains(k))
}
fn short(s: &str) -> String {
    s.trim_matches(|ch: char| ch.is_whitespace() || "。！!，,.？?".contains(ch))
        .replace(' ', "")
        .to_ascii_lowercase()
}
fn slash(text: &str) -> Option<(&str, &str)> {
    let mut parts = text.splitn(2, char::is_whitespace);
    match parts.next()? {
        cmd @ ("/自动化" | "/schedule" | "/发布" | "/值守") => {
            Some((cmd, parts.next().unwrap_or("").trim()))
        }
        _ => None,
    }
}
// Local scheduling owns explicit requests and replies to the latest card.
// Reading a historic log or asking how scheduling works stays in normal chat.
pub fn classify(raw: &str, active: bool, has_card: bool) -> Option<Command> {
    use Command::*;
    let t = short(raw);
    if slash(raw).is_some() {
        return Some(if active { Choose } else { New });
    }
    if has_card
        && matches!(
            t.as_str(),
            "查看计划"
                | "查看任务"
                | "查看执行结果"
                | "执行结果"
                | "查看结果"
                | "任务状态"
                | "任务进度"
                | "查看报告"
                | "查看自动化任务"
                | "查看任务结果"
                | "提交了吗"
                | "发布了吗"
        )
    {
        return Some(Status);
    }
    // short() discards punctuation. Never treat a question as consent to submit or cancel.
    let question = raw
        .trim_end_matches(|c: char| c.is_whitespace() || "。！!，,.".contains(c))
        .ends_with(['?', '？']);
    let submit = matches!(
        t.as_str(),
        "提交吧" | "提交" | "确认提交" | "确认发布" | "保存并启用" | "确认并启用" | "就这样提交"
    );
    if has_card && !active && submit {
        return Some(Status);
    }
    if active {
        if matches!(
            t.as_str(),
            "取消"
                | "算了"
                | "取消任务"
                | "取消计划"
                | "取消发布"
                | "取消草稿"
                | "放弃"
                | "不提交"
                | "不要提交"
                | "cancel"
        ) {
            return Some(if question { Status } else { Cancel });
        }
        if submit || matches!(t.as_str(), "确认" | "确认执行" | "确定" | "confirm") {
            return Some(if question { Status } else { Confirm });
        }
        if has(&t, &["再建", "再创建", "另一个任务", "另外安排"]) {
            return Some(Choose);
        }
    }
    if has(
        &t,
        &[
            "别创建",
            "别新建",
            "先别",
            "不要安排",
            "不要发布",
            "别发布",
            "不要执行",
            "不要创建",
            "不要添加",
            "不用创建",
            "不要定时",
            "不需要定时",
            "解释",
            "怎么",
            "什么意思",
            "为什么",
            "如何",
            "帮我分析",
            "取消自动化",
            "删除自动化",
            "暂停自动化",
            "是否已经创建",
            "有没有创建",
            "之前的任务",
            "执行记录",
        ],
    ) {
        return None;
    }
    if ["是否", "有没有", "为什么", "怎么", "如何", "能不能解释"]
        .iter()
        .any(|p| t.starts_with(p))
    {
        return None;
    }
    // An existing draft must not turn a lookup or a diagnosis into an edit.
    let request = [
        "请安排",
        "请创建",
        "帮我安排",
        "帮我创建",
        "能否帮我",
        "能不能帮我",
    ]
    .iter()
    .any(|prefix| t.starts_with(prefix));
    if !request
        && (question
            || has(
                &t,
                &[
                    "是什么",
                    "什么原因",
                    "失败的原因",
                    "失败原因",
                    "支持哪些",
                    "写了什么",
                    "在哪里",
                    "能访问吗",
                ],
            )
            || ([
                "看看",
                "查一下",
                "排查",
                "帮我排查",
                "帮我看看",
                "帮我查一下",
            ]
            .iter()
            .any(|prefix| t.starts_with(prefix))
                && has(&t, &["自动化任务", "定时任务", "定时发布"])))
    {
        return None;
    }
    // A file created to test a future workflow is not a scheduling request.
    if has(&t, &["测试自动化任务", "测试定时发布", "测试自动化发布"])
        && has(&t, &["建一个", "建立", "创建", "生成", "写个", "写一个"])
        && has(&t, &["文件", "页面", "html"])
        && !time::looks_scheduled(&t)
        && !has(&t, &["加入自动化任务", "创建自动化任务", "安排发布"])
    {
        return None;
    }
    let explicit = has(
        &t,
        &[
            "自动化任务",
            "自动化发布",
            "定时",
            "计划任务",
            "安全值守",
            "值守任务",
        ],
    ) || raw.to_ascii_lowercase().starts_with("schedule ");
    let script = has(&t, &["shell", "脚本", "crontab", "cron任务"])
        && !(has(&t, &["发布", "上线"])
            && has(&t, &["脚本文件", "原样", "不执行"])
            && !has(&t, &["执行脚本", "运行脚本", "写脚本", "生成脚本"]))
        && !has(
            &t,
            &[
                "不要脚本",
                "不要写脚本",
                "不要shell",
                "不用脚本",
                "不使用脚本",
            ],
        );
    if script {
        if t.contains("自动化任务") || active {
            return Some(Explain);
        }
        return None;
    }
    let timing = time::looks_scheduled(&WEB.replace_all(raw, " "));
    if active
        && (timing
            || t.starts_with('/')
            || t.starts_with("目标")
            || t.starts_with("改成")
            || t.starts_with("改为")
            || t.starts_with("改到")
            || t.starts_with("任务内容改为")
            || t.starts_with("http://")
            || t.starts_with("https://")
            || t.starts_with("git@")
            || [
                "分支",
                "产物目录",
                "输出目录",
                "发布目录",
                "健康检查",
                "源文件",
                "发布文件",
                "网站地址",
                "验证地址",
                "页面地址",
                "域名",
            ]
            .iter()
            .any(|field| t.starts_with(field))
            || has(
                &t,
                &[
                    "立即执行",
                    "立即发布",
                    "仅一次",
                    "只执行一次",
                    "用测试页",
                    "改用基础巡检",
                    "改用ai",
                    "不要网页验证",
                    "只读巡检",
                    "安全值守",
                    "资源巡检",
                    "确认发布",
                    "使用当前服务器",
                    "任务内容改为",
                    "改成测试页",
                ],
            ))
    {
        return Some(Change);
    }
    if !(explicit || timing) {
        return None;
    }
    let action = has(
        &t,
        &[
            "巡检", "检查", "监控", "验证", "值守", "检测", "发布", "部署", "上线", "更新", "备份",
            "提醒", "创建", "添加", "加入", "设置", "安排", "执行", "定时", "schedule",
        ],
    );
    if !action && !(timing && has(&t, &["查看", "查询", "核对"])) {
        return None;
    }
    if active {
        Some(Choose)
    } else {
        Some(New)
    }
}

static WEB: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)https?://[^\s"'<>\x60，。；、）)]+[^\s"'<>\x60，。；、）).]"#).unwrap()
});
pub fn safe_urls(raw: &str) -> bool {
    WEB.find_iter(raw)
        .all(|m| crate::publication::normalize_url(m.as_str()).is_ok())
}
static FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"/[^\s"'<>\x60，。；、（）：:;,()]+"#).unwrap());
fn files(raw: &str) -> Result<Vec<String>> {
    let mut result = vec![];
    for m in FILE.find_iter(raw) {
        let invalid_start = raw[..m.start()]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || "._-~".contains(c));
        let invalid_end = raw[m.end()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || "_-/?.#".contains(c));
        ensure!(
            !invalid_start && !invalid_end,
            "请提供以 / 开头的完整文件路径"
        );
        let path = m.as_str();
        ensure!(
            !path.contains(['?', '#', '*', '|', ';', '>', '<']),
            "请提供一个完整文件路径，复杂文件名请使用发布表单"
        );
        crate::publication::validate_path(path)?;
        result.push(path.to_owned());
    }
    Ok(result)
}
pub(super) fn attached_request(raw: &str, path: &str) -> Result<String> {
    crate::publication::validate_path(path)?;
    ensure!(
        files(path)?.as_slice() == [path] && !path.chars().any(char::is_whitespace),
        "文件名含特殊字符，请在定时发布表单填写准确路径"
    );
    let (cmd, body) = slash(raw).unwrap_or(("", raw));
    let masked = WEB.replace_all(body, " ");
    let supplied = files(&masked)?;
    ensure!(supplied.len() <= 1, "附件已是源文件，请只填写一个目标文件");
    if path.ends_with(".zip")
        && !has(raw, &["单文件", "原样", "不解压"])
        && !supplied.first().is_some_and(|p| p.ends_with(".zip"))
    {
        return Ok(format!("{raw}，压缩包 {path}"));
    }
    let message = format!("源文件 {path}，{body}");
    Ok(if cmd.is_empty() {
        message
    } else {
        format!("{cmd} {message}")
    })
}

fn logic(cmd: &str, text: &str) -> Kind {
    let clean = WEB.replace_all(text, " ");
    let t = FILE.replace_all(&clean, " ").to_ascii_lowercase();
    let paths = files(&clean).unwrap_or_default();
    let zip = paths.iter().any(|p| p.ends_with(".zip"));
    let pair = paths.len() == 2;
    if has(
        &t,
        &[
            "删除",
            "关机",
            "重启",
            "清理",
            "卸载",
            "格式化",
            "替换数据库",
        ],
    ) {
        return Kind::Clarify;
    }
    if (cmd == "/发布" || has(&t, &["发布", "部署", "上线", "更新"]))
        && (has(&t, &["git", "仓库", "产物目录", "压缩包"])
            || (text.contains(".git") && text.contains("://"))
            || (zip && !has(&t, &["源文件", "单文件"]) && (!pair || !paths[1].ends_with(".zip"))))
        && !has(&t, &["打包", "编译", "运行脚本", "执行构建", "构建并"])
    {
        return Kind::Site;
    }
    if cmd == "/发布"
        || has(
            &t,
            &[
                "发布",
                "上线",
                "部署",
                "更新网站",
                "更新页面",
                "静态页面",
                "测试页",
            ],
        )
        || (t.contains("html") && t.contains("自动化任务"))
    {
        if !has(&t, &["git", "仓库", "docker", "打包", "编译", "数据库"])
            && (cmd == "/发布"
                || !paths.is_empty()
                || has(
                    &t,
                    &["html", "静态页面", "测试页", "网页", "文件", "配置", "附件"],
                ))
        {
            return Kind::File;
        }
        return Kind::Clarify;
    }
    if has(
        &t,
        &[
            "删除", "重启", "关机", "清理", "替换", "备份", "升级", "更新", "写入", "安装", "脚本",
            "还原",
        ],
    ) {
        return Kind::Clarify;
    }
    if cmd == "/值守" || has(&t, &["值守", "异常登录", "安全", "攻击", "入侵"]) {
        return Kind::Security;
    }
    if !cmd.is_empty()
        || has(
            &t,
            &["检查", "巡检", "查看", "监控", "检测", "查询", "核对"],
        )
    {
        Kind::Inspect
    } else {
        Kind::Clarify
    }
}
impl Plan {
    pub fn from_text(raw: &str, server: Option<ServerId>, now: DateTime<Local>) -> Self {
        let (cmd, body) = slash(raw).unwrap_or(("", raw));
        let kind = logic(cmd, body);
        let title = match kind {
            Kind::Inspect => "服务器巡检",
            Kind::Security => "安全值守",
            Kind::File => "定时文件发布",
            Kind::Site => "静态站点发布",
            Kind::Clarify => "待确认的自动化任务",
        };
        let mut plan = Self {
            key: MessageId::new(),
            server,
            kind,
            stage: Stage::Draft,
            title: title.into(),
            request: body.into(),
            start: None,
            every: 0,
            ai: !body.is_empty() && matches!(kind, Kind::Inspect | Kind::Security),
            source: String::new(),
            destination: String::new(),
            test: false,
            url: None,
            wants_web: false,
            review: None,
            bundle: None,
            timing_error: None,
            path_error: None,
        };
        plan.revise(raw, now);
        plan
    }
    pub fn revise(&mut self, raw: &str, now: DateTime<Local>) {
        let body = slash(raw).map_or(raw, |(_, body)| body);
        let masked = WEB.replace_all(body, " ");
        let text = body.to_ascii_lowercase();
        let input = FILE.replace_all(&masked, " ");
        match time::parse(&input, now) {
            Ok(t) => {
                if t.start.is_some() || t.every.is_some() {
                    self.timing_error = None;
                }
                if let Some(n) = t.every {
                    self.every = n;
                    if n > 0 && t.start.is_none() {
                        self.start = Some(Start::Delay(n))
                    }
                }
                if let Some(start) = t.start {
                    self.start = Some(start)
                }
            }
            Err(e) => self.timing_error = Some(e.to_string()),
        }
        if self.kind == Kind::Clarify
            && self.request != raw
            && has(&text, &[".zip", "git@", "产物目录", "已构建的仓库"])
            && !text.contains("源文件")
        {
            self.kind = Kind::Site;
            self.title = "静态站点发布".into()
        }
        if self.kind == Kind::Site {
            self.review = None;
            self.bundle.get_or_insert_with(Default::default).revise(
                raw,
                &mut self.source,
                &mut self.destination,
                &mut self.url,
            );
            return;
        }
        if self.kind == Kind::Clarify
            && self.request != raw
            && (files(&masked).is_ok_and(|p| !p.is_empty())
                || text.contains("测试页")
                || text.contains("html发布"))
            && !has(
                &self.request.to_ascii_lowercase(),
                &["git", "仓库", "docker"],
            )
        {
            self.kind = Kind::File;
            self.title = "定时文件发布".into();
        }
        if self.kind == Kind::Clarify
            && self.request != raw
            && has(&text, &["只读巡检", "安全值守", "资源巡检", "基础巡检"])
        {
            self.kind = if text.contains("安全值守") {
                Kind::Security
            } else {
                Kind::Inspect
            };
            self.title = if self.kind == Kind::Security {
                "安全值守"
            } else {
                "服务器巡检"
            }
            .into();
            self.request = raw.into();
            self.ai = true;
        }
        if matches!(self.kind, Kind::Inspect | Kind::Security) {
            if let Some(new) = raw
                .strip_prefix("任务内容改为")
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                self.request = new.into();
                self.ai = true;
            }
            if has(&text, &["基础巡检", "资源巡检", "不用ai", "不使用ai"]) {
                self.ai = false;
            } else if text.contains("改用ai") {
                self.ai = true;
            }
        }
        if self.kind != Kind::File {
            return;
        }
        let links = WEB
            .find_iter(raw)
            .map(|m| m.as_str().to_owned())
            .collect::<Vec<_>>();
        self.review = None;
        let files = match files(&masked) {
            Ok(f) => f,
            Err(e) => {
                self.path_error = Some(e.to_string());
                return;
            }
        };
        let text = input.to_ascii_lowercase();
        if has(
            &text.replace(' ', ""),
            &[
                "测试页面",
                "测试页",
                "测试html",
                "html测试",
                "生成页面",
                "生成一个html",
                "新建html",
                "生成html",
            ],
        ) {
            self.test = true;
            self.source.clear()
        }
        if has(
            &text,
            &[
                "http验证",
                "网页验证",
                "网站验证",
                "域名",
                "访问验证",
                "验证地址",
                "http200",
                "网站地址",
                "验证网址",
            ],
        ) {
            self.wants_web = true
        }
        if links.is_empty() && has(&text, &["域名", "网站地址", "验证地址", "验证网址"])
        {
            self.url = None;
        }
        if links.len() == 1 {
            self.url = links.first().cloned();
            self.wants_web = true;
        }
        if text.contains("不要网页验证") {
            self.wants_web = false;
            self.url = None;
        }
        if !files.is_empty() {
            self.path_error = None;
        } else if (masked.contains('/') && !masked.trim_start().starts_with("/发布"))
            || has(&text, &["目标文件改", "源文件改"])
        {
            self.path_error = Some("请提供已有文件的完整路径，不能只写目录。".into());
        }
        match files.as_slice() {
            [src, dst] => {
                self.source = src.clone();
                self.destination = dst.clone();
                self.test = false
            }
            [f] if has(&text, &["源文件", "源路径", "源页面"]) && !text.contains("目标") =>
            {
                self.source = f.clone();
                self.test = false;
            }
            [f] if self.test
                || has(&text, &["目标", "替换到", "发布到", "覆盖", "线上"])
                || !self.source.is_empty() =>
            {
                self.destination = f.clone()
            }
            [f] => self.source = f.clone(),
            [] => {}
            _ => self.path_error = Some("请提供一个源文件和一个目标文件".into()),
        }
        if links.len() > 1 {
            self.url = None;
            self.wants_web = true;
        }
        self.review = None;
    }
    pub fn page(&self) -> Page {
        if self.kind == Kind::Security {
            Page::Security
        } else {
            Page::Automation
        }
    }
    pub fn missing(&self, now: i64) -> Option<String> {
        if self.kind == Kind::Clarify {
            return Some("请说明是只读巡检、安全值守、单文件发布还是已构建的 Git / ZIP 站点发布。不会自动执行构建脚本。".into());
        }
        if self.server.is_none() {
            return Some("先选择本次任务要使用的服务器。".into());
        }
        if let Some(e) = self.timing_error.as_ref().or(self.path_error.as_ref()) {
            return Some(e.clone());
        }
        let Some(start) = &self.start else {
            return Some("什么时候执行？可以回复「15 分钟后」或「明天 17:30」。".into());
        };
        if let Err(e) = start.due(now) {
            return Some(e.to_string());
        }
        if self.kind == Kind::Site {
            if self.every != 0 {
                return Some("站点发布只支持一次，请指定首次时间并回复「仅一次」".into());
            }
            let Some(bundle) = self.bundle.as_ref() else {
                return Some("请补充发布来源".into());
            };
            return bundle
                .validate(&self.source, &self.destination, self.url.as_deref())
                .err()
                .map(|e| e.to_string());
        }
        if self.kind == Kind::File {
            if self.every != 0 {
                return Some("文件发布只支持一次，请回复「仅一次」并指定时间。".into());
            }
            if !self.test && self.source.is_empty() {
                return Some("请提供源文件路径，或回复「用测试页」。".into());
            }
            if self.destination.is_empty() {
                return Some(
                    "要替换服务器上的哪个文件？请提供已有目标文件的完整路径，域名无法确定目录。"
                        .into(),
                );
            }
            let valid = if self.test {
                crate::publication::validate_target(&self.destination)
            } else {
                crate::publication::validate(&self.source, &self.destination)
            };
            if let Err(e) = valid {
                return Some(e.to_string());
            }
            if (self.wants_web || self.url.is_some())
                && !crate::publication::is_page(&self.destination)
            {
                return Some("普通文件仅做 SFTP 回读核对。请回复「不要网页验证」。".into());
            }
            if let Some(url) = &self.url {
                if let Err(e) = crate::publication::normalize_url(url) {
                    return Some(e.to_string());
                }
            }
            if self.wants_web && self.url.is_none() {
                return Some("请补充完整网页地址，包含 http:// 或 https:// 和访问路径。".into());
            }
        }
        None
    }
    pub fn job(&self, now: i64) -> Result<Job> {
        ensure!(self.stage == Stage::Draft, "该草稿已处理");
        if let Some(e) = self.missing(now) {
            anyhow::bail!("{e}")
        }
        let id = self.server.ok_or_else(|| anyhow::anyhow!("未选择服务器"))?;
        let mut j = Job::new(
            self.page(),
            id,
            self.title.clone(),
            if self.ai {
                self.request.clone()
            } else {
                String::new()
            },
            0,
            self.every,
            self.ai,
        )?;
        j.id = self.key.to_string();
        j.next = self
            .start
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("未指定时间"))?
            .due(now)?;
        if matches!(self.kind, Kind::Site | Kind::File) {
            let p = self
                .review
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("请先核对发布前后的版本"))?;
            ensure!(
                (self.kind == Kind::Site) == p.bundle.is_some()
                    && (!self.test || self.kind == Kind::File)
                    && p.bundle == self.bundle
                    && p.source == self.source
                    && p.destination == self.destination
                    && p.verify_url
                        == self
                            .url
                            .as_deref()
                            .map(crate::publication::normalize_url)
                            .transpose()?
                    && p.test_id == self.test.then(|| self.key.to_string()),
                "路径已变化，请重新核对"
            );
            j.publication = Some(p.clone());
        }
        Ok(j)
    }
}
