use super::{plan::*, time::Start, Page};
use crate::publication::Publication;
use chrono::{Local, TimeZone};
use rust_ops_common::ids::ServerId;

fn draft(text: &str) -> Plan {
    Plan::from_text(text, Some(ServerId::new()), Local::now())
}

#[test]
fn explicit_intent_keeps_inspection_questions_and_shell_requests_in_chat() {
    for question in [
        "帮我检查最近 15 分钟的错误日志",
        "查看今天上午十点的日志",
        "怎么创建自动化任务？",
        "不要创建自动化任务，只检查服务",
        "帮我写一个定时发布用的 shell 脚本",
        "查看自动化任务执行记录",
        "查看所有服务",
        "立即执行检查磁盘命令",
        "检查 /var/www/index.html",
        "帮我建立一个 html文件 来测试自动化任务发布的 建立好了后 给我路径",
    ] {
        assert_eq!(classify(question, false, false), None, "{question}");
    }
    for msg in [
        "每天上午八点检查磁盘",
        "每小时检查是否有异常登录",
        "帮我创建自动化任务，检查证书",
        "下午五点发布测试页面",
        "17:30 检查磁盘",
        "每半小时检查一次异常登录",
        "后天晚上八点执行巡检",
    ] {
        assert_eq!(classify(msg, false, false), Some(Command::New), "{msg}");
    }
    assert_eq!(
        classify("自动化任务里写个 shell 脚本", false, false),
        Some(Command::Explain)
    );
    assert_eq!(classify("提交吧", false, false), None);
    assert_eq!(classify("提交吧", true, true), Some(Command::Confirm));
    assert_eq!(classify("提交吧", false, true), Some(Command::Status));
    assert_eq!(classify("还是不要提交", true, true), None);
    assert_eq!(classify("取消草稿", true, true), Some(Command::Cancel));
    assert_eq!(classify("再建一个任务", true, true), Some(Command::Choose));
}
#[test]
fn punctuation_cannot_turn_a_question_into_draft_approval() {
    for text in [
        "确认发布？",
        "提交？!",
        "取消草稿?",
        "确认执行 ？",
        "confirm?",
        "cancel？",
    ] {
        assert_eq!(classify(text, true, true), Some(Command::Status), "{text}");
    }
    for text in ["确认发布。", "提交！", "confirm"] {
        assert_eq!(classify(text, true, true), Some(Command::Confirm), "{text}");
    }
    assert_eq!(
        classify("能不能帮我每天检查磁盘？", false, false),
        Some(Command::New)
    );
}

#[test]
fn talking_about_a_schedule_or_a_file_does_not_change_a_draft() {
    for text in [
        "帮我建立一个 html文件 来测试自动化任务发布的 建立好了后 给我路径",
        "生成一份配置文件，用来测试定时发布，先把路径给我",
        "检查 /srv/demo/index.html 是否存在",
        "/opt/demo/app.yaml 里面写了什么",
        "目标文件在哪里",
        "只看一下这个域名，不要发布",
        "/opt/demo/app.yaml 里面写了什么？",
        "https://demo.invalid/index.html 可以访问吗？",
        "当前 Git 分支是什么",
        "核对这个域名的证书",
        "检查源文件内容",
        "HTTP 服务为什么没有响应",
        "帮我排查自动化任务发布失败的原因",
        "别创建自动化任务，先检查这个文件",
        "看看每天八点执行的自动化任务有没有报错",
        "定时发布支持哪些文件？",
    ] {
        for active in [false, true] {
            assert_eq!(
                classify(text, active, active),
                None,
                "{text} active={active}"
            );
        }
    }
    for text in [
        "目标 /srv/www/index.html",
        "分支 release/demo",
        "改为十分钟后",
        "验证地址 https://demo.invalid/index.html",
        "/tmp/demo.conf",
    ] {
        assert_eq!(classify(text, true, true), Some(Command::Change), "{text}");
    }
    assert_eq!(
        classify("十分钟后发布 /tmp/a.yaml 到 /srv/a.yaml", false, false),
        Some(Command::New)
    );
}

#[test]
fn follow_up_preserves_first_request_and_forces_fresh_review() {
    let now = Local::now();
    let raw="帮我创建一个 HTML 测试页面，加入自动化任务，15分钟后发布。发布前检查页面完整性，验证通过后再替换，失败则保留原版本。";
    assert_eq!(classify(raw, false, false), Some(Command::New));
    let mut p = draft(raw);
    assert!(p.test && !p.ai);
    assert_eq!(p.kind, Kind::File);
    assert!(p.missing(now.timestamp()).unwrap().contains("文件"));
    let supplemental = "确认发布，目录随便选，域名放到 demo.invalid";
    assert_eq!(classify(supplemental, true, true), Some(Command::Change));
    p.revise(supplemental, now);
    assert!(p.job(now.timestamp()).is_err());
    p.revise("目标 /srv/site/index.html", now);
    assert!(p.missing(now.timestamp()).unwrap().contains("网页地址"));
    p.revise("验证地址 https://demo.invalid/site/index.html", now);
    assert_eq!(p.destination, "/srv/site/index.html");
    assert_eq!(p.start, Some(Start::Delay(15)));
    assert_eq!(p.missing(now.timestamp()), None);
    assert!(p.job(now.timestamp()).is_err());
    let proof: Publication = serde_json::from_value(serde_json::json!({
        "source":"","destination":p.destination,"version":"new","previous":"old",
        "endpoint":"mock","test_id":p.key.to_string(),"verify_url":p.url
    }))
    .unwrap();
    p.review = Some(proof);
    let j = p.job(1000).unwrap();
    assert_eq!(j.next, 1900);
    assert!(j.publication.is_some());
    let mut failed_publish = j.clone();
    failed_publish.failed = true;
    failed_publish.updated = 2000;
    assert!(!failed_publish.retryable());
    assert!(!j.ai && j.every == 0 && j.prompt.is_empty());
    let mut changed = p.clone();
    changed.url = Some("https://other.invalid/".into());
    assert!(changed.job(1000).is_err());
    p.revise("改成 /srv/other.html", now);
    assert!(p.review.is_none());
    assert!(p.job(1000).is_err());
}
#[test]
fn paths_cannot_be_inferred_from_urls_or_a_non_html_filename() {
    let now = Local::now();
    let mut p = draft("15分钟后发布测试页 https://web.invalid/test.html");
    assert!(p.destination.is_empty());
    for text in [
        "目标 ../bad.html",
        "目标 ./relative/index.html",
        "目标 /a/b.html.js",
        "目标 /a/b.html#/link",
        "目标 /var/www/",
        "目标 /a/../b.html",
    ] {
        p.revise(text, now);
        assert!(p.missing(now.timestamp()).is_some(), "{text}");
    }
    p.revise("目标 /www/线上/index.html", now);
    assert!(p.missing(now.timestamp()).is_none());
    p.revise("改成每 10 分钟重复", now);
    assert!(p.missing(now.timestamp()).unwrap().contains("一次"));
    assert!(!safe_urls("验证 https://example.org/path?secret=mysecret"));
    assert!(!safe_urls("验证 https://user:password@example.org/test"));
    let explicit = draft("/发布 /srv/next.html /srv/site/index.html 10分钟后");
    assert_eq!(explicit.source, "/srv/next.html");
    assert_eq!(explicit.destination, "/srv/site/index.html");
    assert!(!explicit.test);
}
#[test]
fn security_and_automation_keep_separate_schedules() {
    let mut p = draft("每半小时检查异常登录");
    let j = p.job(10000).unwrap();
    assert_eq!(j.page, Page::Security);
    assert!(j.ai);
    assert_eq!(j.next, 11800);
    assert_eq!(j.every, 1800);
    p.revise("改用基础巡检", Local::now());
    let basic = p.job(10000).unwrap();
    assert!(!basic.ai);
    assert!(basic.prompt.is_empty());
    let mut check = draft("15分钟后检查磁盘");
    check.revise("任务内容改为检查磁盘和负载", Local::now());
    assert_eq!(check.job(1000).unwrap().prompt, "检查磁盘和负载");
    let now = Local.with_ymd_and_hms(2026, 4, 4, 12, 5, 0).unwrap();
    check.revise("明天 17:30", now);
    assert!(check.job(now.timestamp() + 172800).is_err());
    check.stage = Stage::Cancelled;
    assert!(check.job(now.timestamp()).is_err());
}
#[test]
fn ambiguous_work_never_turns_into_a_generic_command() {
    for text in [
        "加入自动化任务，十五分钟后从 Git 仓库打包发布",
        "五分钟后重启服务",
        "五分钟后删除测试页",
        "10分钟后备份数据库",
    ] {
        let p = draft(text);
        assert_eq!(p.kind, Kind::Clarify, "{text}");
        assert!(p.job(0).is_err());
    }
    assert!(Plan::from_text("每小时检查服务", None, Local::now())
        .job(0)
        .is_err());
}
#[test]
fn missing_evidence_is_never_reported_as_success() {
    let empty = super::super::Observer::default();
    assert!(empty.report("检查通过".into()).is_err());
    let partial = super::super::Observer {
        success: 2,
        failed: 1,
    };
    assert!(partial
        .report("检查结果".into())
        .unwrap()
        .contains("部分检查失败"));
}

#[test]
fn static_site_is_reviewed_after_supplements_and_never_auto_submitted() {
    let raw = "帮我安排15分钟后发布 Git 仓库 https://example.org/team/web，目标 /srv/example/live";
    assert_eq!(classify(raw, false, false), Some(Command::New));
    let mut p = draft(raw);
    let now = Local::now();
    assert!(p.kind == Kind::Site);
    assert!(p.missing(now.timestamp()).unwrap().contains("分支"));
    p.revise("分支 release/main，产物目录 ui/dist", now);
    assert_eq!(p.source, "https://example.org/team/web.git");
    assert_eq!(p.destination, "/srv/example/live");
    assert_eq!(p.missing(now.timestamp()), None);
    assert!(p.job(now.timestamp()).is_err());
    for bad in [
        "目标 /srv/web/dist;unexpected",
        "目标 /srv/x/one，目标 /srv/x/two",
        "https://a.invalid/a/b?x=1",
        "分支 deploy..main",
        "产物目录 /etc/config",
    ] {
        let mut altered = p.clone();
        altered.revise(bad, now);
        assert!(altered.missing(now.timestamp()).is_some(), "{bad}");
    }
}

#[test]
fn single_files_keep_their_exact_paths_and_require_review() {
    let now = Local::now().timestamp();
    for (src, dst) in [
        ("/staging/docker.yaml", "/etc/app/docker.yaml"),
        ("/tmp/a", "/opt/tool"),
        ("/a.zip", "/b.zip"),
        ("/tmp/a.php", "/var/www/index.php"),
    ] {
        let raw = format!("/发布 {src} {dst} 10分钟后");
        let p = draft(&raw);
        assert_eq!(p.kind, Kind::File, "{raw}");
        assert_eq!((&*p.source, &*p.destination), (src, dst));
        assert!(p.missing(now).is_none(), "{:?}", p.missing(now));
        assert!(p.job(now).is_err());
    }
    let p = draft(
        &attached_request("10分钟后将附件发布到 /etc/app.yaml", "/staged/配置.yaml").unwrap(),
    );
    assert_eq!(p.kind, Kind::File);
    assert_eq!(p.source, "/staged/配置.yaml");
    assert_eq!(p.destination, "/etc/app.yaml");
    assert!(p.missing(now).is_none());
    assert!(attached_request("10分钟后发布 /a /b", "/c").is_err());
    assert!(draft("/发布 /a /b 10分钟后 验证地址 https://example.org")
        .missing(now)
        .is_some());
    assert!(draft("/发布 /a /b/ 10分钟后").missing(now).is_some());
    assert_eq!(
        draft("定时发布压缩包 /a.zip，目标 /srv/site").kind,
        Kind::Site
    );
}

#[test]
fn existing_reviewed_file_drafts_keep_their_wire_tag() {
    let saved =
        serde_json::to_string(&draft("/发布 /tmp/src.html /var/www/index.html 15分钟后")).unwrap();
    assert!(saved.contains(r#""kind":"Html""#));
    assert_eq!(
        serde_json::to_string(&serde_json::from_str::<Plan>(&saved).unwrap()).unwrap(),
        saved
    );
}
