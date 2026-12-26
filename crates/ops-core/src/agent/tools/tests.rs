#[cfg(test)]
mod archive_identity_tests {
    use super::*;
    use serde_json::json;

    fn planned(command: &str) -> PlannedTool {
        plan_tool("run_shell", &json!({ "command": command }), "/srv/app", 1)
            .expect("plan shell command")
    }

    fn signature(command: &str) -> String {
        parse_archive_operation(command, "/srv/app")
            .expect("parse archive")
            .signature()
    }

    #[test]
    fn equivalent_path_and_cd_forms_share_one_identity() {
        let absolute = signature("unzip -o /srv/app/dist.zip -d /srv/app/staging");
        let relative = signature("unzip -o dist.zip -d staging");
        let via_cd = signature("cd /srv/app && unzip -o ./dist.zip -d ./staging");
        assert_eq!(absolute, relative);
        assert_eq!(absolute, via_cd);

        let tar = signature("tar -xzf dist.zip -C staging");
        assert!(tar.contains("/srv/app/dist.zip"));
        assert!(tar.contains("/srv/app/staging"));
    }

    #[test]
    fn overwrite_policy_and_target_change_create_a_new_identity() {
        let overwrite = signature("unzip -o dist.zip -d staging");
        let no_overwrite = signature("unzip -n dist.zip -d staging");
        let interactive = signature("unzip dist.zip -d staging");
        let other_target = signature("unzip -o dist.zip -d /srv/app/online");
        assert_ne!(overwrite, no_overwrite);
        assert_ne!(overwrite, interactive);
        assert_ne!(overwrite, other_target);
    }

    #[test]
    fn listing_is_read_only_and_not_confused_with_extraction() {
        assert!(archive_list_only("unzip -l dist.zip"));
        assert!(archive_list_only("tar -tf dist.zip"));
        assert!(archive_list_only("tar -tzf dist.zip"));
        assert!(!archive_list_only("unzip -o dist.zip -d staging"));
        assert_eq!(classify_shell("unzip -l dist.zip"), ToolRisk::Read);
        assert_eq!(classify_shell("tar -tf dist.zip"), ToolRisk::Read);
        assert_eq!(
            classify_shell("unzip -o dist.zip -d staging"),
            ToolRisk::Write
        );
        assert!(!signature("unzip -l dist.zip").contains("extract"));
    }

    #[test]
    fn uncertain_commands_are_not_treated_as_equivalent() {
        assert!(parse_archive_operation("unzip $ARCHIVE -d staging", "/srv/app").is_none());
        assert!(parse_archive_operation("unzip dist.zip | tee log", "/srv/app").is_none());
        assert!(parse_archive_operation("unzip dist.zip && rm -rf build", "/srv/app").is_none());
        // 引号里的变量同样无法确定归档身份：保守按写处理，不算是只读清单。
        assert!(parse_archive_operation("unzip -p \"$ARCHIVE\" index.html", "/srv/app").is_none());
        assert_eq!(
            classify_shell("unzip -p \"$ARCHIVE\" index.html"),
            ToolRisk::Write
        );
        // `~` 展开由 shell 决定，不当成绝对路径。
        assert!(parse_archive_operation("unzip -l ~/dist.zip", "/root").is_none());
    }

    #[test]
    fn zipinfo_and_unzip_z_are_read_only_listing() {
        assert!(archive_list_only("zipinfo -1 /srv/app/dist.zip"));
        assert!(archive_list_only("zipinfo -h /srv/app/dist.zip"));
        assert!(archive_list_only("unzip -Z1 /srv/app/dist.zip"));
        assert_eq!(
            classify_shell("zipinfo -1 /srv/app/dist.zip"),
            ToolRisk::Read
        );
        assert_eq!(
            classify_shell("unzip -Z -1 /srv/app/dist.zip"),
            ToolRisk::Read
        );
        // 认不出的选项不当作只读：交给未知 / 确认，不盲目放行。
        assert!(parse_archive_operation("zipinfo -w /srv/app/dist.zip", "/srv/app").is_none());
    }

    #[test]
    fn read_only_pipelines_keep_the_archive_identity() {
        let piped = signature("cd /tmp && unzip -l dist.zip | head");
        let plain = signature("unzip -l /tmp/dist.zip");
        assert_eq!(piped, plain);

        // 归档只读命令与常见只读过滤器组合：整条仍是只读。
        for command in [
            "cd /tmp && unzip -l dist.zip | head",
            "unzip -p /tmp/dist.zip index.html | grep -n root",
            "tar -tzf /tmp/dist.zip | sort | uniq | wc -l",
            "LC_ALL=C sort /tmp/list.txt",
            "unzip -l /tmp/dist.zip | sha256sum",
        ] {
            assert_eq!(classify_shell(command), ToolRisk::Read, "{command}");
        }
    }

    #[test]
    fn archive_content_written_to_a_file_is_not_read_only() {
        // `unzip -p` 本身只读，但重定向让它真的落盘了 —— 必须按写处理。
        let command = "unzip -p /tmp/dist.zip index.html > /srv/index.html";
        assert!(!archive_list_only(command));
        assert_eq!(classify_shell(command), ToolRisk::Write);
        assert!(parse_archive_operation(command, "/tmp").is_none());

        // 只读清单 + 写操作 / 无法确定作用的段：不做等价推断。
        assert!(
            parse_archive_operation("unzip -l /tmp/dist.zip > /srv/list.txt", "/tmp").is_none()
        );
        assert!(parse_archive_operation("unzip -l /tmp/dist.zip | xargs rm", "/tmp").is_none());
    }

    #[test]
    fn env_prefix_does_not_hide_the_archive_command() {
        let op = parse_archive_operation("LC_ALL=C unzip -l /tmp/dist.zip", "/tmp")
            .expect("env prefix should not hide unzip");
        assert!(op.listing);
        assert_eq!(op.kind, ArchiveKind::List);
        assert_eq!(
            classify_shell("LC_ALL=C unzip -l /tmp/dist.zip"),
            ToolRisk::Read
        );
    }

    #[test]
    fn full_permissions_skip_routine_writes_but_not_severe_ones() {
        let unzip = planned("unzip -oq dist.zip -d /srv/app/staging");
        assert!(requires_confirmation(&unzip, false));
        assert!(!requires_confirmation(&unzip, true));

        let severe = planned("rm -rf /etc");
        assert!(requires_confirmation(&severe, false));
        assert!(requires_confirmation(&severe, true));
        assert!(severe_operation_reason(&severe).is_some());

        let ssh = planned("systemctl restart ssh");
        assert!(requires_confirmation(&ssh, true));
        assert!(severe_operation_reason(&ssh).is_some());
    }

    #[test]
    fn full_permissions_treat_document_names_as_paths() {
        let file = plan_tool(
            "write_file",
            &json!({"path":"/srv/docs/iptables.md","content":"sample"}),
            "/srv/docs",
            1,
        )
        .unwrap();
        assert!(!requires_confirmation(&file, true));
        assert!(requires_confirmation(&file, false));
        assert!(file.backup_path.is_some());
        assert!(requires_confirmation(&planned("iptables -F"), true));
    }

    #[test]
    fn write_file_to_ssh_config_stays_severe_under_full_permissions() {
        let planned = plan_tool(
            "write_file",
            &json!({"path":"/etc/ssh/sshd_config","content":"PermitRootLogin no\n"}),
            "/srv/app",
            1,
        )
        .expect("plan write");
        assert!(requires_confirmation(&planned, true));
        assert!(severe_operation_reason(&planned).is_some());
    }
}

#[cfg(test)]
mod builtin_filter_tests {
    use super::*;
    use serde_json::Value;

    fn names(value: &Value) -> Vec<String> {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.pointer("/function/name").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn skill_labels_are_scoped_to_the_call_and_enabled_set() {
        let ids = ["logs".to_owned(), "files".to_owned()];
        let enabled = Some(ids.as_slice());
        let schemas = filter_tool_schemas(tool_schemas(false), enabled);
        let shell = schemas
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["function"]["name"] == "run_shell")
            .unwrap();
        assert_eq!(
            shell["function"]["parameters"]["properties"]["skillId"]["enum"],
            json!(["logs"])
        );
        let args = json!({"skillId": "logs"});
        assert_eq!(
            call_skill("run_shell", &args, enabled).as_deref(),
            Some("logs")
        );
        assert_eq!(call_skill("run_shell", &json!({}), enabled), None);
        assert_eq!(
            call_skill("run_shell", &json!({"skillId": "git"}), enabled),
            None
        );
        assert_eq!(call_skill("write_file", &args, enabled), None);
        assert_eq!(
            call_skill("read_file", &json!({}), enabled).as_deref(),
            Some("files")
        );
        assert_eq!(call_skill("mcp__example", &args, enabled), None);
        assert_eq!(call_skill("ask_user", &args, enabled), None);
        let step = crate::agent::AgentStep {
            tool: "run_shell".to_owned(),
            skill_id: call_skill("run_shell", &args, enabled),
            ..Default::default()
        };
        for kind in ["tool_started", "tool_finished"] {
            let event = crate::agent::AgentEvent::from_step("test", kind, &step);
            assert_eq!(json!(event)["skillId"], "logs");
        }
        assert_eq!(json!(step)["skillId"], "logs");
    }

    #[test]
    fn builtin_selection_filters_tool_schemas() {
        let only_files = filter_tool_schemas(tool_schemas(false), Some(&["files".to_string()]));
        let listed = names(&only_files);
        assert!(listed.contains(&"read_file".to_string()));
        assert!(listed.contains(&"write_file".to_string()));
        assert!(!listed.contains(&"run_shell".to_string()));

        /*
         * 一个内置能力都没勾：**运维工具**全部移除，但 `ask_user` / `submit_plan`
         * 这类交互控制工具必须留着 —— 它们不执行服务器命令，也不属于任何
         * 内置能力（用户取消勾选不是"禁用提问"）。
         */
        let none = filter_tool_schemas(tool_schemas(false), Some(&[]));
        let remaining = names(&none);
        assert!(!remaining.contains(&"run_shell".to_string()));
        assert!(!remaining.contains(&"read_file".to_string()));
        assert_eq!(remaining, vec!["ask_user".to_string()]);

        // 强制计划时 `submit_plan` 也在，而且同样不受内置能力勾选影响。
        let planned = names(&filter_tool_schemas(tool_schemas(true), Some(&[])));
        assert_eq!(planned.len(), 2);
        assert!(planned.contains(&"submit_plan".to_string()));
        assert!(planned.contains(&"ask_user".to_string()));

        let old_client = filter_tool_schemas(tool_schemas(false), None);
        assert!(names(&old_client).contains(&"run_shell".to_string()));
    }

    #[test]
    fn security_skill_exposes_read_only_tools_only() {
        /*
         * 安全巡检只需要「看」：shell / 文件读取 / 服务发现都要有；
         * 写入与解压属于变更能力，未勾选 `files` 时不能顺带放开。
         */
        let security = names(&filter_tool_schemas(
            tool_schemas(false),
            Some(&["security".to_string()]),
        ));
        for name in ["run_shell", "read_file", "list_dir", "show_service_list"] {
            assert!(
                security.contains(&name.to_string()),
                "security skill should expose {name}"
            );
        }
        assert!(!security.contains(&"write_file".to_string()));
        assert!(!security.contains(&"unarchive".to_string()));
        // 控制工具不随能力过滤消失。
        assert!(security.contains(&"ask_user".to_string()));
    }
}

#[cfg(test)]
mod backup_policy_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn delete_backup_follows_the_policy() {
        let on = plan_tool_with_backup(
            "run_shell",
            &json!({ "command": "rm -f /tmp/bls-a.txt" }),
            "/root",
            7,
            &BackupPolicy::default(),
        )
        .expect("plan delete");
        assert!(
            on.command
                .contains("cp -a '/tmp/bls-a.txt' '/tmp/bls-a.txt.bls-bak.7'"),
            "{}",
            on.command
        );
        assert_eq!(on.backup_path.as_deref(), Some("/tmp/bls-a.txt.bls-bak.7"));

        let off = plan_tool_with_backup(
            "run_shell",
            &json!({ "command": "rm -f /tmp/bls-a.txt" }),
            "/root",
            7,
            &BackupPolicy {
                before_delete: false,
                ..BackupPolicy::default()
            },
        )
        .expect("plan delete without backup");
        assert!(!off.command.contains("cp -a"), "{}", off.command);
        assert!(off.backup_path.is_none());
    }

    #[test]
    fn unresolvable_delete_is_rejected_when_backup_is_on() {
        let error = plan_tool_with_backup(
            "run_shell",
            &json!({ "command": "rm -rf \"$DIR\"" }),
            "/root",
            1,
            &BackupPolicy::default(),
        )
        .expect_err("无法确定删除目标时必须拒绝");
        assert!(error.contains("无法确定"), "{error}");
    }

    #[test]
    fn write_file_can_skip_backup_by_policy() {
        let off = plan_tool_with_backup(
            "write_file",
            &json!({ "path": "/tmp/bls-write.txt", "content": "x" }),
            "/root",
            1,
            &BackupPolicy {
                before_write: false,
                ..BackupPolicy::default()
            },
        )
        .expect("plan write");
        assert!(!off.command.contains("cp -a"), "{}", off.command);
        assert!(off.backup_path.is_none());
        assert!(off.rollback.is_none());
        assert!(off
            .impact
            .as_deref()
            .is_some_and(|text| text.contains("未启用备份")));
    }
}

#[cfg(test)]
mod shell_risk_tests {
    use super::*;
    use serde_json::json;

    fn risk(command: &str) -> ToolRisk {
        classify_shell(command)
    }

    fn unknown(command: &str) -> Option<String> {
        classify_shell_detail(command).unknown
    }

    /* ---------------- 确定只读：直接执行，不确认 ---------------- */

    #[test]
    fn checksum_and_docker_inspection_are_read_only() {
        for command in [
            "sha256sum /etc/nginx/nginx.conf",
            "docker ps",
            "docker ps -a",
            "docker inspect web",
            "docker inspect --format '{{json .Mounts}}' web",
            "sha256sum /srv/app/dist.zip",
        ] {
            assert_eq!(risk(command), ToolRisk::Read, "{command}");
            assert!(unknown(command).is_none(), "{command}");
        }
    }

    #[test]
    fn package_manager_install_and_remove_are_writes_even_with_flags() {
        // 首词在只读表里，但子命令是装 / 删 / 升级：不能整条放行。
        for command in [
            "apt-get -y install nginx",
            "apt-get --yes --no-install-recommends install nginx",
            "sudo apt-get -y purge nginx",
            "apt remove nginx",
            "yum -y remove httpd",
            "dnf -q update",
            "npm ci",
            "npm install",
            "rpm -e httpd",
            "dpkg --purge nginx",
            "pacman -Syu",
            "brew upgrade",
            "apk add curl",
            "pip3 install requests",
        ] {
            assert_eq!(risk(command), ToolRisk::Write, "{command}");
        }
        // 查询与显式演练仍然只读。
        for command in [
            "apt list --installed",
            "apt-get -s install nginx",
            "rpm -qa",
            "dpkg -l",
        ] {
            assert_eq!(risk(command), ToolRisk::Read, "{command}");
        }
    }

    #[test]
    fn pipelines_loops_conditionals_and_assignments_stay_read_only() {
        for command in [
            "docker ps | grep web",
            "docker ps | awk '{print $1}' | head -n 5",
            "for f in /etc/nginx/conf.d/*.conf; do sha256sum \"$f\"; done",
            "if [ -f /srv/app/index.html ]; then docker inspect web; fi",
            "cd /srv/app && sha256sum index.html",
            "F=/etc/nginx/nginx.conf; sha256sum \"$F\"",
            "docker ps && echo ok || echo failed",
            "while read -r line; do echo \"$line\"; done < /tmp/list",
        ] {
            assert_eq!(risk(command), ToolRisk::Read, "{command}");
            assert!(unknown(command).is_none(), "{command}");
        }
    }

    #[test]
    fn read_only_substitutions_are_expanded_not_flagged() {
        for command in [
            "echo \"$(sha256sum /x)\"",
            "echo `docker ps`",
            "cat <(docker ps)",
            "diff <(docker ps) <(docker ps -a)",
            "sha256sum /x | xargs -r sha256sum",
        ] {
            assert_eq!(risk(command), ToolRisk::Read, "{command}");
        }
    }

    #[test]
    fn nested_shell_bodies_are_classified_layer_by_layer() {
        assert_eq!(risk("sh -c 'sha256sum /x'"), ToolRisk::Read);
        assert_eq!(risk("bash -lc 'docker ps'"), ToolRisk::Read);
        assert_eq!(risk("docker exec web sh -c 'sha256sum /x'"), ToolRisk::Read);
        assert_eq!(risk("sh -c 'rm -f /tmp/x'"), ToolRisk::Write);
        assert_eq!(
            risk("docker exec web sh -c 'rm -f /tmp/x'"),
            ToolRisk::Write
        );
    }

    /* ---------------- 混合命令：按真正执行的那一段 ---------------- */

    #[test]
    fn mixed_commands_only_escalate_for_the_writing_part() {
        let detail = classify_shell_detail("sha256sum /x && rm -f /tmp/y");
        assert_eq!(detail.risk, ToolRisk::Write);
        assert!(detail.unknown.is_none(), "写操作是确定的，不该说无法判断");

        // 同一个只读动词排在写操作后面也一样。
        let detail = classify_shell_detail("rm -f /tmp/y; sha256sum /x");
        assert_eq!(detail.risk, ToolRisk::Write);
        assert!(detail.unknown.is_none());
    }

    /* ---------------- 无法判断：带片段，不说成"确定要改" ---------------- */

    #[test]
    fn unknown_commands_are_reported_with_their_fragment() {
        let detail = classify_shell_detail("frobnicate --do-stuff /srv/app");
        assert_eq!(detail.risk, ToolRisk::Write, "按写兜底，仍要确认");
        let fragment = detail.unknown.expect("必须带片段");
        assert!(fragment.contains("frobnicate"), "{fragment}");
    }

    #[test]
    fn unparsable_commands_are_unknown_not_silently_read_only() {
        // 引号没闭合：既不能放行，也不该说成"确定修改"。
        let detail = classify_shell_detail("echo \"unterminated");
        assert_eq!(detail.risk, ToolRisk::Write);
        assert!(detail.unknown.is_some());
    }

    #[test]
    fn unknown_summary_says_cannot_tell_instead_of_will_modify() {
        let planned = plan_tool(
            "run_shell",
            &json!({ "command": "frobnicate --do-stuff" }),
            "/srv/app",
            1,
        )
        .expect("plan");
        let summary = planned.summary.expect("有摘要");
        assert!(summary.contains("无法判断"), "{summary}");
        assert!(summary.contains("frobnicate"), "{summary}");
        assert!(!summary.contains("将修改"), "{summary}");
        let impact = planned.impact.expect("有影响说明");
        assert!(impact.contains("影响无法判断"), "{impact}");
        assert_eq!(planned.unknown.as_deref(), Some("frobnicate --do-stuff"));

        // 确认仍然要弹（按写处理），只是措辞不确定。
        assert!(planned.call.risk.needs_approval());
    }

    #[test]
    fn known_writes_keep_their_definite_summary() {
        let planned = plan_tool(
            "run_shell",
            &json!({ "command": "rm -f /srv/app/old.log" }),
            "/srv/app",
            1,
        )
        .expect("plan");
        assert!(planned.unknown.is_none());
        let summary = planned.summary.expect("有摘要");
        assert!(!summary.contains("无法判断"), "{summary}");
    }

    /* ---------------- 包装器里藏写：不能因为外层只读就放行 ---------------- */

    /* ---------------- AI 自述：目的 / 预期 / 只读还是改动 ---------------- */

    #[test]
    fn declared_purpose_and_expectation_reach_the_approval_text() {
        let planned = plan_tool(
            "run_shell",
            &json!({
                "command": "rm -f /srv/app/dist.zip",
                "purpose": "清理上一版构建产物",
                "expect": "只删除 /srv/app/dist.zip",
                "intent": "change"
            }),
            "/srv/app",
            1,
        )
        .expect("plan");
        let declared = planned.declared.clone().expect("保留自述");
        assert_eq!(declared.intent.as_deref(), Some("change"));
        assert!(!declared.claims_read());
        let impact = planned.impact.clone().expect("有影响说明");
        assert!(impact.contains("清理上一版构建产物"), "{impact}");
        assert!(impact.contains("只删除 /srv/app/dist.zip"), "{impact}");
        // 平台自己的判定仍然在（说明与判定并列，不是被 AI 的话替换掉）。
        assert!(planned.summary.is_some());
    }

    #[test]
    fn a_read_declaration_does_not_turn_a_query_into_an_approval() {
        let planned = plan_tool(
            "run_shell",
            &json!({ "command": "docker ps", "intent": "read", "purpose": "看容器" }),
            "/srv/app",
            1,
        )
        .expect("plan");
        assert!(planned.declared.expect("保留自述").claims_read());
        assert_eq!(planned.call.risk, ToolRisk::Read);
        // 只读命令不生成"影响"段（那是给需要确认的操作用的）。
        assert!(planned.impact.is_none(), "impact={:?}", planned.impact);
    }

    #[test]
    fn kubernetes_queries_are_read_only_but_changes_are_not() {
        for command in [
            "kubectl get pods -A",
            "kubectl describe pod web-0 -n prod",
            "kubectl logs -n prod deploy/api --tail 100",
            "kubectl top pods -n prod",
            "kubectl version --client",
            "kubectl rollout status deploy/api -n prod",
            "helm list -A",
        ] {
            assert_eq!(risk(command), ToolRisk::Read, "{command}");
        }
        for command in [
            "kubectl delete pod web-0 -n prod",
            "kubectl apply -f /srv/app/deploy.yaml",
            "kubectl exec -it web-0 -- rm -f /tmp/x",
            "kubectl rollout restart deploy/api -n prod",
            "helm upgrade --install api /srv/app/chart",
        ] {
            assert_eq!(risk(command), ToolRisk::Write, "{command}");
        }
    }

    #[test]
    fn wrappers_do_not_hide_writes() {
        for command in [
            "env FOO=1 rm -f /srv/app/x",
            "env -i PATH=/usr/bin rm -f /srv/app/x",
            "xargs rm -f",
            "docker ps -q | xargs -r docker rm",
            "echo /srv/app/x | xargs -I{} rm -f {}",
            "nice -n 10 rm -f /srv/app/x",
            "timeout 30 rm -f /srv/app/x",
            "command rm -f /srv/app/x",
            "env sh -c 'rm -f /srv/app/x'",
            "xargs -0 sh -c 'rm -f /srv/app/x'",
        ] {
            assert_eq!(risk(command), ToolRisk::Write, "{command}");
        }
    }

    #[test]
    fn wrappers_keep_read_only_queries_fast() {
        for command in [
            "env",
            "env FOO=1 docker ps",
            "env -i PATH=/usr/bin docker ps",
            "xargs -0 sha256sum",
            "docker ps -q | xargs -r docker inspect",
            "nice -n 10 docker ps",
            "timeout 30 docker ps",
            "command -v nginx",
            "time sha256sum /x",
        ] {
            assert_eq!(risk(command), ToolRisk::Read, "{command}");
            assert!(unknown(command).is_none(), "{command}");
        }
    }

    #[test]
    fn unknown_commands_confirm_in_ask_mode_and_pass_under_full_permissions() {
        let unclear = plan_tool(
            "run_shell",
            &json!({ "command": "frobnicate --do-stuff" }),
            "/srv/app",
            1,
        )
        .expect("plan");
        assert!(requires_confirmation(&unclear, false));
        assert!(
            !requires_confirmation(&unclear, true),
            "完全权限下不再拦截普通未知命令"
        );

        // 日常写入与应用目录部署在完全权限下直接执行。
        let routine = plan_tool(
            "run_shell",
            &json!({ "command": "rm -rf /opt/app/dist && mv /tmp/dist /opt/app/dist" }),
            "/opt/app",
            1,
        )
        .expect("plan");
        assert!(requires_confirmation(&routine, false));
        assert!(!requires_confirmation(&routine, true));

        // 备份脚本对目录走 `[ -d ]` 校验，绝不对目录执行 `cmp -s`。
        assert!(
            routine.command.contains("elif [ -d "),
            "{}",
            routine.command
        );
        assert!(
            routine
                .command
                .contains("&& [ -d '/opt/app/dist.bls-bak.1' ]"),
            "{}",
            routine.command
        );

        // 删除重要服务器配置文件在完全权限下仍需二次确认。
        let delete_nginx = plan_tool(
            "run_shell",
            &json!({ "command": "rm -f /etc/nginx/nginx.conf" }),
            "/root",
            1,
        )
        .expect("plan nginx delete");
        assert!(requires_confirmation(&delete_nginx, true));
        assert!(severe_operation_reason(&delete_nginx).is_some());
    }
}
