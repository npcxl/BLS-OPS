//! Only a directive in the current draft may opt this task into plan review.
//! Never inspect attachment bodies, previous turns or saved mode flags.
use regex::Regex;
use std::sync::LazyLock;

pub(crate) fn requests_plan(input: &str) -> bool {
    static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[，。！？,;；:：]\s*)(?:(?:请|麻烦|你|帮我|给我|这次|我们|能否|能不能|需要|开始前|执行前|在动手前)\s*)*先\s*(?:(?:帮我|给我|做|列|制定|写|提供|给|出|一个|一份|一下|个|份)\s*)*(?:规划|计划(?:一下|再|后|好|并|$|[\s，。！？,;；:：])|方案)|(?:^|[,;:]\s*)(?:please\s+)?(?:plan\s+(?:first\b|before\b)|(?:make|draft|give me|show me|write|create)\s+(?:a\s+)?plan\s+first\b|first,?\s+plan\b)").expect("valid plan directive")
    });
    let text = input.trim_start();
    if let Some(rest) = text.strip_prefix("/plan") {
        return rest.is_empty() || rest.starts_with(char::is_whitespace);
    }
    let first = text.lines().next().unwrap_or_default();
    !first.starts_with(['/', '>', '`']) && DIRECTIVE.is_match(first)
}

#[cfg(test)]
mod tests {
    use super::requests_plan;

    #[test]
    fn plan_review_requires_an_explicit_request_in_this_draft() {
        for input in [
            "请先规划一下，再部署",
            "部署网站，先给我一份计划。",
            "先计划再执行",
            "帮我先做个计划",
            "先给我一个方案",
            " /plan 发布网站",
            "Plan first, then deploy",
            "Please draft a plan first",
        ] {
            assert!(requests_plan(input), "{input}");
        }
        for input in [
            "发布网站",
            "不用先规划，直接执行",
            "请不要先规划",
            "先查看计划任务",
            "先计划任务列表",
            "除非用户说明要先规划",
            "解释「先规划」是什么意思",
            "查看日志\n先规划再执行",
            "/grill-me 先规划",
            "/planner",
            "Don't plan first",
            "继续",
        ] {
            assert!(!requests_plan(input), "{input}");
        }
    }

    #[test]
    fn old_mode_flags_are_ignored_without_losing_explicit_rules_or_depth() {
        let config: crate::config::UiConfig = serde_json::from_value(serde_json::json!({
            "planning": true,
            "work": {"by_server": {"a": {"planning":true, "depth": 3, "always_review":true}}}
        }))
        .unwrap();
        let value = serde_json::to_value(config).unwrap();
        assert!(value.get("planning").is_none());
        let server = &value["work"]["by_server"]["a"];
        assert!(server.get("planning").is_none());
        assert_eq!(server["always_review"], true);
        assert_eq!(server["depth"], 3);
    }
}
