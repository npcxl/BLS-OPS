use super::*;
pub(super) async fn run(
    method: &str,
    args: &Value,
    state: &AppState,
    host: &Host,
    _request: u64,
) -> Reply {
    match method {
        "extreme_native_workspace_list" => encode(commands::extreme_native_workspace_list(state)),
        "extreme_native_workspace" => encode(commands::extreme_native_workspace(
            state,
            arg(args, "id")?,
            arg(args, "payload")?,
        )),
        "agent_start" => encode(
            Box::pin(commands::agent_start(
                host.clone(),
                state,
                arg(args, "request")?,
            ))
            .await,
        ),
        "agent_resume" => encode(
            Box::pin(commands::agent_resume(
                host.clone(),
                state,
                arg(args, "request")?,
            ))
            .await,
        ),
        "agent_snapshot" => encode(commands::agent_snapshot(state, arg(args, "taskId")?)),
        "agent_operation_list" => {
            encode(commands::agent_operation_list(state, arg(args, "taskId")?))
        }
        "agent_approve" => encode(commands::agent_approve(
            state,
            arg(args, "taskId")?,
            arg(args, "callId")?,
            arg(args, "allow")?,
        )),
        "agent_answer_question" => encode(commands::agent_answer_question(
            state,
            arg(args, "taskId")?,
            arg(args, "questionId")?,
            arg(args, "selected")?,
            arg(args, "custom")?,
        )),
        "agent_child_control" => Ok(json!(commands::agent_child_control(
            state,
            arg(args, "taskId")?,
            arg(args, "runId")?,
            arg(args, "action")?,
            arg(args, "text")?
        ))),
        "agent_steer" => encode(commands::agent_steer(
            state,
            arg(args, "taskId")?,
            arg(args, "text")?,
        )),
        "agent_cancel" => encode(commands::agent_cancel(state, arg(args, "taskId")?)),
        "agent_abandon" => encode(commands::agent_abandon(state, arg(args, "taskId")?)),
        "agent_rebind_session" => encode(
            Box::pin(commands::agent_rebind_session(
                state,
                arg(args, "server")?,
                arg(args, "serverId")?,
                arg(args, "sessionId")?,
            ))
            .await,
        ),
        "agent_file_changes" => encode(commands::agent_file_changes(
            state,
            arg(args, "workspaceId")?,
            arg(args, "taskId")?,
        )),
        "agent_file_changes_net" => encode(commands::agent_file_changes_net(
            state,
            arg(args, "workspaceId")?,
            arg(args, "taskId")?,
        )),
        "agent_task_changes_save" => encode(commands::agent_task_changes_save(
            state,
            arg(args, "taskId")?,
        )),
        "agent_file_change_record" => encode(commands::agent_file_change_record(
            host.clone(),
            state,
            arg(args, "request")?,
        )),
        "agent_file_change_detail" => encode(commands::agent_file_change_detail(
            state,
            arg(args, "changeId")?,
        )),
        "ai_chat_agent" => encode(
            Box::pin(commands::ai_chat_agent(
                state,
                arg(args, "taskId")?,
                arg(args, "sessionId")?,
                arg(args, "messages")?,
                arg(args, "maxRounds")?,
            ))
            .await,
        ),
        "ai_free_models" => encode(Box::pin(commands::ai_free_models(arg(args, "source")?)).await),
        "ai_free_models_cached" => encode(Box::pin(commands::ai_free_models_cached(state)).await),
        "ai_free_models_refresh" => encode(
            Box::pin(commands::ai_free_models_refresh(
                state,
                arg(args, "source")?,
            ))
            .await,
        ),
        "ai_provider_list" => encode(Box::pin(commands::ai_provider_list(state)).await),
        "ai_provider_get" => encode(
            Box::pin(commands::ai_provider_get(
                state,
                arg(args, "id")?,
                arg(args, "model")?,
            ))
            .await,
        ),
        "ai_provider_models" => encode(
            Box::pin(commands::ai_provider_models(
                state,
                arg(args, "id")?,
                arg(args, "baseUrl")?,
                arg(args, "apiKey")?,
                arg(args, "allowInsecureHttp")?,
            ))
            .await,
        ),
        "ai_provider_save" => {
            encode(Box::pin(commands::ai_provider_save(state, arg(args, "request")?)).await)
        }
        "ai_provider_delete" => encode(
            Box::pin(commands::ai_provider_delete(
                state,
                arg(args, "id")?,
                arg(args, "deleteSecret")?,
            ))
            .await,
        ),
        "ai_provider_set_default" => {
            encode(Box::pin(commands::ai_provider_set_default(state, arg(args, "id")?)).await)
        }
        "ai_provider_test" => {
            encode(Box::pin(commands::ai_provider_test(state, arg(args, "id")?)).await)
        }
        "ai_provider_test_draft" => encode(
            Box::pin(commands::ai_provider_test_draft(
                state,
                arg(args, "request")?,
            ))
            .await,
        ),
        "ai_chat" => encode(
            Box::pin(commands::ai_chat(
                state,
                arg(args, "taskId")?,
                arg(args, "messages")?,
                arg(args, "providerId")?,
                arg(args, "model")?,
                arg(args, "effort")?,
            ))
            .await,
        ),
        "ai_chat_stream" => encode(
            Box::pin(commands::ai_chat_stream(
                host.clone(),
                state,
                arg(args, "taskId")?,
                arg(args, "messages")?,
                arg(args, "providerId")?,
                arg(args, "model")?,
                arg(args, "effort")?,
            ))
            .await,
        ),
        "ai_chat_cancel" => {
            encode(Box::pin(commands::ai_chat_cancel(state, arg(args, "taskId")?)).await)
        }
        "extreme_export_report" => encode(
            Box::pin(commands::extreme_export_report(
                host.clone(),
                arg(args, "content")?,
            ))
            .await,
        ),
        "extreme_pick_workspace_folders" => {
            encode(Box::pin(commands::extreme_pick_workspace_folders(host.clone())).await)
        }
        "extreme_memory_list" => encode(commands::extreme_memory_list(state)),
        "extreme_memory_context" => encode(commands::extreme_memory_context(
            state,
            arg(args, "serverId")?,
            arg(args, "workspaceId")?,
            arg(args, "recoveryId")?,
        )),
        "extreme_memory_save" => encode(commands::extreme_memory_save(state, arg(args, "memory")?)),
        "extreme_memory_delete" => encode(commands::extreme_memory_delete(state, arg(args, "id")?)),
        "extreme_memory_clear" => encode(commands::extreme_memory_clear(state)),
        "extreme_workspace_list" => encode(commands::extreme_workspace_list(state)),
        "extreme_workspace_sync" => encode(commands::extreme_workspace_sync(
            state,
            arg(args, "workspaces")?,
        )),
        "extreme_chat_export" => encode(
            Box::pin(commands::extreme_chat_export(
                state,
                arg(args, "path")?,
                arg(args, "workspaceIds")?,
                arg(args, "serverMode")?,
            ))
            .await,
        ),
        "extreme_chat_import_preview" => {
            encode(Box::pin(commands::extreme_chat_import_preview(arg(args, "path")?)).await)
        }
        "extreme_chat_import" => encode(
            Box::pin(commands::extreme_chat_import(
                state,
                arg(args, "path")?,
                arg(args, "assignments")?,
                arg(args, "options")?,
            ))
            .await,
        ),
        "extreme_task_save" => encode(commands::extreme_native_checkpoint(
            state,
            arg(args, "task")?,
        )),
        "extreme_task_list" => encode(commands::extreme_task_list(
            state,
            arg(args, "limit")?,
            arg(args, "kind")?,
            arg(args, "status")?,
            arg(args, "server")?,
            arg(args, "serverId")?,
            arg(args, "workspaceId")?,
        )),
        "extreme_context_tasks" => encode(commands::extreme_context_tasks(
            state,
            arg(args, "workspaceId")?,
            arg(args, "ids")?,
        )),
        "extreme_task_rename" => encode(commands::extreme_task_rename(
            state,
            arg(args, "id")?,
            arg(args, "name")?,
        )),
        "extreme_task_delete" => encode(commands::extreme_task_delete(state, arg(args, "id")?)),
        "extreme_log_start" => encode(
            Box::pin(commands::extreme_log_start(
                state,
                arg(args, "request")?,
                bridge::log_channel(host, args),
            ))
            .await,
        ),
        "extreme_log_stop" => {
            encode(Box::pin(commands::extreme_log_stop(state, arg(args, "streamId")?)).await)
        }
        "git_grant_list" => encode(commands::git_grant_list(state)),
        "git_grant_save" => encode(commands::git_grant_save(state, arg(args, "draft")?)),
        "git_grant_delete" => encode(commands::git_grant_delete(state, arg(args, "id")?)),
        "git_grant_test" => {
            encode(Box::pin(commands::git_grant_test(state, arg(args, "id")?)).await)
        }
        "mcp_server_list" => encode(commands::mcp_server_list(state)),
        "mcp_server_save" => encode(commands::mcp_server_save(state, arg(args, "request")?)),
        "mcp_server_delete" => encode(commands::mcp_server_delete(state, arg(args, "id")?)),
        "mcp_server_test" => {
            encode(Box::pin(commands::mcp_server_test(state, arg(args, "id")?)).await)
        }
        "mcp_preview" => encode(
            Box::pin(commands::mcp_preview(
                state,
                arg(args, "id")?,
                arg(args, "method")?,
                arg(args, "target")?,
                arg(args, "arguments")?,
                arg(args, "serverId")?,
                arg(args, "workspaceId")?,
            ))
            .await,
        ),
        "mcp_server_test_draft" => {
            encode(Box::pin(commands::mcp_server_test_draft(arg(args, "request")?)).await)
        }
        "mcp_runtime_status" => {
            encode(Box::pin(commands::mcp_runtime_status(arg(args, "command")?)).await)
        }
        "mcp_registry_search" => encode(
            Box::pin(commands::mcp_registry_search(
                arg(args, "query")?,
                arg(args, "cursor")?,
                arg(args, "limit")?,
            ))
            .await,
        ),
        "mcp_tool_set_enabled" => encode(commands::mcp_tool_set_enabled(
            state,
            arg(args, "id")?,
            arg(args, "tool")?,
            arg(args, "enabled")?,
        )),
        "extreme_service_reverify" => encode(
            Box::pin(commands::extreme_service_reverify(
                state,
                arg(args, "request")?,
            ))
            .await,
        ),
        "extreme_service_action_prepare" => encode(
            Box::pin(commands::extreme_service_action_prepare(
                state,
                arg(args, "request")?,
            ))
            .await,
        ),
        "extreme_service_action_execute" => encode(
            Box::pin(commands::extreme_service_action_execute(
                host.clone(),
                state,
                arg(args, "request")?,
            ))
            .await,
        ),
        "extreme_service_detail" => encode(
            Box::pin(commands::extreme_service_detail(
                state,
                arg(args, "request")?,
            ))
            .await,
        ),
        "work_automation_list" => encode(commands::work_automation_list(state)),
        "work_automation_save" => encode(commands::work_automation_save(
            state,
            arg(args, "id")?,
            arg(args, "revision")?,
            arg(args, "spec")?,
            arg(args, "dueAt")?,
            arg(args, "schedule")?,
            arg(args, "policy")?,
        )),
        "work_automation_change" => encode(commands::work_automation_change(
            state,
            arg(args, "id")?,
            arg(args, "revision")?,
            arg(args, "action")?,
        )),
        "work_automation_run" => encode(
            Box::pin(commands::work_automation_run(
                host.clone(),
                state,
                arg(args, "id")?,
                arg(args, "revision")?,
                arg(args, "sessionId")?,
                arg(args, "policy")?,
            ))
            .await,
        ),
        _ => Err(json!(format!("Unknown method: {method}"))),
    }
}
