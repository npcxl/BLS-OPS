mod budget_tests {
    use serde_json::{json, Value};

    use super::super::runner::{estimate_tokens, prune_conversation};

    fn conversation() -> Vec<serde_json::Value> {
        vec![
            json!({"role": "system", "content": "系统提示"}),
            json!({"role": "user", "content": "旧问题"}),
            json!({
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": "c1",
                    "type": "function",
                    "function": {"name": "run_shell", "arguments": "{}"},
                }],
            }),
            json!({"role": "tool", "tool_call_id": "c1", "content": "旧结果"}),
            json!({"role": "assistant", "content": "旧回答"}),
            json!({"role": "user", "content": "新问题"}),
            json!({
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": "c2",
                    "type": "function",
                    "function": {"name": "run_shell", "arguments": "{}"},
                }],
            }),
            json!({"role": "tool", "tool_call_id": "c2", "content": "新结果"}),
        ]
    }

    /// 预算只够 system + 最后一问 + 最后一组工具调用。
    #[test]
    fn keeps_the_last_tool_round_intact() {
        let mut messages = conversation();
        let budget = estimate_tokens(&messages[0])
            + estimate_tokens(&messages[5])
            + estimate_tokens(&messages[6])
            + estimate_tokens(&messages[7]);
        prune_conversation(&mut messages, budget);

        let roles: Vec<&str> = messages
            .iter()
            .filter_map(|message| message["role"].as_str())
            .collect();
        assert_eq!(roles, ["system", "user", "assistant", "tool"]);
        assert_eq!(messages[2]["tool_calls"][0]["id"], "c2");
        assert_eq!(messages[3]["tool_call_id"], "c2");
        // 更早的那一轮整体丢弃，不是只删掉结果留一个悬空的 tool_calls。
        assert!(!messages
            .iter()
            .any(|message| message["tool_call_id"] == "c1"));
    }

    /// 预算连最新一组都放不下：截断正文，但**绝不拆散**配对。
    ///
    /// L3 新增「最后一条 user 永久保留」后，结果比旧实现多保留一个 user：
    /// 历史（旧问 / 旧调用 / 旧回答）折进 system 摘要，最新一问与最新一组保留。
    #[test]
    fn clamps_oversized_round_without_breaking_pairing() {
        let mut messages = conversation();
        let budget = estimate_tokens(&messages[0]) + 1;
        prune_conversation(&mut messages, budget);

        let roles: Vec<&str> = messages
            .iter()
            .filter_map(|message| message["role"].as_str())
            .collect();
        assert_eq!(roles, ["system", "user", "assistant", "tool"]);
        assert!(messages[3]["content"].as_str().unwrap_or_default().len() <= 1024 + 32);
    }

    /// 预算充足时不动任何东西。
    #[test]
    fn keeps_everything_when_budget_is_enough() {
        let mut messages = conversation();
        prune_conversation(&mut messages, 1_000_000);
        assert_eq!(messages.len(), conversation().len());
    }

    /* ---------------- L1 / L2 / L3 ---------------- */

    fn long_tool_result(lines: usize) -> String {
        (0..lines)
            .map(|index| format!("line {index} {}", "x".repeat(40)))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 配对校验：`assistant(tool_calls)` 与它后面连续的 `role: tool` 必须同进同出。
    fn assert_tool_pairs(messages: &[Value]) {
        let mut pending: Vec<String> = Vec::new();
        for message in messages {
            match message["role"].as_str() {
                Some("assistant") => {
                    assert!(
                        pending.is_empty(),
                        "上一条 assistant 的 tool 结果没接上：{message}"
                    );
                    if let Some(calls) = message["tool_calls"].as_array() {
                        pending = calls
                            .iter()
                            .map(|call| call["id"].as_str().unwrap_or("").to_string())
                            .collect();
                    }
                }
                Some("tool") => {
                    let id = message["tool_call_id"].as_str().unwrap_or("");
                    let at = pending.iter().position(|item| item == id);
                    assert!(at.is_some(), "孤立的 tool 消息：{message}");
                    pending.remove(at.unwrap());
                }
                _ => assert!(pending.is_empty(), "tool 结果被别的消息拆散了"),
            }
        }
        assert!(pending.is_empty(), "assistant(tool_calls) 后面缺 tool 结果");
    }

    /// L1：只瘦身**旧的**工具结果；最近 4 个单元保持原样。
    #[test]
    fn l1_slims_only_old_tool_results() {
        let old = long_tool_result(60);
        let middle = long_tool_result(60);
        let recent = long_tool_result(60);
        let mut messages = vec![
            json!({"role": "system", "content": "系统提示"}),
            json!({"role": "user", "content": "旧问题"}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "c1", "type": "function", "function": {"name": "run_shell", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c1", "content": old}),
            json!({"role": "assistant", "content": "旧回答"}),
            json!({"role": "user", "content": "中间问题"}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "c2", "type": "function", "function": {"name": "run_shell", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c2", "content": middle}),
            json!({"role": "assistant", "content": "中间回答"}),
            json!({"role": "user", "content": "新问题"}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "c3", "type": "function", "function": {"name": "run_shell", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c3", "content": recent}),
        ];
        let before: usize = messages.iter().map(estimate_tokens).sum();
        let report = prune_conversation(&mut messages, before - 20);

        assert_eq!(report.slimmed, 1, "只该瘦身最旧的那条工具结果");
        let slimmed = messages[3]["content"].as_str().unwrap();
        assert!(slimmed.contains("省略"));
        assert!(slimmed.lines().count() <= 21);
        // 最近 4 个单元（中间与最新工具结果）不瘦身。
        assert_eq!(messages[7]["content"].as_str().unwrap(), middle);
        assert_eq!(messages[11]["content"].as_str().unwrap(), recent);
        assert_eq!(report.folded, 0);
        assert_eq!(report.dropped_units, 0);
    }

    /// L2/L3：任何预算下都不产生孤立 tool；报告与实际估算一致。
    #[test]
    fn folding_and_dropping_keep_pairs_and_report() {
        let big = long_tool_result(120);
        let mut messages = vec![
            json!({"role": "system", "content": "系统提示"}),
            json!({"role": "user", "content": "最初的需求"}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "c1", "type": "function", "function": {"name": "run_shell", "arguments": "{\"command\":\"uname -a\"}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c1", "content": big}),
            json!({"role": "assistant", "content": "第一轮结论", "tool_calls": [
                {"id": "c2", "type": "function", "function": {"name": "run_shell", "arguments": "{\"command\":\"df -h\"}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c2", "content": big}),
            json!({"role": "user", "content": "继续"}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "c3", "type": "function", "function": {"name": "run_shell", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c3", "content": big}),
            json!({"role": "user", "content": "最新问题"}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "c4", "type": "function", "function": {"name": "run_shell", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c4", "content": big}),
        ];
        for budget in [1_000_000usize, 20_000, 5_000, 2_000] {
            let mut copy = messages.clone();
            let report = prune_conversation(&mut copy, budget);
            assert_tool_pairs(&copy);
            assert_eq!(
                report.after_tokens,
                copy.iter().map(estimate_tokens).sum::<usize>(),
                "afterTokens 必须等于裁剪后序列的估算"
            );
            assert_eq!(copy[0]["role"], "system");
            assert!(
                copy.iter()
                    .any(|message| message["role"] == "user" && message["content"] == "最新问题"),
                "最后一条 user 必须保留"
            );
        }
        // 预算很紧时确实走到了折叠（摘要写进 system）。
        let mut tight = messages.clone();
        let report = prune_conversation(&mut tight, 2_000);
        assert!(report.folded + report.dropped_units > 0);
        let system = tight[0]["content"].as_str().unwrap_or("");
        assert!(system.contains("【早期摘要】"));
        assert!(system.contains("uname -a") || system.contains("df -h"));
    }

    /// 16K 下限：system 与最后一条 user 仍在，序列可被接口接受（无孤立 tool）。
    #[test]
    fn tiny_budget_keeps_system_and_last_user() {
        let big = long_tool_result(400);
        let mut messages = vec![json!({"role": "system", "content": "系统提示"})];
        for index in 0..6 {
            messages.push(json!({"role": "user", "content": format!("问题 {index}")}));
            messages.push(json!({
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": format!("c{index}"),
                    "type": "function",
                    "function": {"name": "run_shell", "arguments": "{}"},
                }],
            }));
            messages
                .push(json!({"role": "tool", "tool_call_id": format!("c{index}"), "content": big}));
        }
        messages.push(json!({"role": "user", "content": "最新问题"}));
        messages.push(json!({"role": "assistant", "content": "好的"}));

        let budget = crate::deployment::ai::capability::MIN_INPUT_TOKENS as usize;
        let report = prune_conversation(&mut messages, budget);
        assert_tool_pairs(&messages);
        assert_eq!(messages[0]["role"], "system");
        assert!(messages[0]["content"]
            .as_str()
            .unwrap_or("")
            .contains("系统提示"));
        assert_eq!(
            messages
                .iter()
                .filter(|message| message["role"] == "user")
                .next_back()
                .and_then(|message| message["content"].as_str()),
            Some("最新问题")
        );
        assert!(report.before_tokens >= report.after_tokens);
    }

    /// L1 同时瘦身旧的文本协议 `<tool_result>` 与历史 `操作记录（` 块，避免多轮历史撑爆上下文。
    #[test]
    fn l1_slims_old_text_tool_results_and_historical_session_facts() {
        let long_fact = format!(
            "操作记录（成功）：nginx -T\n标准输出：\n{}",
            long_tool_result(60)
        );
        let long_xml = format!(
            "<tool_result name=\"run_shell\" exit=\"0\">\n{}\n</tool_result>",
            long_tool_result(60)
        );
        let mut messages = vec![
            json!({"role": "system", "content": "系统提示"}),
            json!({"role": "user", "content": "第一轮"}),
            json!({"role": "assistant", "content": long_fact}),
            json!({"role": "user", "content": long_xml}),
            json!({"role": "assistant", "content": "中间总结"}),
            json!({"role": "user", "content": "第二轮"}),
            json!({"role": "assistant", "content": "第二轮回复"}),
            json!({"role": "user", "content": "第三轮"}),
            json!({"role": "assistant", "content": "第三轮回复"}),
            json!({"role": "user", "content": "最新问题"}),
        ];
        let before: usize = messages.iter().map(estimate_tokens).sum();
        let report = prune_conversation(&mut messages, before - 50);
        assert_eq!(report.slimmed, 2);
        assert!(messages[2]["content"].as_str().unwrap().contains("省略"));
        assert!(messages[3]["content"].as_str().unwrap().contains("省略"));
    }

    /// L2 折叠连续单元时使用递增段号（第1-1段、第2-2段…），不再重复写死第2-2段。
    #[test]
    fn l2_fold_uses_sequential_segment_numbers() {
        let long_a = long_tool_result(40);
        let long_b = long_tool_result(40);
        let mut messages = vec![
            json!({"role": "system", "content": "系统提示"}),
            json!({"role": "user", "content": format!("第一轮需求\n{long_a}")}),
            json!({"role": "assistant", "content": format!("第一轮分析\n{long_b}")}),
            json!({"role": "user", "content": "最新问题"}),
            json!({"role": "assistant", "content": "最新回复"}),
        ];
        let report = prune_conversation(&mut messages, 300);
        assert!(report.folded >= 2);
        let system = messages[0]["content"].as_str().unwrap_or("");
        assert!(system.contains("第1-1段"), "{system}");
        assert!(system.contains("第2-2段"), "{system}");
    }
}

/*
 * 思考强度 → 行为段：四档各自命中，未知档走默认。
 *
 * 行为段只写"怎么做"，权限与审批完全不受影响（这里用 ToolRisk 与常量锁住）。
 */
mod thinking_tests {
    use super::super::protocol::{
        intent_guidance, reply_language_rule, thinking_guidance, tool_prompt, Lang, ToolRisk,
        MAX_ROUNDS,
    };

    #[test]
    fn each_effort_has_its_own_block() {
        for (effort, marker) in [
            ("low", "思考强度：低"),
            ("medium", "思考强度：中"),
            ("high", "思考强度：高"),
            ("max", "思考强度：最高"),
        ] {
            let text = thinking_guidance(Some(effort), Lang::Zh);
            assert!(text.contains(marker), "{effort} 应命中自己的行为段");
        }
        // 大小写 / 前后空白不影响。
        assert!(thinking_guidance(Some(" MAX "), Lang::Zh).contains("思考强度：最高"));
    }

    #[test]
    fn unknown_effort_falls_back_to_default() {
        let default = thinking_guidance(None, Lang::Zh);
        assert!(default.contains("思考强度：默认"));
        assert_eq!(default, thinking_guidance(Some("auto"), Lang::Zh));
        assert_eq!(default, thinking_guidance(Some("N/A"), Lang::Zh));
    }

    /// 只查询 → 只读：即使开了完全权限也不顺手改；命令用途不明确先换工具。
    #[test]
    fn intent_guidance_keeps_queries_read_only() {
        let text = intent_guidance(Lang::Zh);
        assert!(text.contains("只查询"));
        assert!(text.contains("完全权限"), "要写明完全权限也不改变查询范围");
        assert!(text.contains("只读"));
        assert!(text.contains("用途不明确"));
        assert!(text.contains("实际错误"));
    }

    /**
     * 英文界面下四段提示词必须**整段英文**：只要混进中文，模型就会顺着
     * 中文继续回答 —— 这正是"切英文还是满屏中文"的根因。
     */
    #[test]
    fn english_locale_switches_every_prompt_block() {
        for effort in ["low", "medium", "high", "max", "auto"] {
            let text = thinking_guidance(Some(effort), Lang::En);
            assert!(
                !text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "{effort} 的英文段里不能有中文"
            );
        }
        for text in [
            intent_guidance(Lang::En),
            tool_prompt(Lang::En),
            reply_language_rule(Lang::En),
        ] {
            assert!(
                !text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "英文段里不能有中文"
            );
        }
        assert!(reply_language_rule(Lang::En).contains("English only"));
        let zh = reply_language_rule(Lang::Zh);
        assert!(zh.contains("只用简体中文"));
        assert!(zh.contains("不要中英混写"));
        // 语言判定：`en` / `en-US` 走英文，其余（含未传）走中文。
        assert_eq!(Lang::from_locale(Some("en")), Lang::En);
        assert_eq!(Lang::from_locale(Some("en-US")), Lang::En);
        assert_eq!(Lang::from_locale(Some("zh-CN")), Lang::Zh);
        assert_eq!(Lang::from_locale(None), Lang::Zh);
    }

    /// 低档只是"直接做"，不改风险分级、审批门槛与轮数上限。
    #[test]
    fn effort_does_not_touch_risk_or_limits() {
        let low = thinking_guidance(Some("low"), Lang::Zh);
        assert!(low.contains("读原文"), "低档也必须先读原文再改");
        assert!(!low.contains("无需确认"));

        assert!(!ToolRisk::Read.needs_approval());
        assert!(ToolRisk::Write.needs_approval(), "低档下写操作仍要确认");
        assert!(ToolRisk::Danger.needs_approval(), "低档下危险操作仍要确认");
        assert_eq!(MAX_ROUNDS, 0, "思考档位不改变默认不限轮数的设置");
    }
}

/*
 * 用户可见表达只维护**一份**：工具协议说"怎么做"，表达规则说"哪些内容
 * 进对话"。这里锁住收敛结果，防止要求又散回多个提示词里互相打架。
 */
mod expression_tests {
    use super::super::protocol::{
        intent_guidance, preamble_guidance, preamble_text, tool_prompt, Lang, StepCategory,
    };

    #[test]
    fn expression_rules_keep_internal_mechanics_out_of_the_reply() {
        let zh = preamble_guidance(Lang::Zh);
        assert!(zh.contains("用户表达规则"), "要有唯一的一份表达规则");
        for needle in ["intent", "taskId", "计划登记", "平台识别错了"] {
            assert!(
                zh.contains(needle),
                "内部机制默认不进对话，规则里要明确点名：{needle}"
            );
        }
        assert!(zh.contains("尚不能确认"), "结果未知时必须如实写不确定");
        // 权限与风险披露不能被"简洁"吞掉。
        assert!(zh.contains("影响与确认"));
    }

    #[test]
    fn internal_correction_rules_are_not_repeated_in_scope_guidance() {
        let zh = intent_guidance(Lang::Zh);
        assert!(
            !zh.contains("平台识别错了"),
            "内部纠错不播报只写在表达规则里，不要两处重复"
        );
        // 范围约束本身仍然保留。
        assert!(zh.contains("只查询"));
        assert!(zh.contains("用途不明确"));
    }

    #[test]
    fn tool_protocol_does_not_demand_a_sentence_per_failure() {
        let zh = tool_prompt(Lang::Zh);
        assert!(
            !zh.contains("先用一句话说明你判断到的原因"),
            "失败时是否说明、说多少由表达规则决定，工具协议不再强制逐条播报"
        );
        assert!(zh.contains("用户表达规则"), "失败叙事要指回唯一来源");
        assert!(
            !zh.contains("下一步建议。") || zh.contains("确实还有需要用户做的下一步"),
            "收尾不再固定附加下一步建议"
        );
    }

    #[test]
    fn preamble_fallback_does_not_repeat_a_template_tail() {
        let text = preamble_text(Lang::Zh, None, "run_shell", None, "docker ps");
        assert_eq!(text, "先执行 docker ps");
        assert!(!text.contains("确认结果后再继续"), "不要模板化的固定尾巴");
        assert_eq!(
            preamble_text(
                Lang::Zh,
                None,
                "read_file",
                Some("/etc/nginx/nginx.conf"),
                ""
            ),
            "先读取 /etc/nginx/nginx.conf"
        );
    }

    /// 历史 / 快照恢复要靠它把类别带回来；认不出时必须保守放弃，不能猜。
    #[test]
    fn step_category_round_trips_from_history() {
        assert_eq!(
            StepCategory::from_code("internal"),
            Some(StepCategory::Internal)
        );
        assert_eq!(
            StepCategory::from_code(" DENIED "),
            Some(StepCategory::Denied)
        );
        assert_eq!(
            StepCategory::from_code("executed"),
            Some(StepCategory::Executed)
        );
        assert_eq!(StepCategory::from_code(""), None);
        assert_eq!(StepCategory::from_code("bogus"), None);
    }
}
