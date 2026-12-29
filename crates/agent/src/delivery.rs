//! Optional presentation hints. This module cannot select a tool or approve a command.
use rust_ops_common::events::DeploymentStage;

/// Identify release requests in the user's own instruction, never command output.
pub fn requested(input: &str) -> bool {
    let text = input.to_ascii_lowercase();
    if [
        "不要部署",
        "不要发布",
        "暂不发布",
        "暂不部署",
        "不执行",
        "不要执行",
        "只看",
        "只查",
        "仅查看",
        "只读",
        "仅规划",
        "只做计划",
        "怎么部署",
        "如何部署",
        "部署方案",
        "部署教程",
        "发布计划",
        "发布记录",
        "部署日志",
        "部署状态",
        "部署记录",
        "发布状态",
        "发布日志",
        "发布说明",
        "检查部署",
        "查看部署",
        "只规划",
        "deployment status",
        "定时发布",
        "自动化任务",
        "how to deploy",
        "do not deploy",
        "deployment guide",
        "deployment logs",
        "plan only",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        return false;
    }
    [
        "部署",
        "重新发布",
        "上线",
        "发布",
        "更新到线上",
        "更新到官网",
        "更新到网页",
        "替换线上",
        "推到线上",
        "回滚到",
    ]
    .iter()
    .any(|s| text.contains(s))
        || text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| matches!(word, "deploy" | "redeploy" | "publish" | "rollout"))
}

pub(crate) fn stage(arguments: &str) -> Option<DeploymentStage> {
    let args: serde_json::Value = serde_json::from_str(arguments).ok()?;
    serde_json::from_value(args.get("deploymentStage")?.clone()).ok()
}

#[test]
fn delivery_is_optional_and_limited_to_actions() {
    for s in [
        "查看ops服务的git，然后重新打包部署",
        "把官网更新到线上",
        "Redeploy my app",
    ] {
        assert!(requested(s));
    }
    for s in [
        "只看部署状态",
        "怎么部署",
        "先写部署方案",
        "不要发布",
        "查看服务",
        "show deployment logs",
    ] {
        assert!(!requested(s));
    }
    assert_eq!(
        stage(r#"{"deploymentStage":"publish"}"#),
        Some(DeploymentStage::Publish)
    );
    assert_eq!(stage(r#"{"deploymentStage":"success"}"#), None);
}
