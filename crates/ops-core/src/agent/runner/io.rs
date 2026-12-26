use super::*;

pub(super) fn emit(app: &crate::host::Host, event: AgentEvent) {
    let _ = app.emit(AGENT_EVENT, event);
}
/// 装箱的异步结果。
///
/// 用显式 `Box<dyn Future>` 而不是 `async fn`：`run_loop` 要放进
/// `tokio::spawn`，future 必须是 `Send`，而 trait 里的 `async fn`
/// 没法声明这个约束。
pub(crate) type IoFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// 循环需要的外部能力。
///
/// 生产实现 [`LiveIo`] 接 Tauri 事件 / SSH / 模型；测试实现接内存假数据，于是
/// "拒绝后绝不执行 / 取消停在当前命令 / 轮数上限"这些**循环行为**能被真正断言，
/// 而不是只靠编译通过。
pub(crate) trait AgentIo: Send + Sync {
    fn registry_candidates<'a>(&'a self, _keyword: &'a str) -> IoFuture<'a, Option<Vec<String>>> {
        Box::pin(async { None })
    }
    fn git<'a>(
        &'a self,
        _session: &'a str,
        _id: &'a str,
        _op: &'a crate::git_access::Operation,
        _timeout: Duration,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        Box::pin(async { Err("Git access unavailable".into()) })
    }
    fn child_model(&self, _input: &AgentInput) -> Result<Option<ChildModel>, String> {
        Ok(None)
    }
    fn emit(&self, event: AgentEvent);
    /// `'static` 的事件出口（给 spawn 出去的输出转发任务用）。
    fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync>;
    fn connected<'a>(&'a self, session_id: &'a str) -> IoFuture<'a, bool>;
    fn chat_reconnect_delays(&self) -> &'static [u64] {
        &[]
    }
    fn wait_for_reconnect<'a>(
        &'a self,
        _handle: &'a AgentHandle,
        _timeout: Duration,
    ) -> IoFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
    fn verify_server(&self, session_id: &str, server: &str) -> Result<(), String>;
    fn exec<'a>(
        &'a self,
        session_id: &'a str,
        command: &'a str,
        timeout: Duration,
        sink: UnboundedSender<ExecChunk>,
    ) -> IoFuture<'a, Result<ExecOutput, String>>;
    fn chat<'a>(
        &'a self,
        messages: Vec<Value>,
        tools: Value,
        cancel: &'a AiCancel,
        // 正文增量出口：边生成边交给界面（同一条回复气泡）。
        on_delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
    ) -> IoFuture<'a, Result<ToolReply, AiProviderError>>;

    /// MCP transport is injectable in tests; production uses the ordinary
    /// connection and the same permission revalidation as the main agent.
    fn call_mcp<'a>(
        &'a self,
        binding: &'a crate::mcp::McpBinding,
        args: &'a Value,
    ) -> IoFuture<'a, Result<String, String>> {
        Box::pin(async move {
            crate::mcp::call_tool(binding, args)
                .await
                .map_err(|error| error.to_string())
        })
    }

    /// 文件变更记录的存储。生产实现用 `AppState` 里的注册表；测试默认拿到的
    /// 是一份空表（记录不会跨调用保留，但流程照走）。
    fn changes(&self) -> ChangeRegistry {
        ChangeRegistry::default()
    }

    /// 已核验服务注册表（`discover_services` / `show_service_list` 共用）。
    fn service_registry(&self) -> super::super::services::ServiceRegistry {
        super::super::services::ServiceRegistry::default()
    }

    /// 只读发现当前服务器上的真实服务，并登记到 `service_registry`。
    fn discover_services<'a>(
        &'a self,
        _task_id: &'a str,
        _workspace_id: Option<&'a str>,
        _server_id: Option<&'a str>,
        _server_name: &'a str,
        _session_id: &'a str,
        _permission_mode: PermissionMode,
        _req: &'a super::super::services::DiscoverServicesRequest,
    ) -> IoFuture<'a, Vec<super::super::services::ServiceListItem>> {
        Box::pin(async { Vec::new() })
    }

    /// 核验并注册 AI 通过通用工具自主探索发现的服务条目（生产实现做实时 SSH 校验）。
    #[allow(clippy::too_many_arguments)]
    fn verify_reported_services<'a>(
        &'a self,
        task_id: &'a str,
        workspace_id: Option<&'a str>,
        server_id: Option<&'a str>,
        server_name: &'a str,
        session_id: &'a str,
        permission_mode: PermissionMode,
        inputs: &'a [super::super::services::ReportedServiceInput],
    ) -> IoFuture<'a, Vec<super::super::services::ServiceListItem>> {
        let registry = self.service_registry();
        Box::pin(async move {
            super::super::services::register_reported_services_offline(
                &registry,
                task_id,
                workspace_id,
                server_id,
                server_name,
                session_id,
                permission_mode,
                inputs,
            )
        })
    }

    /// 回读服务器上的文件：**变更 Diff 的唯一事实来源**。
    ///
    /// `Ok(None)` = 当前 IO 不支持快照（测试替身 / 降级），此时不生成变更记录，
    /// 行为与接入前一致；`Err` = 读了但读不到（权限 / 非普通文件），
    /// 记录里显示"未采集差异"，不生成假 Diff。
    fn read_snapshot<'a>(
        &'a self,
        _session_id: &'a str,
        _path: &'a str,
    ) -> IoFuture<'a, Result<Option<FileSnapshot>, String>> {
        Box::pin(async move { Ok(None) })
    }
}
/// Keep child tool facts on their owning step, never in the parent's message stream.
pub(super) struct ChildIo<'a> {
    pub(super) model: Option<&'a ChildModel>,
    pub(super) inner: &'a dyn AgentIo,
    pub(super) parent: &'a AgentHandle,
    pub(super) task_id: &'a str,
    pub(super) index: u32,
}
impl AgentIo for ChildIo<'_> {
    fn emit(&self, event: AgentEvent) {
        if !matches!(
            event.kind.as_str(),
            "tool_started" | "tool_finished" | "steer_applied"
        ) {
            return;
        }
        let mut changed = false;
        self.parent.patch_step(self.index, |step| {
            if let Some(run) = step.child_run.as_mut() {
                changed = run.record(&event);
            }
        });
        if changed {
            if let Some(step) = self.parent.step(self.index) {
                self.inner
                    .emit(AgentEvent::from_step(self.task_id, "child_progress", &step));
            }
        }
    }
    fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
        Arc::new(|_| {})
    }
    fn connected<'a>(&'a self, id: &'a str) -> IoFuture<'a, bool> {
        self.inner.connected(id)
    }
    fn chat_reconnect_delays(&self) -> &'static [u64] {
        self.inner.chat_reconnect_delays()
    }
    fn wait_for_reconnect<'a>(
        &'a self,
        handle: &'a AgentHandle,
        timeout: Duration,
    ) -> IoFuture<'a, Option<String>> {
        self.inner.wait_for_reconnect(handle, timeout)
    }
    fn verify_server(&self, id: &str, server: &str) -> Result<(), String> {
        self.inner.verify_server(id, server)
    }
    fn exec<'a>(
        &'a self,
        id: &'a str,
        command: &'a str,
        budget: Duration,
        sink: UnboundedSender<ExecChunk>,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        self.inner.exec(id, command, budget, sink)
    }
    fn chat<'a>(
        &'a self,
        messages: Vec<Value>,
        tools: Value,
        cancel: &'a AiCancel,
        delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
    ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
        if let Some(model) = self.model {
            return Box::pin(async move {
                model
                    .advisor
                    .chat_with_tools_stream(
                        messages,
                        tools,
                        cancel,
                        None,
                        model.effort.as_deref(),
                        |text, phase| delta(text, phase),
                    )
                    .await
            });
        }
        self.inner.chat(messages, tools, cancel, delta)
    }
    fn call_mcp<'a>(
        &'a self,
        binding: &'a crate::mcp::McpBinding,
        args: &'a Value,
    ) -> IoFuture<'a, Result<String, String>> {
        self.inner.call_mcp(binding, args)
    }
}

pub(super) struct PendingCall {
    /// 原生调用 id（回灌 `role: tool` 用）；文本协议先留空，按序号生成。
    pub(super) id: String,
    pub(super) name: String,
    pub(super) body: String,
    pub(super) native: bool,
}

/// 生产实现：Tauri 事件 + SSH + 模型提供方。
pub(super) struct LiveIo<'a> {
    pub(super) app: &'a crate::host::Host,
    pub(super) state: &'a AppState,
    pub(super) advisor: &'a OpenAiCompatibleAdvisor,
    /// **启动时**解析好的思考强度：同一次运行里的工具续请求沿用它，
    /// 中途改设置只影响下一条消息。
    pub(super) reasoning_effort: Option<String>,
    /// 界面语言：绑定校验等用户可见错误按它生成。
    pub(super) lang: Lang,
}

pub(crate) struct ChildModel {
    pub(super) name: String,
    pub(super) advisor: OpenAiCompatibleAdvisor,
    pub(super) capability: Option<crate::deployment::ai::CapabilityOverride>,
    pub(super) effort: Option<String>,
}

impl AgentIo for LiveIo<'_> {
    fn registry_candidates<'a>(&'a self, keyword: &'a str) -> IoFuture<'a, Option<Vec<String>>> {
        Box::pin(async move { crate::mcp::registry_candidates(keyword).await.ok() })
    }

    fn git<'a>(
        &'a self,
        session: &'a str,
        id: &'a str,
        op: &'a crate::git_access::Operation,
        timeout: Duration,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        Box::pin(async move {
            match crate::git_access::execute(self.state, id, session, op, timeout).await {
                Ok(output) => Ok(output),
                // An SSH interruption has an uncertain outcome. All other errors
                // occurred before dispatch, during credential or session checks.
                Err(code) if code == "git_transport" => Ok(ExecOutput {
                    stdout: String::new(),
                    stderr: ui(self.lang, "Git 连接中断或超时，先核对仓库状态", "Git timed out or disconnected. Check repository state first."),
                    exit_code: None,
                    truncated: false,
                }),
                Err(code) if code == "git_vault" => Err(ui(self.lang, "请在「设置 → Git 密钥」中更新仓库授权", "Update the repository grant in Settings → Git keys.")),
                Err(_) => Err(ui(self.lang, "Git 授权已失效或服务器连接不匹配，请核对「设置 → Git 密钥」中的授权和 SSH 连接", "Check the grant in Settings → Git keys and reconnect to the authorized SSH account.")),
            }
        })
    }
    fn child_model(&self, input: &AgentInput) -> Result<Option<ChildModel>, String> {
        let Some(id) = input
            .child_provider_id
            .as_deref()
            .filter(|id| !id.is_empty())
        else {
            return Ok(None);
        };
        if Some(id) == input.provider_id.as_deref() && input.model == input.child_model {
            return Ok(None);
        }
        let conn = self.state.db.open().map_err(|e| e.to_string())?;
        let config = crate::db::provider_for(&conn, Some(id))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                ui(
                    self.lang,
                    "子代理模型不可用，请检查设置",
                    "Child model unavailable. Check settings.",
                )
            })?;
        let config = config.for_model(input.child_model.as_deref())?;
        let capability = config.model_limits();
        let name = config.model.clone();
        let effort = crate::deployment::ai::resolve_effort_with(
            &name,
            capability.as_ref(),
            input.reasoning_effort.as_deref(),
        );
        let key = crate::keyring::read_secret(&config.keyring_account()).map_err(|_| {
            ui(
                self.lang,
                "子代理模型缺少密钥",
                "Missing child model API key",
            )
        })?;
        let advisor = OpenAiCompatibleAdvisor::new(config, key).map_err(|e| e.user_message())?;
        Ok(Some(ChildModel {
            name,
            advisor,
            capability,
            effort,
        }))
    }

    fn emit(&self, event: AgentEvent) {
        emit(self.app, event);
    }

    fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
        let app = self.app.clone();
        Arc::new(move |event| emit(&app, event))
    }

    fn connected<'a>(&'a self, session_id: &'a str) -> IoFuture<'a, bool> {
        Box::pin(async move { self.state.ssh.is_connected(session_id).await })
    }

    fn chat_reconnect_delays(&self) -> &'static [u64] {
        &[2, 4, 8, 12, 16]
    }

    fn wait_for_reconnect<'a>(
        &'a self,
        handle: &'a AgentHandle,
        timeout: Duration,
    ) -> IoFuture<'a, Option<String>> {
        Box::pin(async move {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                let candidate = handle.session_id();
                if !candidate.is_empty() && self.state.ssh.is_connected(&candidate).await {
                    return Some(candidate);
                }
                if handle.is_cancelled() || tokio::time::Instant::now() >= deadline {
                    return None;
                }
                tokio::select! {
                    _ = handle.cancel().cancelled() => return None,
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                }
            }
        })
    }

    fn verify_server(&self, session_id: &str, server: &str) -> Result<(), String> {
        verify_session_server(self.state, session_id, server, self.lang)
    }

    fn exec<'a>(
        &'a self,
        session_id: &'a str,
        command: &'a str,
        timeout: Duration,
        sink: UnboundedSender<ExecChunk>,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        Box::pin(async move {
            self.state
                .ssh
                .exec_stream(session_id, command, timeout, sink)
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn chat<'a>(
        &'a self,
        messages: Vec<Value>,
        tools: Value,
        cancel: &'a AiCancel,
        on_delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
    ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
        Box::pin(async move {
            self.advisor
                .chat_with_tools_stream(
                    messages,
                    tools,
                    cancel,
                    None,
                    self.reasoning_effort.as_deref(),
                    |delta, phase| on_delta(delta, phase),
                )
                .await
        })
    }

    fn changes(&self) -> ChangeRegistry {
        self.state.changes.clone()
    }

    fn service_registry(&self) -> super::super::services::ServiceRegistry {
        self.state.service_registry.clone()
    }

    fn discover_services<'a>(
        &'a self,
        task_id: &'a str,
        workspace_id: Option<&'a str>,
        server_id: Option<&'a str>,
        server_name: &'a str,
        session_id: &'a str,
        permission_mode: PermissionMode,
        req: &'a super::super::services::DiscoverServicesRequest,
    ) -> IoFuture<'a, Vec<super::super::services::ServiceListItem>> {
        Box::pin(async move {
            super::super::services::discover_services_live(
                &self.state.ssh,
                &self.state.service_registry,
                task_id,
                workspace_id,
                server_id,
                server_name,
                session_id,
                permission_mode,
                req,
            )
            .await
        })
    }

    fn verify_reported_services<'a>(
        &'a self,
        task_id: &'a str,
        workspace_id: Option<&'a str>,
        server_id: Option<&'a str>,
        server_name: &'a str,
        session_id: &'a str,
        permission_mode: PermissionMode,
        inputs: &'a [super::super::services::ReportedServiceInput],
    ) -> IoFuture<'a, Vec<super::super::services::ServiceListItem>> {
        Box::pin(async move {
            super::super::services::verify_reported_services_live(
                &self.state.ssh,
                &self.state.service_registry,
                task_id,
                workspace_id,
                server_id,
                server_name,
                session_id,
                permission_mode,
                inputs,
            )
            .await
        })
    }

    fn read_snapshot<'a>(
        &'a self,
        session_id: &'a str,
        path: &'a str,
    ) -> IoFuture<'a, Result<Option<FileSnapshot>, String>> {
        Box::pin(async move {
            let output = self
                .state
                .ssh
                .exec(session_id, &snapshot_command(path), Duration::from_secs(30))
                .await
                .map_err(|error| error.to_string())?;
            // 输出被截断 = base64 不完整：此时**绝不能**当成文件正文去比较。
            if output.truncated {
                return Err(ui(
                    self.lang,
                    "文件太大，单条命令的输出被截断（不生成逐行 Diff）",
                    "The file is too large and the command output was truncated (no line-by-line diff generated)",
                ));
            }
            parse_snapshot(&output.stdout, path).map(Some)
        })
    }
}
