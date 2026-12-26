use serde_json::json;

use super::protocol::{
    looks_like_tool_call, parse_tool_calls, redact, strip_tool_calls, tail_truncate, Lang,
    StepCategory, ToolRisk, MODEL_OUTPUT_LIMIT,
};
use super::tools::{
    absolute_path, classify_shell, describe_impact, describe_impact_lang, has_sudo, plan_tool,
    plan_tool_for_locale, plan_write_backup, shell_may_write, shell_write_targets, strip_markers,
    BackupPolicy, BACKUP_MARKER, PWD_MARKER,
};

fn has_chinese(text: &str) -> bool {
    text.chars()
        .any(|ch| ('\u{4e00}'..='\u{9fa5}').contains(&ch))
}

/// 模型不按我们的 `<tool>` 写、而用它自己的调用标记时，也必须识别出来。
///
/// 这是线上真实遇到过的形态：deepseek 系模型返回
/// `<|DSL|calls><|DSL|invoke name="run_shell">{"command":"pwd"}`，
/// 之前整段被当普通回答显示，卡片显示"完成 0 步"。
#[test]
fn recognises_the_models_own_tool_call_markup() {
    let text =
        "<|DSL|calls><|DSL|invoke name=\"run_shell\">\n{\"command\":\"pwd && ls -la /root\"}";
    let calls = parse_tool_calls(text);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "run_shell");
    assert_eq!(calls[0].body, "{\"command\":\"pwd && ls -la /root\"}");

    // 展示给用户时这些标记必须消失，否则气泡里就是一堆 DSL。
    assert_eq!(strip_tool_calls(text), "");
    assert!(looks_like_tool_call(text));
    assert!(!looks_like_tool_call("这台机器磁盘用了 67%。"));
}

/// `cd ... && cp 备份 && sed -i 目标`：要跟踪 `cd`、跳过备份副本，只留真实目标。
#[test]
fn shell_write_targets_follow_cd_and_skip_backup_copies() {
    let targets = shell_write_targets(
        "cd /opt/bls-ops/dist && cp -a index.html index.html.bak-1795145023 && \
         sed -i 's|<div id=\"root\">|<div id=\"root\"><p style=\"padding:12px\">hi</p>|' index.html",
        "/root",
    );
    assert_eq!(targets, vec!["/opt/bls-ops/dist/index.html"]);
}

/// 显式 `cd` 之后的相对路径，按 `cd` 的目标解析。
#[test]
fn shell_write_targets_resolve_relative_after_cd() {
    let targets = shell_write_targets("cd /srv/app && sed -i 's|a|b|' ./conf/app.conf", "/root");
    assert_eq!(targets, vec!["/srv/app/conf/app.conf"]);
}

/// 命令先 `cp` 备份、后面是脚本时，从 `cp` 的**源文件**拿到真实目标。
#[test]
fn shell_write_targets_uses_cp_backup_source() {
    let targets = shell_write_targets(
        "cd /opt/app && cp -a site.conf site.conf.bak-1 && ./patch.sh",
        "/root",
    );
    assert_eq!(targets, vec!["/opt/app/site.conf"]);
}

#[test]
fn read_commands_run_without_confirmation() {
    for command in [
        "uname -a; df -h; docker ps",
        "ls -la /var/www",
        "cat /etc/nginx/nginx.conf",
        "ps aux | grep nginx",
        "ss -ltnp",
        "systemctl status nginx.service",
        "git status",
        "curl -sS -o /dev/null -w '%{http_code}' http://127.0.0.1/",
        "test -e /var/www/app/index.html && echo yes",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "应当是只读：{command}"
        );
    }
}

/// `cd` 只切工作目录，不该把只读查询拖进写入分支。
#[test]
fn cd_prefix_is_not_a_write() {
    for command in [
        "cd /opt/app && docker ps",
        "cd /var/log && tail -n 50 syslog",
        "cd /root; ps aux",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "应当是只读：{command}"
        );
    }
}

#[test]
fn write_commands_require_a_confirmation() {
    for command in [
        "rm -f /tmp/a.txt",
        "mv /var/www/a /var/www/b",
        "cp -a /a /b",
        "echo hi > /tmp/x",
        "docker compose up -d",
        "docker compose restart",
        "nginx -s reload",
        "systemctl restart nginx.service",
        "sed -i 's/a/b/' /var/www/app/index.html",
        "find /tmp -name '*.log' -delete",
        "git pull",
        "./deploy.sh --prod",
    ] {
        assert!(
            classify_shell(command).needs_approval(),
            "应当需要确认：{command}"
        );
    }
}

#[test]
fn dangerous_commands_are_flagged() {
    for command in [
        "rm -rf /",
        "mkfs.ext4 /dev/sdb1",
        "iptables -F",
        "shutdown -h now",
        "cp /tmp/passwd /etc/passwd",
        "dd if=/dev/zero of=/dev/sda",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Danger,
            "应当判定为危险：{command}"
        );
    }
}

#[test]
fn reading_secrets_from_shell_requires_confirmation() {
    for command in [
        "cat /etc/shadow",
        "cat /root/.ssh/id_rsa",
        "cat /srv/app/.env",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Write,
            "读敏感文件也要确认：{command}"
        );
    }
    // 服务账号密码只是字符串参数，不涉及敏感文件。
    assert_eq!(classify_shell("grep user /var/log/app.log"), ToolRisk::Read);
}

#[test]
fn interpreter_escapes_are_never_treated_as_read() {
    // 首词都是只读命令，但能在内部执行任意命令。
    for command in [
        "awk 'BEGIN{system(\"rm -rf /tmp/x\")}'",
        "ls $(rm -rf /tmp/x)",
        "find . -name '*.log' -exec rm {} \\;",
        "grep root /etc/passwd | sh",
        "eval 'systemctl stop nginx'",
    ] {
        assert!(
            classify_shell(command) != ToolRisk::Read,
            "这条命令不能自动执行：{command}"
        );
    }
    /*
     * 命令替换**逐层检查真正执行的命令**（用户裁决 2026-11-25）：
     * 里面是纯只读就放行 —— `` cat `id` `` 只打印 `id` 的输出，什么都没改；
     * 以前一律按"执行了任意命令"拦下，等于让用户为一次彻底只读的查询点确认。
     */
    for command in ["cat `id`", "echo \"$(sha256sum /x)\"", "cat <(docker ps)"] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "纯只读的替换不该被拦：{command}"
        );
    }
    // 正常的只读查询不受影响。
    assert_eq!(
        classify_shell("awk '{print $1}' /var/log/app.log"),
        ToolRisk::Read
    );
    assert_eq!(
        classify_shell("find /var/www -name '*.log'"),
        ToolRisk::Read
    );
}

#[test]
fn http_clients_and_databases_are_judged_by_arguments() {
    // 只读用法：GET / HEAD，输出到终端或黑洞。
    for command in [
        "curl https://example.com/health",
        "curl -sS -X GET http://127.0.0.1:8080/api",
        "curl -sS -o /dev/null -w '%{http_code}' http://127.0.0.1/",
        "curl -I https://example.com",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "应当是只读：{command}"
        );
    }
    // 写用法：改方法、带请求体、上传、写文件。
    for command in [
        "curl -X POST http://127.0.0.1:8080/api -d '{\"a\":1}'",
        "curl --request PUT https://example.com/item/1",
        "curl -F file=@/tmp/a.png https://example.com/upload",
        "curl -o /tmp/out.html https://example.com",
        "curl --data-raw 'x=1' https://example.com",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Write,
            "写请求必须确认：{command}"
        );
    }

    // redis：只读子命令白名单，其余（含交互式）都要确认。
    for command in [
        "redis-cli ping",
        "redis-cli -n 0 get foo",
        "redis-cli info memory",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "应当是只读：{command}"
        );
    }
    for command in [
        "redis-cli FLUSHALL",
        "redis-cli -n 0 set foo bar",
        "redis-cli del foo",
        "redis-cli config set maxmemory 0",
        "redis-cli",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Write,
            "写命令必须确认：{command}"
        );
    }

    // SQL：查询只读，写语句要确认。
    assert_eq!(classify_shell("mysql -e 'select 1'"), ToolRisk::Read);
    assert_eq!(
        classify_shell("mysql -e 'delete from orders where id=1'"),
        ToolRisk::Write
    );
    assert_eq!(classify_shell("psql -c 'select now()'"), ToolRisk::Read);
    assert_eq!(classify_shell("psql -c 'drop table t'"), ToolRisk::Write);
}

#[test]
fn crlf_is_normalized_before_execution() {
    let planned = plan_tool(
        "run_shell",
        &json!({ "command": "uname -a\r\ndf -h\r\n" }),
        "/root",
        1,
    )
    .unwrap();
    assert!(!planned.command.contains('\r'), "{}", planned.command);
    assert!(planned.command.contains("uname -a\ndf -h"));
}

#[test]
fn output_redirection_to_dev_null_is_not_a_write() {
    assert_eq!(
        classify_shell("ls -la /var/www 2>/dev/null"),
        ToolRisk::Read
    );
    assert_eq!(classify_shell("my-script 2>&1"), ToolRisk::Write);
}

/// 只"看"的命令不进文件变更：`nl` / `sed -n` / `curl -D -` 都是排查配置的常规手法。
#[test]
fn read_only_inspection_does_not_leave_a_change_record() {
    for command in [
        "echo '=== 5. 宿主配置 ==='; nl -ba /etc/nginx/conf.d/ehs-web.conf | sed -n '30,80p'; ls -l /etc/nginx/conf.d/*.bls-bak* 2>/dev/null",
        "curl -s -o /dev/null -D - -m 10 https://glsz.sz369zhan.com/ehs-api/ 2>&1 | head -n 12",
        "F=/etc/nginx/conf.d/ehs-web.conf; echo \"$(stat -c '%s' \"$F\")\"; nl -ba $F | sed -n '1,30p'",
    ] {
        assert!(!shell_may_write(command), "不该记变更：{command}");
    }
    for command in [
        "sed -i 's/a/b/' /etc/nginx/nginx.conf",
        "cat > /etc/nginx/conf.d/x.conf <<'EOF'",
        "rm -f /tmp/x",
    ] {
        assert!(shell_may_write(command), "应当记变更：{command}");
    }
}

#[test]
fn inspection_commands_with_plain_redirects_stay_read() {
    // `nl` 之前不在只读名单里，整条命令被当成写操作。
    assert_eq!(
        classify_shell("nl -ba /etc/nginx/conf.d/ehs-web.conf | sed -n '30,80p'"),
        ToolRisk::Read
    );
    // `curl -D -` 是把响应头打到 stdout，没有写文件。
    assert_eq!(
        classify_shell("curl -s -o /dev/null -D - -m 10 https://example.com/ 2>&1 | head -n 12"),
        ToolRisk::Read
    );
}

#[test]
fn pipes_and_fd_redirects_do_not_turn_reads_into_writes() {
    // 截图里的组合：`ls` / `docker ps` / `ss` 拼在一起，带管道和 `2>&1`。
    for command in [
        "ls -la /var/log/nginx | head -20",
        "docker ps 2>&1",
        "docker ps 2>&1 | grep nginx",
        "docker ps --format '{{.Names}}\t{{.Ports}}' 2>&1 | sort",
        "ss -tlnp 2>&1 | head -5",
        "systemctl status nginx --no-pager 2>&1 | head -5",
        // 管道符 / 重定向符出现在引号里是普通字符。
        "grep \"error|warn\" /var/log/nginx/error.log",
        "printf '%s\\n' \"a > b\"",
        // `&&` 串联的只读命令。
        "ls /var/www && docker ps 2>&1 && ss -ltnp",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "应当是只读：{command}"
        );
    }
}

#[test]
fn docker_exec_is_judged_by_the_command_it_runs() {
    /*
     * 用户的原始反馈：这条只是把容器里的 nginx 配置 grep 出来看，却被标成
     * 「危险 · 修改系统配置（/etc 下的文件）」，每次都要点「允许本次」。
     * `docker exec` 本身不改任何东西，改不改看容器里跑的那条命令。
     */
    assert_eq!(
        classify_shell(
            "docker exec bls-edge-nginx sh -c 'grep -rhE \"server_name|listen|proxy_pass|root\" /etc/nginx/conf.d /etc/nginx/nginx.conf 2>/dev/null' | head -n 80"
        ),
        ToolRisk::Read
    );

    for command in [
        "docker exec web cat /etc/nginx/nginx.conf",
        "docker exec -i web ls -la /var/www",
        "docker exec -u root web tail -n 20 /var/log/nginx/error.log",
        "docker exec web sh -c 'ps aux | head -5'",
        "docker exec --env FOO=1 web grep -c error /var/log/app.log",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "容器里的只读命令：{command}"
        );
    }

    // 容器里真的在改东西：照样按写的档位算（写 /etc 仍是危险）。
    // `/etc` 不再一律升级危险：明确的应用配置修改按写入处理，仍要确认。
    assert_eq!(
        classify_shell("docker exec web sh -c 'sed -i s/a/b/ /etc/nginx/nginx.conf'"),
        ToolRisk::Write
    );
    assert_eq!(
        classify_shell("docker exec web rm -rf /var/www/cache"),
        ToolRisk::Write
    );
    // 只给了 shell（没给命令）：等于"不知道要做什么"，必须确认。
    assert_eq!(classify_shell("docker exec -it web bash"), ToolRisk::Write);
    assert_eq!(
        classify_shell("docker exec -it web sh -c 'rm -rf /data'"),
        ToolRisk::Write
    );
}

#[test]
fn a_stray_quote_before_the_verb_does_not_promote_a_read() {
    /*
     * `sh -c '…'` 里再嵌一层 `sed 's/…/'`：单引号提前闭合，切段后段首残留一个
     * 引号（`'grep`）。以前只读白名单按字面比较，`'grep` 匹配不上就成了"不认识的
     * 写操作"，再叠 /etc 规则直接升到危险档 —— 用户看到的就是「什么都标红」。
     */
    assert_eq!(
        classify_shell(
            "docker exec bls-edge-nginx sh -c 'grep -rHE \"server_name|listen|proxy_pass|root\" /etc/nginx/nginx.conf 2>/dev/null 2>&1 | sed 's/[:space:]//' | head -n 80'"
        ),
        ToolRisk::Read
    );
    // 段首带引号的动词按原动词判。
    assert_eq!(
        classify_shell("'grep -n foo /etc/nginx/nginx.conf'"),
        ToolRisk::Read
    );
    // 段首带引号的 sudo 仍然是提权。
    assert_eq!(classify_shell("'sudo rm -rf /var/www'"), ToolRisk::Danger);
}

#[test]
fn compose_options_do_not_hide_a_writing_subcommand() {
    /*
     * `docker compose -f x.yml up -d` 是最常见的写法，但固定串匹配会被中间的
     * `-f …` 绕过去，整条落进只读白名单 —— 这是漏判，比误报危险。
     */
    for command in [
        "docker compose -f docker-compose.yml up -d",
        "docker compose --project-name bls -f x.yml restart",
        "docker compose -p bls stop",
    ] {
        assert!(
            classify_shell(command).needs_approval(),
            "带选项的写子命令仍要确认：{command}"
        );
    }
    for command in [
        "docker compose ps",
        "docker compose -f x.yml logs --tail 50",
        "docker compose config",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "只读子命令：{command}"
        );
    }
}

#[test]
fn unclear_punctuation_does_not_claim_etc_is_written() {
    // 拆不开的命令仍要确认，但不能给出与事实相反的"修改系统配置"。
    let impact = describe_impact(
        "docker exec web sh -c 'grep a /etc/nginx/x 2>&1 | sed 's/a/b/'",
        ToolRisk::Write,
    );
    let impact = impact.unwrap_or_default();
    assert!(!impact.contains("修改系统配置"), "{impact}");
}

#[test]
fn shell_loops_are_judged_by_the_commands_inside() {
    /*
     * 用户的原始反馈：这条只是挨个域名 curl 一下看状态码，却被标成
     * 「执行 for · 影响未知」，还得手点「允许本次」。
     */
    assert_eq!(
        classify_shell(
            "for h in ops.xlcig.cn admin.xlcig.cn api.xlcig.cn; do printf \"%-18s \" \"$h\"; curl -sk -o /dev/null -w \"code=%{http_code} size=%{size_download}\\n\" --max-time 5 -H \"Host: $h\" https://127.0.0.1:8080; curl -s -o /dev/null -w \"code=%{http_code} size=%{size_download}\\n\" --max-time 5 -H \"Host: ops.xlcig.cn\" http://127.0.0.1:8088/; done"
        ),
        ToolRisk::Read
    );

    for command in [
        "for f in /var/log/nginx/*.log; do echo $f; done",
        "if [ -f /etc/nginx/nginx.conf ]; then echo ok; fi",
        "while read line; do echo \"$line\"; done < /tmp/list.txt",
        "! grep -q error /var/log/app.log",
        "{ uptime; df -h; }",
    ] {
        assert_eq!(
            classify_shell(command),
            ToolRisk::Read,
            "循环 / 条件 / 分组里的只读命令：{command}"
        );
    }

    // 循环体里真的有写：照样按写算（路径在循环头里，所以是"写"而不是"危险"，
    // 一样需要确认）。
    assert_eq!(
        classify_shell("for f in /var/www/*.log; do rm -f $f; done"),
        ToolRisk::Write
    );
    assert_eq!(
        classify_shell("for f in /etc/nginx/conf.d/*.conf; do sed -i s/a/b/ $f; done"),
        ToolRisk::Write
    );
    // 明确的 Nginx 配置修改按写入处理；只有 SSH / 防火墙等关键配置才危险。
    assert_eq!(
        classify_shell("sed -i s/a/b/ /etc/nginx/nginx.conf"),
        ToolRisk::Write
    );
    assert_eq!(
        classify_shell("sed -i s/a/b/ /etc/ssh/sshd_config"),
        ToolRisk::Danger
    );
    // 循环头里藏命令替换：不能因为"只是 for 头"就放过去。
    assert_eq!(
        classify_shell("for x in $(rm -rf /tmp/x); do echo $x; done"),
        ToolRisk::Write
    );
    // 输出重定向仍然算写。
    assert_eq!(
        classify_shell("for f in *.log; do echo $f >> /tmp/all.log; done"),
        ToolRisk::Write
    );
}

#[test]
fn impact_only_mentions_etc_when_it_is_really_written() {
    // 只读：连确认都不需要，更没有"修改系统配置"。
    assert!(describe_impact("grep -rn foo /etc/nginx/nginx.conf", ToolRisk::Read).is_none());
    // 读 /etc、写 /tmp：提到 /etc 只是参数，不能说成"修改系统配置"。
    let impact = describe_impact(
        "cp /etc/nginx/nginx.conf /tmp/nginx.conf.bak",
        ToolRisk::Write,
    )
    .expect("写文件要给影响说明");
    assert!(!impact.contains("/etc"), "{impact}");
    // 真的写 /etc：说清楚。
    let impact = describe_impact("sed -i 's/a/b/' /etc/nginx/nginx.conf", ToolRisk::Danger)
        .expect("危险操作要给影响说明");
    assert!(impact.contains("/etc"), "{impact}");
    let impact = describe_impact("echo 'x' > /etc/profile.d/x.sh", ToolRisk::Danger)
        .expect("危险操作要给影响说明");
    assert!(impact.contains("/etc"), "{impact}");
}

#[test]
fn real_redirections_and_unbalanced_quotes_need_approval() {
    for command in [
        "ls -la /var/www > /tmp/list.txt",
        "echo hi >> /var/log/app.log",
        "nginx -T 2> /tmp/nginx.err",
        "cmd &> /tmp/out.log",
        "printf x >| /tmp/forced.log",
    ] {
        assert!(
            classify_shell(command).needs_approval(),
            "写真实文件必须确认：{command}"
        );
    }
    // 引号没闭合 = 解析不确定：宁可多问一次，也不能放行。
    assert!(classify_shell("grep 'error /var/log/app.log").needs_approval());
}

/// 英文界面下，确认卡上的摘要 / 影响必须是英文：这些字符串由后端
/// 直接序列化给界面，前端 `t()` 查不到就会原样显示中文。
#[test]
fn english_locale_plans_have_english_summary_and_impact() {
    let planned = plan_tool_for_locale(
        "run_shell",
        &json!({ "command": "systemctl restart nginx" }),
        "/root",
        1,
        &BackupPolicy::default(),
        Lang::En,
    )
    .expect("plan");
    let summary = planned.summary.expect("summary");
    assert_eq!(summary, "Restart service nginx");
    assert!(!has_chinese(&summary));

    let impact = describe_impact_lang(
        "unzip -o dist.zip -d /var/www && systemctl restart nginx",
        ToolRisk::Write,
        Lang::En,
    )
    .expect("impact");
    assert!(impact.to_ascii_lowercase().contains("extract"));
    assert!(!has_chinese(&impact));

    let write = plan_tool_for_locale(
        "write_file",
        &json!({ "path": "/etc/nginx/conf.d/site.conf", "content": "x" }),
        "/root",
        1,
        &BackupPolicy::default(),
        Lang::En,
    )
    .expect("write plan");
    assert!(!has_chinese(&write.summary.unwrap_or_default()));
    assert!(!has_chinese(&write.impact.unwrap_or_default()));
    assert!(!has_chinese(&write.display));
}

/// 英文界面的工具清单不能夹中文描述：模型会顺着描述的语言写计划与解释。
#[test]
fn english_tool_schemas_are_fully_english() {
    let schemas = super::tools::tool_schemas_lang(true, Lang::En);
    let text = schemas.to_string();
    assert!(!has_chinese(&text), "{text}");
    assert!(text.contains("Submit or update this turn's execution plan"));
    let zh = super::tools::tool_schemas_lang(true, Lang::Zh).to_string();
    assert!(has_chinese(&zh));
}

#[test]
fn explicit_service_inventory_routes_to_the_matching_discovery() {
    use super::runner::inventory::requested;
    assert_eq!(requested("查看所有Nginx服务"), ["nginx"]);
    assert_eq!(requested("看看 Docker 服务"), ["docker"]);
    assert_eq!(requested("列出所有 Docker 容器"), ["docker"]);
    assert_eq!(requested("List all Kubernetes pods"), ["k8s"]);
    assert_eq!(requested("先检查服务器上所有 Docker 服务和 systemd 服务的运行情况，然后重点排查有没有 5xx 错误日志或重启过的容器，把排查发现的问题和对应配置文件路径整理出来。"), ["docker","systemd"]);
    assert_eq!(
        requested("List Docker and systemd services, then check logs"),
        ["docker", "systemd"]
    );
    for detail in [
        "查看 Nginx 配置",
        "查看所有 Nginx 日志",
        "Nginx 配置怎么写？",
        "检查服务器磁盘",
        "不要列出服务",
    ] {
        assert!(requested(detail).is_empty(), "{detail}");
    }
}

#[test]
fn service_tools_bind_to_plan_steps_only_in_plan_mode() {
    for required in [true, false] {
        let schemas = super::tools::tool_schemas_lang(required, Lang::En);
        for name in ["discover_services", "show_service_list"] {
            let tool = schemas
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| {
                    tool.pointer("/function/name")
                        .and_then(serde_json::Value::as_str)
                        == Some(name)
                })
                .unwrap();
            let fields = tool
                .pointer("/function/parameters/required")
                .and_then(serde_json::Value::as_array)
                .unwrap();
            assert_eq!(
                fields.iter().any(|field| field.as_str() == Some("step")),
                required
            );
        }
    }
}

#[test]
fn approval_exposes_readable_command_summary_and_impact() {
    let planned = plan_tool(
        "run_shell",
        &json!({ "command": "systemctl restart nginx" }),
        "/root",
        1,
    )
    .unwrap();
    // 首屏给的是模型写的那条，不是带 cd 包装 / 退出码回传的脚本。
    assert_eq!(planned.display, "systemctl restart nginx");
    assert!(planned.command.contains("__bls_rc"));
    let summary = planned.summary.clone().unwrap_or_default();
    assert!(summary.contains("nginx"), "摘要要指出动了谁：{summary}");
    // 影响说明只讲后果，不复制命令。
    let impact = planned.impact.clone().unwrap_or_default();
    assert!(
        !impact.contains("systemctl restart nginx"),
        "影响不要复制命令：{impact}"
    );
}

#[test]
fn nginx_reload_has_a_concrete_impact() {
    let planned = plan_tool(
        "run_shell",
        &json!({ "command": "nginx -t && nginx -s reload" }),
        "/root",
        1,
    )
    .unwrap();
    // 校验 + 重载是写操作（会重载服务），但影响说得清，不能落到"未知"。
    assert!(planned.call.risk.needs_approval());
    let impact = planned.impact.clone().unwrap_or_default();
    assert!(impact.contains("Nginx"), "{impact}");
    assert!(!impact.contains("未知"), "{impact}");
    assert_eq!(planned.summary.clone().unwrap_or_default(), "重载 Nginx");
}

#[test]
fn writes_argue_their_own_summary_from_the_target_file() {
    let planned = plan_tool(
        "write_file",
        &json!({ "path": "/etc/nginx/conf.d/ops-access-log.conf", "content": "log_format" }),
        "/root",
        1,
    )
    .unwrap();
    let summary = planned.summary.clone().unwrap_or_default();
    assert!(summary.contains("Nginx"), "按文件用途说人话：{summary}");
    assert_eq!(
        planned.display,
        "写入 /etc/nginx/conf.d/ops-access-log.conf"
    );
    assert!(planned.backup_path.is_some());
    assert!(planned.rollback.is_some());
}

#[test]
fn sudo_is_detected_everywhere() {
    assert!(has_sudo("sudo ls /root"));
    assert!(has_sudo("ls /root; sudo cat /etc/shadow"));
    assert!(!has_sudo("ls /root"));
    // 参数里出现 sudo 这个词不算（避免误报）。
    assert!(!has_sudo("grep sudo /var/log/auth.log"));
}

#[test]
fn secrets_are_masked_per_line() {
    let raw = [
        "DB_PASSWORD=hunter2 host=10.0.0.1",
        "{\"api_key\": \"sk-live-123\", \"name\": \"demo\"}",
        "Authorization: Bearer abc.def.ghi",
        "mysql --password swordfish -h db",
        "keyboard: wired",
        "tokenizer=bert",
    ]
    .join("\n");
    let clean = redact(&raw);
    assert!(!clean.contains("hunter2"), "{clean}");
    assert!(clean.contains("host=10.0.0.1"), "{clean}");
    assert!(!clean.contains("sk-live-123"), "{clean}");
    assert!(!clean.contains("abc.def.ghi"), "{clean}");
    assert!(!clean.contains("swordfish"), "{clean}");
    // 不含赋值 / 不是敏感键的词不能被误伤。
    assert!(clean.contains("keyboard: wired"), "{clean}");
    assert!(
        clean.contains("tokenizer=bert") || clean.contains("tokenizer=***"),
        "{clean}"
    );
}

#[test]
fn tail_truncation_keeps_the_end_and_respects_utf8() {
    let text = "前".repeat(40_000);
    let (cut, truncated) = tail_truncate(&text, MODEL_OUTPUT_LIMIT);
    assert!(truncated);
    assert!(cut.len() <= MODEL_OUTPUT_LIMIT + 64);
    assert!(cut.starts_with("…（前 "));
    assert!(cut.ends_with('前'));
    let (short, unchanged) = tail_truncate("ok", 10);
    assert_eq!(short, "ok");
    assert!(!unchanged);
}

#[test]
fn parses_every_tool_block_in_one_reply() {
    let reply = r#"先看一下机器。
<tool name="run_shell">{"command":"uname -a"}</tool>
<tool name="write_file">{"path":"/var/www/app/index.html","content":"<h1>{\"a\":1}</h1>"}</tool>
"#;
    let calls = parse_tool_calls(reply);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].name, "run_shell");
    assert_eq!(calls[0].body, r#"{"command":"uname -a"}"#);
    assert!(calls[1].body.contains("<h1>"));
    let body = strip_tool_calls(reply);
    assert_eq!(body, "先看一下机器。");
}

#[test]
fn unclosed_tool_block_does_not_echo_arguments_to_the_user() {
    let reply = "看目录\n<tool name=\"list_dir\">{\"path\":\"/var/www\"}";
    assert_eq!(strip_tool_calls(reply), "看目录");
    assert_eq!(parse_tool_calls(reply).len(), 1);
}

#[test]
fn backup_path_follows_the_shared_naming_rule() {
    let backup = plan_write_backup("/var/www/app/index.html", 20260102030405);
    assert_eq!(
        backup.path,
        "/var/www/app/index.html.bls-bak.20260102030405"
    );
    assert_eq!(
        backup.command,
        "cp -a '/var/www/app/index.html' '/var/www/app/index.html.bls-bak.20260102030405' \
         && test -s '/var/www/app/index.html.bls-bak.20260102030405' \
         && cmp -s '/var/www/app/index.html' '/var/www/app/index.html.bls-bak.20260102030405'"
    );
    assert_eq!(
        backup.rollback,
        "cp -a '/var/www/app/index.html.bls-bak.20260102030405' '/var/www/app/index.html'"
    );
}

#[test]
fn run_shell_is_wrapped_with_cwd_and_pwd_marker() {
    let planned = plan_tool("run_shell", &json!({ "command": "ls -la" }), "/var/www", 1).unwrap();
    assert!(
        planned.command.contains("cd '/var/www'"),
        "{}",
        planned.command
    );
    assert!(planned.command.contains(PWD_MARKER), "{}", planned.command);
    assert!(
        planned.command.contains("\nls -la\n"),
        "{}",
        planned.command
    );
    assert_eq!(planned.call.risk, ToolRisk::Read);
}

#[test]
fn write_file_backs_up_before_writing() {
    let planned = plan_tool(
        "write_file",
        &json!({ "path": "/var/www/app/index.html", "content": "<h1>hi</h1>\n" }),
        "/root",
        42,
    )
    .unwrap();
    assert_eq!(planned.call.risk, ToolRisk::Write);
    assert!(
        planned.command.contains("bls-bak.42"),
        "{}",
        planned.command
    );
    assert!(
        planned.command.contains(BACKUP_MARKER),
        "{}",
        planned.command
    );
    assert!(planned.command.contains("base64 -d"), "{}", planned.command);
    // 备份失败时必须在写之前退出。
    let exit = planned.command.find("exit 97").unwrap();
    let write = planned.command.find("base64 -d").unwrap();
    assert!(exit < write, "备份失败要中止写入：{}", planned.command);
    assert_eq!(
        planned.backup_path.as_deref(),
        Some("/var/www/app/index.html.bls-bak.42")
    );
    assert!(planned.rollback.unwrap().starts_with("cp -a "));
}

#[test]
fn writing_into_etc_is_dangerous() {
    let planned = plan_tool(
        "write_file",
        &json!({ "path": "/etc/nginx/conf.d/site.conf", "content": "x" }),
        "/root",
        1,
    )
    .unwrap();
    assert_eq!(planned.call.risk, ToolRisk::Danger);
    assert!(planned.impact.unwrap().contains("系统目录"));
}

#[test]
fn reading_a_private_key_requires_confirmation() {
    let planned = plan_tool(
        "read_file",
        &json!({ "path": "/root/.ssh/id_rsa" }),
        "/root",
        1,
    )
    .unwrap();
    assert_eq!(planned.call.risk, ToolRisk::Write);
}

#[test]
fn relative_paths_are_rejected() {
    assert!(absolute_path("var/www", "path").is_err());
    assert!(absolute_path("/var/../etc/passwd", "path").is_err());
    assert!(absolute_path("/var/www/app", "path").is_ok());
    let error = plan_tool("list_dir", &json!({ "path": "var/www" }), "/", 1).unwrap_err();
    assert!(error.contains("绝对路径"), "{error}");
}

#[test]
fn read_file_uses_a_bounded_line_range() {
    let planned = plan_tool(
        "read_file",
        &json!({ "path": "/etc/hosts", "offset": 5, "limit": 20 }),
        "/",
        1,
    )
    .unwrap();
    assert!(
        planned.command.contains("NR>=5 && NR<=24"),
        "{}",
        planned.command
    );
    assert_eq!(planned.path.as_deref(), Some("/etc/hosts"));
}

#[test]
fn markers_are_parsed_out_of_the_output() {
    let stdout = format!("total 0\r\ndrwxr-xr-x\r\n\n{PWD_MARKER}/var/www/app\n");
    let marked = strip_markers(&stdout);
    assert_eq!(marked.stdout, "total 0\r\ndrwxr-xr-x\r");
    assert_eq!(marked.cwd.as_deref(), Some("/var/www/app"));

    let written = strip_markers(&format!("{BACKUP_MARKER}/a.bls-bak.1\n__BLS_WROTE__/a\n"));
    assert_eq!(written.backup.as_deref(), Some("/a.bls-bak.1"));
    assert!(written.wrote);
}

#[test]
fn changed_directory_is_reported_back() {
    let stdout = format!("{PWD_MARKER}/srv/app\n");
    let marked = strip_markers(&stdout);
    assert_eq!(marked.cwd.as_deref(), Some("/srv/app"));
    assert!(marked.stdout.is_empty());
}

/*
 * 上下文按 token 预算裁剪：**工具调用与结果必须成对保留**。
 *
 * 只留一半（assistant 的 tool_calls 或 role: tool）会让下一轮请求直接 400，
 * 而这类错误在界面上只表现为"模型突然失败"，极难定位。
 */

include!("tests/context.rs");
/* 多轮循环本身：用假 IO 驱动，不碰真 SSH / 真模型。
 *
 * 这里验证的是"循环行为"——拒绝后绝不执行、确认前服务器无变化、取消停在当前
 * 命令、轮数上限、sudo 默认禁用。它们只靠编译是看不出来的。
 */

#[cfg(test)]
mod loop_tests;

include!("tests/plans.rs");
