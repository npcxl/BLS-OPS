/**
 * Super Mode (超能模式) — English overrides.
 *
 * The feature's `t()` calls use Chinese keys, so without this file the English
 * UI would fall back to Chinese. Keys must match the source strings exactly
 * (including punctuation and `{{placeholders}}`).
 */
export default {
  "模型分类": "Model categories",
  "预设服务商均已接入": "All preset providers are connected",
  "{{count}} 个免费型号": "{{count}} free models",
  "返回服务商": "Back to providers",
  "浏览预设": "Browse presets",
  "选择服务商，只需填写 API Key": "Choose a provider, then enter your API key",
  "已接入": "Connected",
  "国内服务商": "China providers",
  "其他服务商": "Other providers",
  "推荐": "Recommended",
  "阿里云百炼": "Alibaba Cloud Model Studio",
  "火山方舟 · 豆包": "Volcengine · Doubao",
  "智谱 GLM": "Zhipu GLM",
  "月之暗面 Kimi": "Moonshot Kimi",
  "小米 MiMo": "Xiaomi MiMo",
  "腾讯 TokenHub": "Tencent TokenHub",
  "腾讯混元": "Tencent Hunyuan",
  "百度千帆": "Baidu Qianfan",
  "阶跃星辰": "StepFun",
  "硅基流动": "SiliconFlow",
  "配置 API Key": "Set API key",
  "快速接入": "Quick setup",
  "只需填写 API Key": "Only an API key is needed",
  "全部服务商": "All providers",
  "搜索服务商或型号": "Search providers or models",
  "搜索服务商": "Search providers",
  "接入 {{provider}}": "Connect {{provider}}",
  "更改设置": "Edit settings",
  "使用百炼北京地域的普通 API Key，按量计费。套餐密钥需使用专属地址。": "Use a standard Beijing API key for pay-as-you-go billing. Plan keys require a dedicated endpoint.",
  "高级设置": "Advanced settings",
  "显示密钥": "Show key",
  "隐藏密钥": "Hide key",
  "可直接使用输入的模型 ID": "Use the model ID you entered",
  "查看请求地址": "View request endpoint",
  "为这条连接命名": "Name this connection",
  "粘贴服务商提供的 API Key": "Paste your provider’s API key",
  "密钥仅保存在本机的系统凭据管理器中。": "Your key is stored only in this device’s system credential manager.",
  "从服务商目录读取上下文和思考档位。未提供档位时使用服务商默认值。": "Read context and reasoning levels from the provider catalog. Use provider defaults when levels are unavailable.",
  "上下文窗口 {{tokens}} Token，输入预算为回复和工具调用预留空间。": "Context window of {{tokens}} tokens. Input budgets leave room for replies and tool calls.",
  "服务商未返回上下文上限，使用保守的输入预算。可在高级设置中手动指定。": "The provider did not report a context limit. Using a conservative input budget. You can set it under Advanced.",
  "该模型支持思考。服务商未提供可选强度，使用默认值。": "This model supports reasoning. No levels were reported, so the provider default is used.",
  "请求中省略思考强度和上下文预算。": "Requests omit reasoning effort and context budget.",
  "只勾选模型支持的档位，预算不能超过上下文窗口。": "Select supported levels only. Keep budgets within the context window.",
  "免费模型发现": "Free model discovery",
  "正在核价…": "Checking prices…",
  "刷新免费模型": "Refresh free models",
  "当前免费": "Currently free",
  "启动时查询公开价格。使用需对应密钥，可能限流，工具支持和数据保留规则由服务商决定。": "Public prices are checked at startup. An API key is required. Rate limits, tool support and data retention vary by provider.",
  "未能核实 {{sources}} 的价格，已隐藏免费标签": "Prices unavailable for {{sources}}. Free labels are hidden.",
  "核价时间 {{time}}": "Checked at {{time}}",
  "需密钥": "Key required",
  "选择后配置 API Key": "Select to set up your API key",
  "暂无匹配型号": "No matching models",
  "部分价格未核实": "Some prices unavailable",
  "暂无已核实的免费型号": "No verified free models",
  "免费型号可能限流，请确认服务商的数据使用规则。": "Free models may be rate limited. Review the provider’s data policy.",
  "自定义模型 ID": "Custom model ID",
  "旧别名": "Legacy alias",
  "先选服务商，再选默认模型。对话中可单独切换型号。": "Choose a provider and its default model. You can switch models per conversation.",
  "选择服务商": "Choose provider",
  "子代理型号": "Child model variant",
  "选择具体模型": "Choose model variant",
  "密钥无效或没有查询权限": "Invalid key or no permission to list models",
  "请为当前地址填写 API Key": "Enter an API key for this endpoint",
  "未获取到列表，可使用已有选项或手填模型 ID": "Could not load models. Choose a suggestion or enter a model ID.",
  "获取模型列表": "Fetch model list",
  "获取中…": "Fetching…",
  "获取列表": "Fetch list",
  "填写密钥后可获取服务商的模型列表": "Enter an API key to fetch the provider’s models",
  "接口返回 {{n}} 个模型，部分型号可能不支持对话": "{{n}} models returned. Some may not support chat.",
  "模型 ID": "Model ID",
  "也可以手填模型 ID": "Or enter a model ID",
  "搜索模型": "Search models",
  "搜索或输入模型 ID": "Search or enter a model ID",
  "配置默认": "Default",
  "预设": "Preset",
  "使用模型 ID {{id}}": "Use model ID {{id}}",
  "已取得部分证据，仍有项目未核实": "Partial evidence available. Some checks remain unverified.",
  "证据与未核实项": "Evidence and remaining gaps",
  "本批操作": "This batch",
  "部分结果": "Partial result",
  "{{count}} 项有部分结果": "{{count}} partial",
  "本轮结束，{{count}} 个计划步骤尚未完成": "Turn ended with {{count}} incomplete plan steps",
  "计划说明": "Plan notes",
  "{{n}} 次调用": "{{n}} tool calls",
  "计划进度按阶段统计，实际工具调用次数按需增加。": "Progress counts plan stages. Tool calls are added as needed.",
  "子代理模型": "Subagent model",
  "仅用于只读子任务。目标和调查证据会发送给所选模型。": "Only used for read-only subtasks. Goals and evidence are sent to this model.",
  "跟随主模型": "Use main model",
  "模型不可用，请重新选择": "Model unavailable. Select another model.",
  "请求未受理，请检查任务状态和服务器连接。": "Request not accepted. Check the task state and server connection.",
  "已接收，等待子代理应用": "Received. Waiting for the subagent to apply it.",
  "已发起只读重试": "Read-only retry started",
  "子代理详情": "Subagent details",
  "依赖任务": "Prerequisites",
  "已应用补充": "Follow-up applied",
  "仅补充给这个子代理": "Send guidance to this subagent only",
  "停止子代理": "Stop subagent",
  "发送补充": "Send guidance",
  "仅重试此子任务": "Retry only this subtask",
  "子任务已结束，有补充未生效。": "Subtask ended with unapplied guidance.",
  "仅重试只读检查「{{title}}」 · {{server}}": "Retry read-only check “{{title}}” · {{server}}",
  "子代理进度": "Subagent progress",
  "等待前置检查": "Waiting for prerequisites",
  "已结束 {{done}}/{{total}}": "{{done}}/{{total}} finished",
  "等待子代理": "Waiting for subagents",
  "等待工具返回": "Waiting for tool result",
  "等待模型返回": "Waiting for model",
  "等待进度更新": "Waiting for an update",
  "{{n}} 项失败": "{{n}} failed",
  "定时任务": "Cron",
  "定时器": "Timer",
  "无头服务": "Headless service",
  "调度周期": "Schedule",
  "暂停状态": "Suspended",
  "最近调度": "Last schedule",
  "任务统计": "Job stats",
  "服务类型": "Service type",
  "运行模式": "Mode",
  "应用版本": "App version",
  "修订版本": "Revision",
  "运行级别": "Runlevel",
  "触发服务": "Activates",
  "已暂停": "Suspended",
  "普通模式": "Normal Mode",
  "切换模式": "Switch mode",
  "在超能模式中打开": "Open in Super Mode",
  "选择服务器": "Select server",
  "选择或添加一台服务器，开始你的第一个超能运维任务。": "Select or add a server to start your first Super Mode task.",
  "原服务器已删除或不可用：可查看历史，选择服务器后继续新任务。": "The original server was removed or is unavailable. You can still read the history or select a server to start a new task.",
  "当前会话带上本对话历史、工具结果与附件；仅本条不带历史；自选带勾选材料。启用时，全局记忆独立生效。": "This conversation includes its history, tool results and attachments. This message excludes history; selected context uses chosen materials. Global memory applies separately when enabled.",
  "明确表达的长期习惯和个人偏好选择可能自动保存；任务或服务器的临时选择仍只留在对话上下文中。": "Clearly stated habits and personal-preference choices may be saved automatically. Temporary task or server choices stay in the conversation context.",
  "已将这次个人偏好保存为全局记忆。": "This personal preference was saved to global memory.",
  "用户表达的长期记忆已保存。": "The stated long-term memory was saved.",
  "部分历史操作记录已不存在，无法加入本次上下文。": "Some historical operation records no longer exist and could not be included in the context.",
  "历史操作记录加载失败，本次上下文可能不完整。": "Historical operation records could not be loaded; this context may be incomplete.",
  "记忆标题": "Memory title",
  "记忆标题（留空时自动生成）": "Memory title (generated from details if empty)",
  "旧记录": "Legacy",
  "记忆现在只支持全局共享，这条指定范围的记忆未保存。": "Memory is now shared globally; the scope-specific memory was not saved.",
  "全局记忆": "Global memory",
  "旧记录：未自动使用，编辑保存后转为全局": "Legacy record: not used automatically; edit and save to make global",
  "记忆保存在本机，开启后供所有对话参考。服务器状态可能变化，执行前仍会核实；请勿保存密码、密钥和令牌。": "Memories are stored locally and shared across conversations when enabled. Verify server state before acting; do not save passwords, keys or tokens.",
  "可在对话中说“记住：部署前先备份”，保存后所有对话都可以参考。": "Say “remember: back up before deployment” to save a memory available to all conversations.",
  "记忆": "Memory",
  "管理所有对话共用的长期记忆": "Manage long-term memory shared across conversations",
  "服务器观察结果未能保存到长期记忆。": "The server observation could not be saved to long-term memory.",
  "这次选择已提交，但未能保存到长期记忆。": "Your selection was submitted, but could not be saved to long-term memory.",
  "已保存 {{count}} 条": "{{count}} saved",
  "清空长期记忆": "Clear long-term memory",
  "清空所有长期记忆？": "Clear all long-term memory?",
  "这会删除所有范围的长期记忆，已有对话历史不受影响。": "This removes long-term memories in all scopes. Conversation history is unaffected.",
  "来源记录": "Source record",
  "服务器实测，7 天后不自动引用": "Observed on server; not automatically used after 7 days",
  "长期记忆已关闭，这条内容未保存。": "Long-term memory is disabled; this was not saved.",
  "在对话中使用长期记忆": "Use long-term memory in conversations",
  "已关闭自动读取和保存；已有记忆仍可在此管理，会话历史不受影响。": "Automatic reading and saving are disabled. Saved memories remain manageable here; conversation history is unaffected.",
  "可在对话中说“记住：部署前先备份”，默认保存到当前对话；前面加“本服务器”或“全局”可指定范围。选择卡的预设答案也会保存。": "Say “remember: back up before deploying” to save to this conversation; prefix with “this server” or “globally” to choose a scope. Preset question choices are also saved.",
  "长期记忆读取失败，无法确认或保存本次记忆。": "Could not read long-term memory; this memory could not be saved or checked.",
  "当前服务器没有稳定标识，无法保存该范围的记忆。": "This server has no stable identifier, so memory cannot be saved in this scope.",
  "用户明确要求保存的记忆已保存。": "The requested memory was saved.",
  "这条记忆未保存，请检查内容和范围后在设置中重试。": "This memory was not saved. Check its content and scope and retry in settings.",
  "来自用户选择": "User selection",
  "用户保存": "Saved by user",
  "长期记忆": "Long-term memory",
  "管理 AI 在后续对话中可以参考的信息": "Manage information the AI can refer to in future conversations",
  "记忆保存在本机，供当前会话请求参考。服务器状态可能变化，执行前仍会核实；请勿保存密码、密钥和令牌。": "Memories are stored locally and included in session requests. Server state may change and must be verified before acting. Do not store passwords, keys, or tokens.",
  "作用范围": "Scope",
  "当前对话": "Current conversation",
  "全局偏好": "Global preference",
  "请先选择服务器和对话": "Select a server and conversation first",
  "例如：部署前先检查站点目录": "For example: check the site directory before deployment",
  "添加记忆": "Add memory",
  "保存修改": "Save changes",
  "暂无长期记忆": "No saved memories",
  "删除长期记忆？": "Delete this memory?",
  "删除后，后续对话将不再使用这条记忆。已有对话记录不受影响。": "Future conversations will no longer use this memory. Existing conversation history is unaffected.",
  "长期记忆暂不可用，本次将使用会话历史。": "Long-term memory is unavailable; this request will use conversation history.",
  "任务状态待核对": "Task status needs verification",
  "已结束，{{count}} 步未执行": "Ended · {{count}} step(s) not executed",
  "任务已结束，部分步骤状态待核对":
    "Task ended; some step statuses need verification",
  "{{count}} 次操作未成功，查看详情":
    "{{count}} operation(s) did not succeed · View details",
  "这个问题已经回答或已过期":
    "This question has been answered or has expired",
  "已回答":
    "Answered",
  "自定义：{{text}}":
    "Custom: {{text}}",
  "这个问题已失效，任务不再等待回答。":
    "This question is no longer active; the task is not waiting for an answer.",
  "单选":
    "Single choice",
  "多选":
    "Multiple choice",
  "需要你决定":
    "Needs your decision",
  "按 1–{{n}} 快选":
    "Press 1–{{n}} to pick",
  "携带本对话历史、工具结果与附件":
    "Includes chat history, tool outputs, and attachments",
  "忽略历史消息，只发送本条内容":
    "Ignores previous messages and sends only this prompt",
  "仅携带你在右侧勾选的参考材料":
    "Includes only the reference items checked in the side pane",
  "折叠全部":
    "Collapse all",
  "展开全部":
    "Expand all",
  "显示文件树":
    "Show file tree",
  "隐藏文件树":
    "Hide file tree",
  "折叠文件":
    "Collapse file",
  "展开文件":
    "Expand file",
  "排队消息":
    "Queued Messages",
  "等待当前任务：{{task}}":
    "Waiting on current task: {{task}}",
  "等待当前任务完成":
    "Waiting on current task",
  "有消息发送失败，请重试":
    "Failed to send queued message",
  "自定义回答":
    "Custom answer",
  "请输入具体内容（不能为空）":
    "Enter the details (cannot be empty)",
  "自定义内容不能为空":
    "Custom answer cannot be empty",
  "回答后 AI 会继续当前任务":
    "The AI continues the task after you answer",
  "可添加":
    "Can be added",
  "需要 OAuth":
    "Requires OAuth",
  "需要本地运行环境":
    "Requires a local runtime",
  "正在启动本地进程…":
    "Starting the local process…",
  "正在握手并读取服务能力…":
    "Handshaking and reading server capabilities…",
  "等待工具发现（首次运行可能正在下载依赖包）…":
    "Waiting for tool discovery (the first run may be downloading dependencies)…",
  "等待工具列表…":
    "Waiting for the tool list…",
  "正在添加…":
    "Adding…",
  "查看限制":
    "View limits",
  "安装运行环境":
    "Install runtime",
  "协议版本：{{version}}":
    "Protocol version: {{version}}",
  "已连接，但这个服务没有声明可用的工具、资源或提示模板。":
    "Connected, but this server declares no tools, resources or prompts.",
  "打开授权页":
    "Open the authorization page",
  "安装运行环境 · {{name}}":
    "Install runtime · {{name}}",
  "复制安装命令":
    "Copy install command",
  "已安装，重试":
    "Installed, retry",
  "这个连接需要本机具备 {{runtime}}。":
    "This connection needs {{runtime}} on this machine.",
  "安装页面":
    "Installation page",
  "复制到终端执行":
    "Copy and run in a terminal",
  "安装后请重启 BLS-OPS（让新的 PATH 生效），再点「已安装，重试」。":
    "Restart BLS-OPS after installing (so the new PATH takes effect), then click “Installed, retry”.",
  "能力来源":
    "Capability source",
  "按内置能力表识别；认不出的模型沿用供应商默认设置，不写任何覆盖值。":
    "Resolved from the built-in capability table; unknown models keep provider defaults with no overrides.",
  "不写可调档位：请求不传思考强度与上下文预算，由供应商决定。":
    "No tunable tiers are written: requests omit reasoning effort and context budget, leaving it to the provider.",
  "只把下面勾选的档位写进配置，请求按这份声明发送。":
    "Only the tiers ticked below are written to the config, and requests follow that declaration.",
  "勾选该模型支持的档位，输入区的菜单只列出这些":
    "Tick the tiers this model supports; the composer menu lists only these",
  "只勾这个模型真实支持的档位；勾了超出窗口的档位，请求会被服务端拒绝。":
    "Only tick tiers the model really supports; tiers beyond its window are rejected by the server.",
  "AI 模型":
    "AI models",
  "模型只审阅部署方案，不会执行任何操作。":
    "Models only review deployment proposals; they never execute anything.",
  "添加模型":
    "Add model",
  "加载中":
    "Loading",
  "还没有模型":
    "No models yet",
  "已停用":
    "Disabled",
  "密钥已保存":
    "Key saved",
  "密钥未保存":
    "Key missing",
  "测试连接":
    "Test connection",
  "设为默认":
    "Set as default",
  "删除模型提供方":
    "Delete model provider",
  "连接成功（{{ms}} 毫秒，{{attempts}} 次尝试）":
    "Connection OK ({{ms}} ms, {{attempts}} attempt(s))",
  "同时从系统凭据管理器中删除 API Key":
    "Also delete the API key from the system credential manager",
  "编辑模型":
    "Edit model",
  "快速添加":
    "Quick add",
  "选一个预设，只需要填 API Key；预设用的是各家的最新别名而不是固定版本，模型 ID 仍然可以改。":
    "Pick a preset and fill in only the API Key; presets use each provider's latest alias rather than a fixed version, and the model ID is still editable.",
  "自定义":
    "Custom",
  "自己填写 Base URL 和模型":
    "Enter your own base URL and model",
  "预设已填好，只差 API Key；保存后仍可在列表里修改。":
    "Preset filled in — only the API Key is needed. You can still edit it from the list after saving.",
  "名称":
    "Name",
  "提供方类型":
    "Provider type",
  "OpenAI 兼容":
    "OpenAI compatible",
  "留空表示沿用已保存的密钥；密钥只写进系统凭据管理器。":
    "Leave empty to keep the saved key. Keys are only written to the system credential manager.",
  "密钥只写进系统凭据管理器，数据库里只保存引用。":
    "The key is written to the system credential manager only; the database keeps a reference.",
  "留空表示沿用已保存的密钥":
    "Leave empty to keep the saved key",
  "超时（秒）":
    "Timeout (seconds)",
  "最大输出 Token":
    "Max output tokens",
  "设为默认模型":
    "Use as default",
  "允许非本机地址使用明文 HTTP":
    "Allow plain HTTP for non-local hosts",
  "仅在完全信任的自建网关上开启。":
    "Only enable this for a trusted self-hosted gateway on your own network.",
  "先填好 Base URL、模型和 API Key":
    "Fill in the base URL, model and API key first",
  "测试中…":
    "Testing…",
  "保存中":
    "Saving",
  "保存":
    "Save",
  "上下文档位":
    "Context tiers",
  "自动识别":
    "Auto detect",
  "手动覆盖":
    "Manual override",
  "由供应商决定":
    "Provider decides",
  "首页":
    "Home",
  "MCP 服务":
    "MCP servers",
  "超能模式": "Super Mode",
  // 能力 / 检查项 / 自选材料类型（数据文件里的 label 用中文当 key）
  "Kubernetes 工作负载": "Kubernetes workload",
  "Docker Compose 服务": "Docker Compose service",
  "静态站点（Nginx 托管）": "Static site (Nginx-hosted)",
  "systemd 服务": "systemd service",
  "普通 Linux 项目": "Plain Linux project",
  "没有明显的技术栈约定": "No clear stack convention",
  "域名解析": "DNS resolution",
  "目录可写": "Directory writable",
  "磁盘余量": "Disk headroom",
  "HTTPS 证书": "HTTPS certificate",
  "上游可达": "Upstream reachable",
  "远程路径": "Remote path",
  "计划步骤": "Plan step",
  "退出全屏": "Exit full screen",
  "退出全屏，回到分栏": "Exit full screen and return to split view",
  "只读：查询直接执行；只有命令确实会写文件、改配置、改服务或删数据时，才请你确认一次。sudo 禁用。":
    "Read-only: queries run directly; you are asked to confirm only when a command really writes files, changes config or services, or deletes data. sudo is disabled.",
  "完全权限：你明确要求的写入、修改与删除（含 sudo、服务重启）直接执行，不再逐条确认；写文件前仍会在同目录留一份带 .bls-bak- 标记的备份。你只要求查询时，执行器会拦下所有写操作，模型只做只读查询。":
    "Full permissions: writes, edits and deletes you explicitly ask for (including sudo and service restarts) run directly without per-step confirmation; before writing a file, a backup carrying the .bls-bak- marker is still kept in the same directory. When you only ask to query, the executor blocks every write and the model stays read-only.",
  "任务": "Task",
  "新任务": "New task",
  "新建任务": "New task",
  "任务历史": "Task history",
  "任务名称": "Task name",
  "给这个任务起个名字": "Name this task",
  "保存名称": "Save name",
  "删除": "Delete",
  "删除这条记录": "Delete this record",
  "关闭": "Close",
  "取消": "Cancel",
  "取消关注": "Stop focusing",
  "取消选择": "Cancel selection",
  "移除": "Remove",
  "复制": "Copy",
  "复制代码": "Copy code",

  "未绑定服务器": "No server bound",
  "服务器": "Server",
  "服务器详情": "Server details",
  "全部服务器": "All servers",
  "返回普通终端，会话与任务都保留": "Back to the terminal — chat and tasks are kept",
  "远程文件": "Remote files",
  "远程工作区": "Remote workspace",
  "收起远程工作区": "Collapse remote workspace",
  "返回远程文件": "Back to remote files",
  "服务预览": "Service preview",
  "打开浏览器失败": "Opening the browser failed",
  "请重新连接任务所属的服务器以浏览此目录。":
    "Reconnect the server this task belongs to in order to browse this folder.",

  "附件": "Attachments",
  "添加到对话": "Add to chat",
  "选中文本操作": "Selected text actions",
  "在右侧打开": "Open in right pane",
  "上传到服务器": "Upload to server",
  "上传中…": "Uploading…",
  "上传失败": "Upload failed",
  "已上传": "Uploaded",
  "会话工作区": "Conversation workspace",
  "简单查询：结果已回到对话，完整过程在「终端 → 执行输出」。":
    "Simple query — the answer is in the chat; raw output lives under Terminal → Execution output.",
  "已完成的步骤与证据都保留：可以让我从失败处继续，不必从头再来。":
    "Finished steps and evidence are kept — I can continue from the failure instead of starting over.",
  "默认模型（{{name}}）": "Default model ({{name}})",
  "下一条使用": "Next message:",
  "当前运行继续用启动时的模型；改选对下一条生效":
    "The running task keeps the model it started with; your choice applies to the next message.",
  "会话工作区标签": "Workspace tabs",
  "拖动调整右栏宽度": "Drag to resize the panel",
  "展开": "Expand",
  "返回分栏": "Back to split",
  "终端内容": "Terminal content",
  "执行输出": "Execution output",
  "手动终端": "Manual terminal",
  "上下文": "Context",
  "上下文范围": "Context scope",
  "当前会话": "This conversation",
  "仅本条": "Only this message",
  "自选": "Selected",
  "输出": "Output",
  "输出形态": "Output style",
  "自动": "Auto",
  "简洁结论": "Short answer",
  "详细说明": "Detailed",
  "结构化结果": "Structured",
  "打开终端": "Open terminal",
  "已选 {{n}} 个": "{{n}} selected",
  "加入上下文": "Add to context",
  "选择 {{name}}": "Select {{name}}",
  "这次会话还没有附件：从输入框的 ＋ 或直接拖进来。":
    "No attachments in this conversation yet — use the + in the composer or drag files in.",
  "这次运行还没有步骤：简单查询不会展开计划，结果直接回到对话。":
    "No steps in this run — simple queries skip the plan and answer in the chat.",
  "建议目录": "Suggested directory",
  "手动终端：命令只在这条 SSH 连接上执行，不会进入 AI 的任务记录。":
    "Manual terminal: commands run on this SSH connection only and never enter the AI task record.",
  "手动终端命令": "Manual terminal command",
  "输入命令，回车执行": "Type a command, press Enter",
  "执行": "Run",
  "（没有输出）": "(no output)",
  "服务器运行面板": "Server runtime panel",
  "运行状态": "Status",
  "服务与容器": "Services & containers",
  "容器": "Containers",
  "没有运行中的容器": "No running containers",
  "运行中的服务": "Running services",
  "没有运行中的 systemd 服务": "No running systemd services",
  "服务器未连接：重新连接后才能看到实时数据。":
    "The server is not connected — reconnect to see live data.",
  "这台系统不支持指标采集": "This system does not expose metrics",
  "CPU": "CPU",
  "负载": "Load",
  "内存": "Memory",
  "磁盘": "Disk",
  "网络 ↓": "Network ↓",
  "网络 ↑": "Network ↑",
  "占用最高的进程": "Top processes",
  "正在分析…": "Analyzing…",
  "等待你确认": "Waiting for your confirmation",
  "正在停止…": "Stopping…",
  "状态待核对": "Needs verification",
  "等待确认：{{title}}": "Waiting for confirmation: {{title}}",
  "停在第 {{n}} 步：{{title}}": "Stopped at step {{n}}: {{title}}",
  "已完成 {{done}}/{{total}} 步": "{{done}}/{{total}} steps done",
  "正在执行：{{title}}": "Running: {{title}}",
  "准备执行（{{n}} 步）": "Ready to run ({{n}} steps)",
  "nginx -T: {{names}} → root {{root}}，index.html 存在":
    "nginx -T: {{names}} → root {{root}}, index.html exists",
  "默认 server": "default server",
  "本地运行环境": "Local runtime",
  "已停止": "Stopped",
  "状态待核对：这次运行的进度没有拿到，可能仍在服务器上执行。":
    "Needs verification: the progress of this run was lost; it may still be running on the server.",
  "重新核对": "Re-check",
  "关闭提示": "Dismiss",
  "服务器命令面板": "Server command panel",
  "实时日志": "Live logs",
  "命令输出": "Command output",
  "收起面板": "Hide panel",
  "继续跟随": "Resume following",
  "暂停滚动": "Pause scrolling",
  "停止监听": "Stop tailing",
  "过滤日志": "Filter logs",
  "过滤日志…": "Filter logs…",
  "已暂停，新增 {{n}} 行": "Paused — {{n}} new lines",
  "日志连接已中断": "Log connection lost",
  "关闭这条日志": "Close this log",
  "正在连接日志…": "Connecting to the log…",
  "还没有日志": "No log lines yet",
  "已停止监听（服务器上的进程已释放）":
    "Stopped tailing — the remote process has been released",
  "还没有正在看的日志：让我「实时看看某个服务的日志」。":
    "No log is open yet — ask me to watch a service's log.",
  "还没有命令输出": "No command output yet",
  "这条对话没有可用连接，先重新连接服务器。":
    "This conversation has no live connection — reconnect the server first.",
  "这台服务器上没有找到 {{what}}：换个来源再试，或者先让我查一下它怎么跑的。":
    "{{what}} was not found on this server. Try another source, or let me check how it runs first.",
  "已打开 {{what}}": "Opened {{what}}",
  "已打开日志面板，聊天不受影响。":
    "Log panel opened — the conversation keeps working.",
  "本次附带的文件": "Attached in this message",
  "重命名": "Rename",
  "删除对话": "Delete conversation",
  "对话": "Conversation",
  "对话名称": "Conversation name",
  "收起会话列表": "Collapse conversation list",
  "展开会话列表": "Expand conversation list",
  "会话操作": "Conversation actions",
  "运行中": "Running",
  "删除「{{title}}」？（{{server}}）": "Delete \"{{title}}\" ({{server}})?",
  "这条对话里还有任务在运行或等确认：先处理它（或点停止），再删除对话。":
    "This conversation still has a running or pending task — finish or stop it before deleting the conversation.",
  "展开附件文件夹": "Open the attachment folder",
  "附件 · {{n}} 份": "Attachments · {{n}} files",
  "文件操作": "File actions",
  "预览内容": "Preview",
  "详情": "Details",
  "删除附件": "Delete attachment",
  "仅本机": "Local only",
  "正在上传文件：等上传结束后再清空对话。":
    "Uploading files — wait for it to finish before clearing the conversation.",
  "后端没有这次运行的记录：它可能已经结束并被清理。":
    "The backend has no record of this run; it may have finished and been cleaned up.",
  "正在停止当前任务：停止完成后这条消息才能发送。":
    "Stopping the current task — this message can be sent once it finishes stopping.",
  "确认没有送达服务器：{{reason}}。这一步仍在等待你确认。":
    "The confirmation did not reach the server: {{reason}}. This step is still waiting for your decision.",
  "输入框里还有未发送的草稿：先发送或清空，再编辑这条消息。":
    "There is an unsent draft in the composer; send or clear it before editing this message.",
  "按你说的改": "Apply it",
  "按服务器筛选": "Filter by server",
  "未关联服务器": "Unlinked server",
  "这条对话所属的服务器当前未连接：可以查看历史，重新连接后才能继续执行。":
    "The server for this conversation is not connected. You can read the history, but reconnecting is required to continue.",
  "任务仍在执行：等它结束或点「停止」后再重试。":
    "Still running — wait for it to finish or press Stop, then retry.",
  "任务仍在执行：等它结束或点「停止」后再发送。":
    "Still running — wait for it to finish or press Stop, then send.",
  "无法确认当前任务状态，请稍后重试。":
    "Unable to confirm the current task status. Please try again shortly.",
  "这条任务已经结束：请重新发送。":
    "This task has already finished — send the message again.",
  "执行中发送": "Send while running",
  "更新当前任务": "Update the current task",
  "完成后发送": "Send after it finishes",
  "已更新当前任务：下一步开始前生效。":
    "Task updated — it takes effect before the next step.",
  "已更新当前任务：下一步开始前生效。当前正在执行：{{step}}":
    "Task updated — it takes effect before the next step. Now running: {{step}}",
  "已收到补充要求：撤回待确认操作，按新要求重新评估。":
    "Received the extra requirement — the pending action is withdrawn and will be re-evaluated.",
  "已收到新的要求，撤回了这条待确认操作。":
    "Received the new requirement; the pending action was withdrawn.",
  "已排队：当前任务结束后自动发送。":
    "Queued — it will be sent automatically when the current task finishes.",
  "已排队：任务结束后发送「{{text}}」":
    "Queued for after the task: “{{text}}”",
  "结论": "Result",
  "结论依据": "Evidence",
  "已验证": "Verified",
  "部分完成": "Partially done",
  "需要补充信息": "Needs more information",
  "继续执行": "Resume",
  "已中断": "Interrupted",
  "从检查点继续：先只读核对已完成的步骤，再继续未完成的部分。":
    "Resuming from the checkpoint: verify the completed steps with read-only checks, then continue.",
  "服务器未连接：重新连接后才能恢复任务。":
    "The server is not connected; reconnect to resume the task.",
  "任务仍在执行：等它结束或点「停止」后再恢复。":
    "Still running — wait for it to finish or press Stop, then resume.",
  "拟改动": "Planned changes",
  "改动前备份": "Backup before change",
  "建议：先 nginx -t 通过，再 reload 并确认站点返回 200":
    "Suggested check: pass nginx -t, reload, then confirm the site returns 200",
  "建议：用 systemctl status 与端口 / 健康检查核对服务":
    "Suggested check: systemctl status plus a port / health check",
  "建议：用 docker ps 与容器健康状态核对":
    "Suggested check: docker ps and container health",
  "建议：重新读取文件核对内容，并检查引用它的服务":
    "Suggested check: re-read the file and inspect the services that use it",
  "建议：执行后用只读命令核对结果（状态 / 端口 / 文件内容）":
    "Suggested check: verify the result with read-only commands (status / port / file content)",
  "没有可重试的失败任务。": "There is no failed task to retry.",
  "正在重试：{{step}}": "Retrying: {{step}}",
  "上一次停在「{{step}}」。如果这一步涉及写文件、改配置或重启服务，先用只读命令核对远端当前状态，确认没有已经生效后再继续；不要盲目重复执行。":
    "The previous attempt stopped at \"{{step}}\". If that step writes files, changes config or restarts a service, first verify the remote state with read-only commands; only continue once you know it did not already take effect. Do not blindly repeat it.",
  "已上传到服务器": "Uploaded to server",
  "已上传到临时目录": "Uploaded to the temp folder",
  "已部署": "Deployed",
  "这台服务器当前没有连接，无法重新核验。":
    "This server is not connected right now, so it cannot be re-verified.",
  "内容已校验": "Content verified",
  "仅校验大小": "Size checked only",
  "未校验内容": "Content not verified",
  "校验失败": "Verification failed",
  "服务器上没有 sha256sum / shasum / openssl，无法校验内容":
    "No sha256sum / shasum / openssl on the server — content cannot be verified",
  "服务器上没有可用的哈希工具": "No usable hash tool on the server",
  "读取暂存副本失败（退出码 {{code}}）":
    "Failed to read the staged copy (exit code {{code}})",
  "服务器哈希输出无法识别，无法校验内容":
    "Unrecognized hash output from the server — content cannot be verified",
  "暂存文件校验失败：{{reason}}": "Staged file verification failed: {{reason}}",
  "没有暂存副本路径": "No staged copy path",
  "暂存路径与附件身份不匹配，请重新上传":
    "The staged path does not belong to this attachment — upload it again",
  "暂存副本在另一台服务器上，请重新上传":
    "The staged copy lives on a different server — upload it again",
  "服务器上找不到这份暂存副本": "The staged copy is gone from the server",
  "暂存副本字节数无法读取": "Could not read the staged copy size",
  "没有可核对的字节数：只能确认路径存在":
    "No byte count to compare — only the path is confirmed",
  "拖入文件或文件夹": "Drop files or folders",
  "选择文件夹": "Choose a folder",
  "描述你的目标，或拖入文件 / 文件夹": "Describe your goal, or drop files / folders",
  "上传项目文件，或描述你想在这台服务器上完成的任务。":
    "Upload project files, or describe what you want to get done on this server.",
  "下一步，交给超能。": "Next step — leave it to Super Mode.",
  "{{n}} 个文件已就绪，先上传到服务器或直接生成计划。":
    "{{n}} files ready — upload them, or generate a plan right away.",
  "{{n}} 个文件已上传到临时目录，可以直接生成部署计划。":
    "{{n}} files are in the temp folder — you can generate the deployment plan now.",
  "没有可上传的附件。": "No attachments to upload.",
  "部分文件上传失败，见对话里的明细。": "Some files failed to upload — see the details in the chat.",
  "部分文件已跳过": "Some files were skipped",
  "复用 {{n}} 个已存在的文件": "Reused {{n}} existing files",
  "仅本机，确认部署后上传": "Local only — uploaded after you confirm the deployment",
  "只在本机读取，确认部署后才上传": "Read locally only; uploaded after confirmation",
  "超过 {{size}}，只显示元信息": "Over {{size}} — showing metadata only",
  "二进制文件超过 {{size}}，无法上传": "Binary file exceeds {{size}} and cannot be uploaded",
  "输出被截断，只保留前 8 MiB": "Output truncated to the first 8 MiB",

  "清空对话与附件": "Clear chat and attachments",
  "清空这个会话的对话与附件": "Clear this session's chat and attachments",
  "任务执行中，先收起（不会中断）": "A task is running — collapse instead (it keeps running)",
  "正在讨论": "Focusing on",
  "这条消息会重点分析它": "This message will focus on this file",
  "你": "You",
  "模型": "Model",
  "本机提示": "Local note",
  "正在回答…": "Answering…",
  "思考中": "Thinking",
  "已用时间 {{duration}}": "Elapsed {{duration}}",
  "在聊天里定位这一步": "Locate this step in the chat",
  "此步骤暂无执行记录": "No execution record for this step yet",
  "暂无执行记录": "No execution record yet",
  "仍在执行…": "Still running…",

  "模型与思考强度": "Model & reasoning",
  "默认模型": "Default model",
  "上下文长度": "Context length",
  "思考强度": "Reasoning effort",
  "默认": "Default",
  "低": "Low",
  "中": "Medium",
  "高": "High",
  "按会话记住": "Remembered per conversation",
  "自动（由模型决定）": "Auto (model decides)",
  "预算 {{budget}} · 上限 {{window}}": "Budget {{budget}} · limit {{window}}",
  "模型上限 {{window}}": "Model limit {{window}}",
  "返回模型列表": "Back to model list",
  "使用默认模型": "Use default model",
  "窗口未知：按自动预算裁剪": "Window unknown — trimmed by the automatic budget",
  "MAX = 这个模型的最高档": "MAX = this model's highest level",
  "这个模型不支持设置思考强度": "This model has no reasoning-effort setting",
  "下一条消息生效；正在跑的任务沿用启动时的模型与设置。":
    "Applies to the next message; a running task keeps the settings it started with.",
  "只影响下一次发送。": "Applies to the next message only.",
  "编辑 {{name}} 的设置": "Edit {{name}} settings",
  "上下文长度与思考强度": "Context length and reasoning effort",
  "还没有可用的模型配置：在「设置 → AI」里添加后再来切换。":
    "No model configured yet — add one in Settings → AI, then switch here.",
  "权限": "Permission",
  "查询直接执行；写 / 改 / 删确认一次，sudo 禁用":
    "Queries run directly; writes / changes / deletes ask once, sudo disabled",
  "写入 / 修改 / 删除直接执行，不再逐条确认":
    "Writes, changes and deletes run directly, no per-action approval",
  "描述要做什么，或把文件拖到这里": "Describe what to do, or drop files here",
  "当前上下文约 {{used}} / 输入预算 {{total}}":
    "Context ≈ {{used}} / input budget {{total}}",
  "本任务上下文与用量": "Context & usage for this task",
  "上下文用量": "Context usage",
  "约 {{percent}}% · {{used}} / {{budget}} token": "About {{percent}}% · {{used}} / {{budget}} tokens",
  "任务对话 {{used}} / {{budget}} token（已占 {{percent}}%）":
    "Task conversation {{used}} / {{budget}} tokens ({{percent}}% used)",
  "任务对话 {{used}} / {{budget}} token（已占 {{percent}}%）；本轮实际发送 {{sent}}":
    "Task conversation {{used}} / {{budget}} tokens ({{percent}}% used); sending {{sent}} this round",
  "正在计算上下文用量…": "Calculating context usage…",
  "暂无上下文用量": "No context usage yet",
  "用户目标": "User goal",
  "未记录": "Not recorded",
  "本次材料": "Materials in this request",
  "系统提示 {{tokens}}": "System prompt {{tokens}}",
  "会话历史 {{tokens}}": "Conversation history {{tokens}}",
  "工具调用与结果 {{tokens}}": "Tool calls & results {{tokens}}",
  "附件 {{n}} 个（内容已计入历史）": "{{n}} attachment(s), content counted in history",
  "计划步骤 {{n}} 步": "{{n}} plan step(s)",
  "工具调用 {{n}} 次": "{{n}} tool call(s)",
  "上下文裁剪": "Context pruning",
  "L1 瘦身 {{slimmed}} 条 · L2 折叠 {{folded}} 单元 · L3 丢弃 {{dropped}} 单元":
    "L1 slimmed {{slimmed}} · L2 folded {{folded}} unit(s) · L3 dropped {{dropped}} unit(s)",
  "任务对话 {{before}} → 本轮实际发送 {{after}}":
    "Task conversation {{before}} → sending {{after}} this round",
  "本任务累计": "Task totals",
  "{{requests}} 次请求 · 输入 {{input}} · 输出 {{output}}":
    "{{requests}} request(s) · input {{input}} · output {{output}}",
  "同一段历史会在多次请求里重复计入，所以累计与「当前上下文」不是一回事。":
    "The same history is sent again on later requests, so totals differ from the current context.",
  "消息时间轴": "Message timeline",
  "跳到第 {{n}} 轮：{{question}}": "Jump to turn {{n}}: {{question}}",
  "回复中": "Replying…",
  "风险：{{risk}}": "Risk: {{risk}}",
  "打开原对话": "Open original conversation",
  "原对话已删除": "The original conversation was deleted",
  "暂无结果": "No result yet",
  "任务仍在执行，停止后才能删除。": "The task is still running; stop it before deleting.",
  "任务仍在执行，停止后才能删除": "The task is still running; stop it before deleting",
  "服务器终端": "Server terminal",
  "浏览器": "Browser",
  "向外拖宽右栏": "Drag outward to widen the pane",
  "向右拖动：窗口和右栏一起变宽，聊天区保持宽度；最大化时在窗口内加宽":
    "Drag right: the window and pane grow together while the chat keeps its width; when maximized, the pane grows inside the window",
  "网页区域太小或不可用": "The page area is too small or unavailable",
  "网页区域超出窗口客户区": "The page area exceeds the window client area",
  "网页区域太小或坐标无效": "The page area is too small or its position is invalid",
  "后退": "Back",
  "前进": "Forward",
  "刷新": "Reload",
  "加载中…": "Loading…",
  "在 Chrome 中打开": "Open in Chrome",
  "在默认浏览器中打开": "Open in default browser",
  "无法打开默认浏览器": "Could not open the default browser",
  "网页仍未报告加载完成，可刷新重试。": "The page has not reported that it finished loading. You can reload to try again.",
  "输入网址，回车打开": "Enter a URL and press Enter",
  "浏览器地址": "Browser address",
  "网址会在这里打开；也可以直接输入地址。":
    "Pages open here; you can also type an address.",
  "只支持 http / https 网址": "Only http / https URLs are supported",
  "请输入有效的 HTTP 或 HTTPS 网址。": "Enter a valid HTTP or HTTPS address.",
  "文件已不存在：{{path}}": "The file no longer exists: {{path}}",
  "容器日志": "Container logs",
  "服务日志": "Service logs",
  "筛选日志来源": "Filter log sources",
  "切换日志来源": "Change log source",
  "筛选服务 / 容器": "Filter services / containers",
  "没有运行中的服务": "No running services",
  "重新开始监听": "Restart listening",
  "服务器未连接：重新连接后才能查看实时日志。":
    "Server not connected: reconnect to view live logs.",
  "服务器未连接：重新连接后才能打开这个文件。":
    "Server not connected: reconnect to open this file.",
  "这是桌面客户端的本机地址；要访问服务器自己的 127.0.0.1，请先建立端口转发或改用可访问的地址。":
    "This is the desktop client's loopback address; to reach the server's own 127.0.0.1, set up port forwarding or use an address reachable from here.",
  "有新结果": "New result",
  "在右栏「附件」里勾选文件": "Tick files under Attachments on the right",
  "巡检这台服务器，给出结论": "Inspect this server and report back",
  "CPU、内存、磁盘与关键服务": "CPU, memory, disk and key services",
  "排查最近的错误日志": "Check the latest error logs",
  "定位报错并说明原因": "Locate the error and explain it",
  "生成更新部署计划": "Generate an update plan",
  "只生成计划，不执行": "Plan only — nothing runs",
  "输出偏好": "Output style",
  "清空对话": "Clear conversation",
  "清空": "Clear",
  "清空「{{title}}」的消息与附件？服务器上的暂存副本会保留，可在「附件」里单独清理。":
    "Clear messages and attachments in \"{{title}}\"? Staged copies on the server are kept — remove them from Attachments when you want.",

  "只读模式：附件只在本机读取，不会暂存到服务器。":
    "Read-only mode: attachments stay on this device and are not staged on the server.",
  "只读模式：附件只在本机读取，不会暂存到服务器。调整权限后才能上传。":
    "Read-only mode: attachments stay on this device. Change permissions to upload them.",
  "只读模式下无法暂存附件：调整权限后再上传。":
    "Cannot stage attachments in read-only mode — change permissions first.",
  "只读模式下无法暂存附件。请调整权限后再上传。":
    "Cannot stage attachments in read-only mode. Change permissions, then upload.",
  "只读模式下无法暂存附件。请调整权限或取消勾选。":
    "Cannot stage attachments in read-only mode. Change permissions or clear the selection.",
  "只读模式下无法暂存附件：这一步没有执行。":
    "Cannot stage attachments in read-only mode — nothing was executed.",
  "本机内容已不可用：请重新选择文件后再执行":
    "The local content is no longer available — pick the file again before executing.",
  "等待附件上传…": "Waiting for attachments to upload…",
  "等待附件上传": "Waiting for attachments",
  "上传完成后将自动发送消息并开始任务。": "The message will be sent and the task will start when the upload finishes.",
  "查看附件": "View attachments",
  "正在完成上传…": "Finalizing upload…",
  "准备上传…": "Preparing upload…",
  "附件「{{name}}」上传失败，消息未发送。": "Upload failed for “{{name}}”. The message was not sent.",
  "连接已切换，消息未发送。请在原对话连接服务器后重试。": "The connection changed. Reconnect in the original conversation before trying again.",
  "取消发送": "Cancel send",
  "已取消发送": "Send cancelled",
  "任务未开始，附件可能仍在后台上传。": "The task did not start. The attachment may still upload in the background.",
  "查看失败详情": "View error details",
  "重试发送": "Retry send",
  "移除此附件": "Remove this attachment",
  "上一条消息正在发送：请稍候。": "The previous message is still being sent — please wait.",
  "「{{name}}」正在上传：等上传结束后再删除。":
    "\"{{name}}\" is uploading — remove it after the upload finishes.",
  "「{{name}}」的暂存副本已清理：请重新上传或重新选择文件。":
    "The staged copy of \"{{name}}\" was removed — upload it again or pick the file again.",
  "这份暂存副本已清理：重新上传或重新选择文件后才能预览。":
    "This staged copy was removed — upload it again or pick the file again to preview.",
  "{{names}} 的本机内容已不可用：请重新选择文件后再发送。":
    "The local content for {{names}} is no longer available — pick the files again before sending.",
  "暂存已清理": "Staged copy removed",
  "无效的暂存目录标识": "Invalid staging directory identifier",
  "无效的附件相对路径": "Invalid attachment relative path",
  "本机附件内容不可用（应用重启或文件已被删除）：请重新选择文件":
    "The local attachment content is unavailable (the app restarted, or the file was deleted). Pick the file again.",
  "创建暂存目录失败": "Failed to create the staging directory",
  "这次上传已被新的上传取代": "This upload was superseded by a newer one",
  "上传未完成：已写 {{written}} / {{total}} 字节":
    "Upload incomplete: wrote {{written}} of {{total}} bytes",
  "暂存文件回读失败：服务器文件大小不匹配":
    "Staged file verification failed: the server file size does not match",
  "暂存文件校验失败：服务器内容与本地不一致":
    "Staged file verification failed: the server content differs from the local file",
  "这份附件不是 Work 模式的暂存副本，未删除":
    "This attachment is not a copy staged by Work mode, so it was not deleted",
  "暂存路径不合法，未删除": "Invalid staging path; nothing was deleted",
  "暂存路径与附件身份不匹配，未删除":
    "The staging path does not match the attachment identity; nothing was deleted",
  "清理暂存附件失败": "Failed to clean the staged attachment",
  "服务器未连接：重连后可以重试。":
    "Server not connected — reconnect and retry.",
  "服务器未连接": "Server not connected",
  "不是 Work 模式的暂存路径，未删除":
    "Not a Work mode staging path; nothing was deleted",
  "暂存已清理 · 需重新上传": "Staged copy removed — upload again",
  "已部署 · 暂存已清理": "Deployed · staged copy removed",
  "重新上传": "Upload again",
  "上传中 {{n}}%": "Uploading {{n}}%",
  "部署完成：删除这次任务的 {{n}} 个暂存副本？":
    "Deployment finished — delete the {{n}} staged copies from this task?",
  "删除服务器上的暂存附件？": "Delete the staged attachments on the server?",
  "仅删除本次任务的 {{n}} 个暂存副本，不会动线上文件和站点备份。":
    "Only the {{n}} staged copies from this task are deleted; live files and site backups are untouched.",
  "删除暂存": "Delete staged copies",
  "重试删除": "Retry delete",
  "保留": "Keep",
  "服务器未连接：重新连接后才能清理暂存附件。附件已保留。":
    "Server not connected — reconnect before cleaning staged copies. Attachments were kept.",
  "清理暂存失败：{{reason}}。路径与错误已保留，可以重试。":
    "Failed to clean staged copies: {{reason}}. Paths and errors are kept so you can retry.",
  "有 {{n}} 个暂存副本仍被运行任务或排队消息使用：已保留，稍后可再清理。":
    "{{n}} staged copies are still used by a running task or queued message — kept for later.",
  "已删除 {{n}} 个暂存副本。": "Deleted {{n}} staged copies.",
  "这条对话的服务器已经更换：队列表中的附件属于原服务器，请重新入队。":
    "This conversation is bound to a different server now — the queued attachments belong to the original one. Queue the message again.",
  "第 {{n}} 版": "Revision {{n}}",
  "历史 · {{title}}": "History · {{title}}",

  "生成部署计划": "Generate deployment plan",
  "部署计划": "Deployment plan",
  "查看步骤": "View steps",
  "收起详情": "Collapse details",
  "步骤": "Steps",
  "日志": "Logs",
  "预检": "Preflight",
  "待确认": "Pending confirmation",
  "待处理": "Needs attention",
  "已完成": "Done",
  "已完成 {{n}}/{{total}} 步": "{{n}}/{{total}} steps done",
  "执行中": "Running",
  "执行中…": "Running…",
  "执行失败": "Failed",
  "Work 模式内部调整": "Internal adjustment",
  "Work 模式内部调整，命令未执行": "Internal adjustment; the command did not run",
  "未执行（权限或确认拦住）": "Not executed (blocked by permissions or approval)",
  "{{count}} 次Work 模式内部调整（命令未执行）":
    "{{count}} internal adjustment(s); no command was run",
  "失败": "Failed",
  "通过": "Passed",
  "未通过": "Not passed",
  "尚未检查": "Not checked yet",
  "未执行验证": "No verification run",
  "验证结果": "Verification result",
  "最近检查": "Latest check",
  "查看依据": "View evidence",
  "执行与验证": "Execution and verification",
  "缺少可确认的验证记录": "No confirmed verification record",
  "全部步骤通过": "All steps passed",
  "第 {{n}} 步失败：{{detail}}": "Step {{n}} failed: {{detail}}",
  "回滚": "Rollback",
  "回滚命令已复制。": "Rollback command copied.",
  "任务已中止": "Task stopped",
  "任务已中止：暂存附件已保留。":
    "Task stopped — staged attachments were kept.",
  "正在停止。当前步骤结束后不会运行后续步骤。":
    "Stopping — remaining steps won't run once the current one finishes.",
  "等待确认后执行": "Waiting for your confirmation",
  "等待补充信息：{{reason}}": "Waiting for more information: {{reason}}",
  "还没有部署步骤": "No deployment steps yet",
  "还没有输出": "No output yet",
  "无输出": "No output",
  "这条记录没有保存步骤": "This record has no saved steps",
  "目标": "Goal",
  "当前": "Now",
  "异常项": "Findings",
  "读取中…": "Loading…",
  "正在检查…": "Checking…",
  "读取失败": "Read failed",
  "探测失败": "Probe failed",
  "预检失败": "Preflight failed",
  "还没有任务记录": "No tasks yet",
  "选一条任务查看详情": "Select a task to see its details",
  "发起一次部署或检测后，这里会留下每一步的真实输出。":
    "Run a deployment or a probe — every step's real output will be kept here.",
  "部署、查询、检测、构建与传输的每一步与真实输出都保存在这里。":
    "Every step and its real output — deploy, query, probe, build and transfer — is kept here.",
  "左侧按类型、状态与服务器筛选；执行中和等待用户的任务会排在前面。":
    "Filter by type, status and server on the left; running and waiting tasks are pinned first.",
  "没有端口映射": "No port mapping",
  "未知镜像": "Unknown image",
  "完全权限": "Full access",
  "只读": "Read-only",
  "尚未取到家目录，先等待预检完成。":
    "Home directory not resolved yet — wait for the preflight to finish.",
  "这台机器上没有正在运行的容器。": "No containers are running on this machine.",
  "没有在服务器上定位到静态站点": "No static site was located on the server",
  "服务器上还没有 ZIP": "No ZIP on the server yet",
  "静态站点更新：{{root}}（不重启共享 Nginx）":
    "Static site update: {{root}} (shared Nginx is not restarted)",
  "可删改，删除前自动备份": "Edit or delete — backed up automatically before writing",
  "可读写，不再逐条确认": "Read & write — no per-step confirmation",

  // ---- Agent 工具步骤与写操作确认 ----
  "危险操作，需要你确认": "This dangerous action needs your confirmation",
  "写入操作，需要你确认": "This write needs your confirmation",
  "影响": "Impact",
  "确认之前，服务器上不会发生任何变化。":
    "Nothing changes on the server until you confirm.",
  "拒绝": "Deny",
  "允许执行": "Allow",
  "读取 {{path}}": "Read {{path}}",
  "列出目录 {{path}}": "List {{path}}",
  "写入 {{path}}": "Write {{path}}",
  "执行命令": "Run command",
  "工具调用": "Tool call",
  "正在分析请求": "Analyzing request",
  "正在使用工具": "Using tools",
  "正在整理结果": "Putting results together…",
  "正在准备执行…": "Preparing to run…",
  "等待执行…": "Waiting to run…",
  "{{n}} 个子任务执行中": "{{n}} subtasks running",
  "本轮已结束，尚有 {{count}} 步未执行": "This turn ended with {{count}} step(s) not executed",
  "处理过程": "Activity",
  "工具调用 · {{n}} 次": "Tool calls · {{n}}",
  "已跳过": "Skipped",
  "待执行": "Pending",
  "错误输出": "Error output",
  "在右侧终端查看": "View in terminal pane",
  "{{n}} 个操作": "{{n}} actions",
  "正在执行 {{n}} 个操作": "Running {{n}} actions",
  "{{n}} 个操作 · 等待你的确认": "{{n}} actions · waiting for you",
  "{{n}} 个操作 · {{failed}} 个失败": "{{n}} actions · {{failed}} failed",
  "{{n}} 个操作 · 未执行": "{{n}} actions · not run",
  "{{n}} 个操作 · 已完成": "{{n}} actions · done",
  "危险": "Dangerous",
  "写入": "Write",
  "风险": "Risk",
  "备份": "Backup",
  "等待你的确认": "Waiting for your confirmation",
  "等待你确认：{{command}}": "Waiting for your confirmation: {{command}}",
  "已完成 {{n}} 步": "{{n}} steps done",
  "没有步骤完成：{{n}} 步未执行": "No step completed: {{n}} did not run",
  "已停止（停在「{{step}}」）": "Stopped at \"{{step}}\"",
  "正在执行：{{command}}": "Running: {{command}}",
  "正在停止。当前命令执行完后不会再继续。":
    "Stopping — nothing else runs after the current command.",
  "已拒绝这一步，AI 会换一个做法。": "Denied — the AI will try a different approach.",
  "已拒绝这一步。": "This operation was denied.",
  "这一步正在等待确认。要修改要求，可以先拒绝当前操作，再发送这条消息。":
    "This operation is awaiting confirmation. To change the instructions, deny it first and then send your message.",
  "停止请求未能确认，任务可能仍在运行。可以再次尝试停止。":
    "The stop request could not be confirmed. The task may still be running. You can try stopping it again.",
  "这一步已经结束或超时，确认没有生效。":
    "This step already finished or timed out; the confirmation had no effect.",
  "任务状态丢失，请重新发送。": "The task state was lost — please send the message again.",
  "已停止。": "Stopped.",
  "这个文件已经在对话里了。": "This file is already in the conversation.",
  "选择本机文件夹（可选）": "Choose a local folder (optional)",
  "无法读取所选文件夹": "Could not read the selected folder",
  "输出过长，已截断（只保留前 8 MiB）":
    "Output too long — truncated to the first 8 MiB",
  "查看详情": "Show details",
  "文件": "File",
  "命令": "Command",
  "复制回滚命令": "Copy rollback command",
  "实际执行脚本（含 cd 包装与退出码）":
    "Actual script (cd wrapper, exit code, internal markers)",
  "在下方确认后才会执行": "runs only after you confirm below",
  "需要你确认的写入操作": "Write operation awaiting your confirmation",
  "修改 {{path}}": "Modify {{path}}",
  "影响未知：这一步会改动服务器上的内容，具体范围见详情。":
    "Impact unknown — this changes something on the server; see details for scope.",
  "影响未知：无法判断它会改什么，展开详情可以看到完整命令。":
    "Impact unknown — cannot tell what it changes; open details for the full command.",
  "影响未知：无法判断这条命令会改什么，请展开详情核对后再确认":
    "Impact unknown — cannot tell what this command changes; check the details before confirming",
  "这一步要做：{{summary}}": "This step will: {{summary}}",
  "影响：{{impact}}": "Impact: {{impact}}",
  "涉及文件：{{path}}": "File: {{path}}",
  "会先备份到：{{path}}": "Backed up to: {{path}}",
  "要回滚就用：{{command}}": "To roll back: {{command}}",
  "确认继续吗？回复「按你说的改」执行，「先别动」取消。":
    "Continue? Reply \"按你说的改\" to allow, or \"先别动\" to cancel.",
  "已拒绝这一步：服务器上不会有任何变化。":
    "Denied — nothing on the server will change.",
  "今天 {{time}}": "Today {{time}}",
  "昨天 {{time}}": "Yesterday {{time}}",
  "剩余 {{time}}": "Time left {{time}}",
  "超时后任务将停止": "The task stops if this times out",
  "5 分钟内未确认，任务将自动停止。":
    "Without confirmation within 5 minutes, the task stops automatically.",
  "等待当前命令结束：{{title}}": "Waiting for the current command to finish: {{title}}",
  "等待模型连接断开…": "Waiting for the model connection to close…",
  "服务器未连接，重新连接后才能发送": "Server not connected — reconnect to send",
  "服务器未连接：重新连接后才能发送。": "Server not connected: reconnect to send.",
  // —— 首页 / 服务器右键进入超能，以及停止的兜底路径 ——
  "最近的对话": "Recent conversations",
  "搜索对话": "Search chats",
  "搜索对话、消息或服务器…": "Search chats, messages, or servers…",
  "找到 {{count}} 条对话": "{{count}} conversations found",
  "找到 {{count}} 条对话_one": "{{count}} conversation found",
  "还没有对话": "No conversations yet",
  "没有找到匹配的对话": "No matching conversations",
  "试试其他关键词或服务器名称": "Try another keyword or server name",
  "未找到这条对话消息。": "This message could not be found.",
  "切换结果": "Navigate",
  "打开对话": "Open chat",
  "还没有超能对话。进入超能模式问第一个问题，这里会出现记录。":
    "No conversations yet. Ask the first question in Super Mode and it shows up here.",
  "未命名对话": "Untitled conversation",
  "还没有可用的服务器：先在服务器列表里添加一台，再进入超能模式。":
    "No server available yet — add one in the server list, then open Super Mode.",
  "这条对话已经不存在，可能已被删除。":
    "This conversation no longer exists; it may have been deleted.",
  "等待确认主机指纹": "Waiting for host fingerprint confirmation",
  "无法连接到 {{name}}，超能模式打不开":
    "Could not connect to {{name}} — Super Mode cannot open",
  "重新连接 {{name}} 失败": "Failed to reconnect to {{name}}",
  "请先确认 {{name}} 的主机指纹以完成连接。":
    "Confirm the host fingerprint for {{name}} to finish connecting.",
  "已重新连接到 {{name}}": "Reconnected to {{name}}",
  "已连接，可以继续发送与执行": "Connected — ready to send and run",
  "正在重新连接 {{name}}…": "Reconnecting to {{name}}…",
  "正在重新连接服务器…": "Reconnecting to server…",
  "正在建立 SSH 会话，请稍候…": "Establishing SSH session…",
  "重新连接失败": "Reconnect failed",
  "重试连接": "Retry connection",
  "重新连接失败：{{reason}}": "Reconnect failed: {{reason}}",
  "{{name}} 未连接": "{{name}} disconnected",
  "原服务器不可用": "Original server unavailable",
  "停止任务": "Stop task",
  "自动重连": "Auto-reconnect",
  "打开已有对话或连接意外中断时自动重连。网络异常最多尝试 3 次，认证失败或主动断开后停止。": "Reconnect when opening an existing chat or after a dropped connection. Try up to 3 times for network errors. Stop after authentication fails or a manual disconnect.",
  "重连中": "Reconnecting",
  "已取消重连": "Reconnect cancelled",
  "重连中 · {{seconds}} 秒后尝试第 {{n}} 次连接": "Reconnecting · Attempt {{n}} in {{seconds}}s",
  "正在重连 {{name}} · 第 {{n}} 次": "Reconnecting to {{name}} · Attempt {{n}}",
  "取消重连": "Cancel reconnect",
  "连接恢复后即可输入，草稿已保留": "Your draft is safe. Resume typing once connected.",
  "请先完成其他连接的指纹确认": "Resolve the other host key prompt first",
  "连接配置已变化，请重新连接": "Connection settings changed. Please reconnect.",
  "编辑服务器": "Edit server",
  "编辑凭据": "Edit credential",
  "保存并重连": "Save and reconnect",
  "身份验证失败": "Authentication failed",
  "请检查账号、密码或私钥，更新凭据后再重连。": "Check the username, password or private key. Update credentials and reconnect.",
  "此凭据由 {{n}} 台服务器共用，保存后会同时更新。只想更改当前服务器，请在编辑服务器中另选凭据。": "This credential is shared by {{n}} servers. Changes apply to all of them. To update just this server, select a different credential in Edit server.",
  "可查看历史，重连后继续执行": "History is readable; reconnect to continue",
  "原服务器已删除，请选择其他服务器": "The original server was removed; choose another server",
  "收起提示": "Collapse notice",
  "这台服务器已经不在服务器列表里：无法自动重连，请从服务器列表重新进入。":
    "This server is no longer in the server list — reconnect from there.",
  "服务器未连接：发送与执行都不可用。":
    "Server not connected — sending and execution are unavailable.",
  "重新连接": "Reconnect",
  "停止还没有被后端确认：可以再点一次停止，或强制结束这次运行。":
    "The stop has not been confirmed — click stop again, or force-end this run.",
  "强制结束": "Force end",
  "后端已经没有这条运行。": "The backend no longer has this run.",
  "这次运行已经不在后端：已按「已停止」收尾。":
    "This run is no longer in the backend — marked as stopped.",
  "停止请求已发出，但后端还没有确认。可以再点一次停止，或强制结束这次运行。":
    "Stop was sent but the backend has not confirmed. Click stop again, or force-end this run.",
  "已强制结束这次运行：后端不再跟踪它。已经发到服务器上的命令可能仍在执行，请先核对。":
    "This run was force-ended: the backend no longer tracks it. Commands already sent to the server may still be running — verify first.",
  "上一条运行已经结束：这句话按新任务发送。":
    "The previous run has already ended — sending this as a new task.",
  "上次运行已中断：后端没有这次运行的记录。":
    "The last run was interrupted: the backend has no record of it.",
  "连接已经更换，这次运行不会继续；需要时可「继续执行」。":
    "The connection has changed, so this run will not continue; use Resume if needed.",
  // -- 归属 / 队列 / 失败回执 -------------------------------------------------
  "这一步没有继续：{{reason}}": "This step did not continue: {{reason}}",
  "这一步已暂停：{{reason}}": "This step is paused: {{reason}}",
  "这条对话已经不在了，这一步没有执行。":
    "This conversation no longer exists, so the step was not executed.",
  "这条对话没有关联服务器，这一步没有执行。":
    "This conversation is not bound to a server, so the step was not executed.",
  "这条对话的服务器连接已经重建，这一步停在原地：回到原对话重新确认后再继续。":
    "The server connection was rebuilt. This step is parked — go back to the original conversation and confirm before continuing.",
  "这条对话的服务器连接已断开，这一步停在原地：重新连接后再继续。":
    "The server connection is gone. This step is parked — reconnect before continuing.",
  "回复中断": "Reply interrupted",
  "没有送达": "Not delivered",
  "重发": "Resend",
  "重试": "Retry",
  "正在加载变更…": "Loading changes…",
  "编辑器保存": "Editor saves",
  "文件在服务器上已不存在：历史 Diff 与路径仍保留。":
    "The file no longer exists on the server: the historical diff and path are kept.",
  "知道了": "Got it",
  "加载失败": "Failed to load",
  "变更列表加载失败": "Failed to load the change list",
  "这次对话还没有文件变更：AI 写入、编辑器保存或计划上传后，这里会显示预览与实际差异。":
    "This conversation has no file changes yet: AI writes, editor saves and plan uploads show up here with a preview and the actual diff.",
  "能确定目标、读得到前后内容的改动生成逐行 Diff；其余操作只标注路径。":
    "Changes with a known target and readable before/after content get a line-by-line diff; other operations are listed by path only.",
  "已停止：上面是停止前已经生成的内容。":
    "Stopped: the text above is what was generated before stopping.",
  "这次没有开始：{{reason}}": "This run did not start: {{reason}}",
  "补充给当前任务": "Add to the current task",
  "待发送队列": "Send queue",
  "{{n}} 个附件": "{{n}} attachment(s)",
  "这条消息没有发出：检查连接后可以重试。":
    "This message was not sent. Check the connection and retry.",
  "这条对话的服务器未连接：重新连接后才能发送。":
    "This conversation's server is not connected. Reconnect to send.",

  /* ---- 文件变更审阅 ---- */
  "文件变更": "File changes",
  "查看变更": "View changes",
  "查看实际变更": "View actual changes",
  "打开右栏的文件变更：服务器实际回读的差异":
    "Open file changes in the right pane: the diff read back from the server",
  "拟修改": "Proposed",
  "已写入": "Written",
  "无变化": "No change",
  "写入失败": "Write failed",
  "回读失败": "Read-back failed",
  "已拒绝": "Rejected",
  "已撤回": "Withdrawn",
  "已作废": "Superseded",
  "未采集差异": "Diff not captured",
  "无法对比": "Cannot compare",
  "部分成功": "Partially applied",
  "未执行": "Not applied",
  "暂无变更": "No changes",
  "待确认的变更": "Pending changes",
  "本次运行": "This run",
  "上一轮": "Previous turn",
  "运行 {{id}}": "Run {{id}}",
  "选择运行": "Choose a run",
  "筛选文件…": "Filter files…",
  "按路径筛选文件": "Filter files by path",
  "文件变更视图": "File change views",
  "已更改的文件": "Changed files",
  "选择文件": "Choose a file",
  "{{n}} 个文件": "{{n}} file(s)",
  "多台服务器": "Multiple servers",
  "新文件": "New file",
  "修改已有文件": "Modified file",
  "拟修改：还没有执行": "Proposed — not executed yet",
  "实际变更": "Actual changes",
  "无差异可展示": "No diff to show",
  "复制路径": "Copy path",
  "复制备份路径": "Copy backup path",
  "已复制": "Copied",
  "已备份：{{path}}": "Backed up: {{path}}",
  "计划备份：{{path}}": "Planned backup: {{path}}",
  "在远程文件中打开": "Open in remote files",
  "文件为空": "The file is empty",
  "此路径不是可打开的目录或文件。": "This path is not a directory or file that can be opened.",
  "（无文件路径）": "(no file path)",
  "正在加载差异…": "Loading diff…",
  "没有逐行差异。": "No line-by-line diff.",
  "没有差异。": "No differences.",
  "写入完成，但回读内容与写入前完全一致：没有差异。":
    "The write completed, but the file read back identical to before: no differences.",
  "这次操作没有采集到可比对的正文。": "No comparable content was captured for this operation.",
  "敏感内容已脱敏：Diff 里的 *** 是真实值的替代，不是原文。":
    "Secrets are masked: *** in the diff replaces the real value, it is not the original text.",
  "{{n}} 行未修改": "{{n}} unmodified lines",
  "收起未修改的 {{n}} 行": "Collapse {{n}} unmodified lines",
  "共 {{add}} 行新增、{{del}} 行删除": "{{add}} added, {{del}} removed",
  "改动段": "Diff hunk",
  "未采集": "Not captured",
  "无 Diff": "No diff",
  "没有匹配「{{filter}}」的文件。": "No files match \"{{filter}}\".",
  "没有待确认的变更。": "No pending changes.",
  "这次运行没有可展示的文件变更。": "This run has no file changes to show.",
  "已删除": "Deleted",
  "无净变化": "No net change",
  "本轮无文件净变化": "No net file changes in this run",
  "{{n}} 条未确认": "{{n}} unconfirmed",
  "{{n}} 个无净变化": "{{n}} without net change",
  "另有 {{n}} 个文件原样保存或改回原样，已从列表隐藏；需要核对过程请在步骤历史里查看。":
    "{{n}} more file(s) ended up identical to how they started, so they are hidden here — check the step history to audit them.",
  "这次运行没有产生可确认的文件变化。": "This run produced no confirmable file changes.",
  /* 后端算出来的零行变化原因（没有逐行差异时顶替 +0 -0）。 */
  "新增空文件": "New empty file",
  "删除空文件": "Deleted empty file",
  "二进制已修改（只记录指纹与大小）": "Binary file changed (fingerprint and size only)",
  "敏感内容已变化，差异已隐藏": "Sensitive content changed — the diff is hidden",
  "内容已变化，但没有逐行差异": "Content changed, but there is no line-by-line diff",
  "文件超过 256 KB：只确认了大小，未逐行比较":
    "File exceeds 256 KB: only the size was confirmed, no line-by-line diff",
  "目标是目录：只记录存在状态": "Target is a directory: only its existence is recorded",
  "服务器拒绝读取这个文件（可能无权限）":
    "The server refused to read this file (permission may be missing)",
  "服务器拒绝读取这个文件（可能无权限或不是普通文件）":
    "The server refused to read this file (permission may be missing, or it is not a regular file)",
  "文件超过 256 KB，未抓取正文": "File exceeds 256 KB; the body was not captured",
  "目标是目录，不是文件": "The target is a directory, not a file",
  "回读结果不完整：没有拿到文件正文":
    "Incomplete read-back: the file body was not received",
  "二进制文件，只记录指纹与大小":
    "Binary file: only the fingerprint and size are recorded",
  "已对密码 / 令牌 / 私钥等敏感内容脱敏":
    "Passwords, tokens and private keys were masked",
  "二进制文件：只显示指纹与大小，不做逐行比较":
    "Binary file: only the fingerprint and size are shown; no line-by-line diff",
  "密码 / 令牌等敏感内容已脱敏，Diff 中显示为 ***":
    "Passwords and tokens were masked and appear as *** in the diff",
  "文件类型发生了变化（文件 ↔ 目录）":
    "The file type changed (file ↔ directory)",
  "未采集文件差异：这次操作没有可比对的前后快照":
    "No file diff was captured: this operation had no comparable before/after snapshot",
  "没有可用的写入前快照：无法判断净变化":
    "No usable pre-write snapshot: the net change cannot be determined",
  "最终状态未确认：最后一次回读失败，未用更早的快照代替":
    "Final state unconfirmed: the last read-back failed and an earlier snapshot was not substituted",
  "缺少可信指纹：只确认了文件存在，无法判断内容是否变化":
    "No trusted fingerprint: only the file's existence was confirmed, so content changes cannot be determined",
  "还没有对话：文件变更按对话归属，先开始一条任务。":
    "No conversation yet: file changes belong to a conversation — start a task first.",
  "这次对话还没有文件变更：上传、AI 写入或 shell 改写文件后，这里会显示预览与实际差异。":
    "This conversation has no file changes yet: uploads, AI writes and shell edits show up here with a preview and the actual diff.",
  "能确定目标、读得到前后内容的改动会生成逐行 Diff；其余操作只标注路径。":
    "Changes with a known target and readable before/after content get a line-by-line diff; other operations are listed by path only.",
  "二进制文件：只记录路径，不做逐行比较":
    "Binary file: recorded by path only, no line-by-line diff",
  "服务器未连接：这里展示的是历史快照，可以查看但不能执行。":
    "Server not connected: this is a historical snapshot — readable, but nothing can be executed.",
  "变更内容加载失败（可能已超出保留范围）":
    "Failed to load the change — it may be outside the retention window",
  "文件过大：没有逐行比较，改动的规模见上方状态。":
    "File too large: it was not compared line by line — see the status above for the scale of the change.",
  "原文件在确认前被外部修改：旧预览已作废，已按当前内容生成新的预览，请重新确认。":
    "The original file changed before you confirmed: the old preview is void, a new preview was generated from the current content — please confirm again.",

  /* ---- 审批卡 ---- */
  "已允许 · 已完成": "Allowed · Completed",
  "已允许 · 执行失败": "Allowed · Failed",
  "已允许 · 已跳过": "Allowed · Skipped",
  "已允许 · 正在执行": "Allowed · Running",
  "查看输出": "View output",
  "已拒绝 · 此步骤未执行": "Denied · Step not executed",
  "没有送达服务器：{{reason}}。可以再试一次。":
    "Not delivered to the server: {{reason}}. You can try again.",
  "连接中断": "Connection lost",
  "查看命令与影响": "View command and impact",
  "拒绝执行": "Deny",
  "提交中…": "Submitting…",
  "允许本次": "Allow this time",
  "复制命令": "Copy command",
  "工作目录": "Working directory",
  "实际执行脚本（调试）": "Actual script (debug)",

  /* ---- 输入条 / 模型能力 ---- */
  "该模型未登记上下文档位：请到设置里填上下文窗口":
    "This model has no context budget registered — set its context window in Settings",
  "移除 {{name}}": "Remove {{name}}",
  "该模型未登记能力：请到设置里填上下文窗口与思考强度档位":
    "This model has no capabilities registered — set its context window and reasoning levels in Settings",
  "能力未登记": "Capabilities not registered",

  /* ---- 执行回执 ---- */
  "已请求": "Requested",
  "已成功": "Succeeded",
  "已请求上传 {{n}} 个文件到服务器临时目录":
    "Requested upload of {{n}} files to the server temp directory",
  "上传失败：{{n}} 个文件都没有写成功":
    "Upload failed: none of the {{n}} files were written",
  "已上传 {{n}} 个文件，{{failed}} 个失败":
    "Uploaded {{n}} files, {{failed}} failed",
  "已复用 {{n}} 个文件，{{failed}} 个失败":
    "Reused {{n}} files, {{failed}} failed",
  "已上传 {{n}} 个文件（复用 {{reused}} 个）到服务器临时目录":
    "Uploaded {{n}} files ({{reused}} reused) to the server temp directory",
  "已上传 {{n}} 个文件到服务器临时目录":
    "Uploaded {{n}} files to the server temp directory",
  "已上传 {{n}} 个文件到 {{root}}": "Uploaded {{n}} files to {{root}}",
  "失败 {{n}} 个：{{detail}}": "{{n}} failed: {{detail}}",
  "失败的文件仍只在用户本机，需要的话先修权限/路径再重试。":
    "Failed files remain only on your machine; fix permissions or paths and retry if needed.",
  "文件已按原目录结构落盘，部署时可直接复制，不必重传。":
    "Files are stored with their original directory structure, so deployments can copy them directly instead of re-uploading.",
  "已生成计划": "Plan generated",
  "计划缺少执行所需的信息": "The plan is missing information required to execute",
  "没有可执行的步骤": "No executable steps",
  "{{n}} 个步骤全部通过": "All {{n}} steps passed",
  "{{ok}} 个步骤通过，{{skipped}} 个未执行": "{{ok}} steps passed, {{skipped}} did not run",
  "{{skipped}} 个步骤未执行": "{{skipped}} steps did not run",
  "{{ok}} 个步骤通过，{{failed}} 个失败":
    "{{ok}} steps passed, {{failed}} failed",
  "{{failed}} 个步骤失败": "{{failed}} steps failed",

  /* ---- 计划 / 部署 / 右栏 ---- */
  "有 {{n}} 个任务可以继续：{{list}}。请指明要继续哪一个。":
    "{{n}} tasks can be resumed: {{list}}. Tell me which one to continue.",
  "已允许执行": "Execution allowed",
  "已拒绝执行": "Execution denied",
  "正在执行": "Running",
  "此步骤未执行": "This step was not executed",
  "按附件生成部署计划": "Generate a deployment plan from the attachments",
  "已生成 {{n}} 个步骤，确认前不会改动服务器。":
    "Generated {{n}} steps; nothing changes on the server before you confirm.",
  "目标目录": "Target directory",
  "会话已断开": "Session disconnected",
  "拿不到家目录，无法写入文件":
    "Cannot resolve the home directory, so the file cannot be written",
  "这一步没有可写入的内容（text / data / sourcePath / 本机附件都为空）":
    "This step has no content to write (text / data / sourcePath / local attachment are all empty)",
  "MCP 连接列表还在加载，请稍后再发送。":
    "The MCP connection list is still loading — wait a moment before sending.",
  "MCP 连接列表还在加载，请稍后再恢复任务。":
    "The MCP connection list is still loading — wait a moment before resuming.",
  "MCP 连接读取失败：{{error}}": "Failed to read MCP connections: {{error}}",
  "仅绑定在{{target}}": "Only bound to {{target}}",
  "正在加载 MCP 连接…": "Loading MCP connections…",
  "创建目录失败": "Failed to create the directory",
  "备份失败，已取消覆盖：{{detail}}":
    "Backup failed, overwrite cancelled: {{detail}}",
  "从临时目录复制失败": "Failed to copy from the temp directory",
  "临时目录里没有这个文件，本地也没有可写入的内容":
    "The file is not in the temp directory and there is no local content to write",
  "已写入 {{path}}": "Written to {{path}}",
  "步骤缺少命令": "The step has no command",
  "这一步还没得到你的确认：回复「开始吧」我再执行。":
    "This step is not confirmed yet — reply with the go-ahead and I will run it.",
  "会话已变化，计划已失效。请重新生成计划。":
    "The session changed and the plan is stale. Please regenerate it.",
  "还没有取到家目录，先等待预检完成。":
    "The home directory is not known yet; wait for the preflight to finish.",
  "这条任务属于上一次计划，请重新生成计划后再执行。":
    "This task belongs to the previous plan — regenerate the plan before running it.",
  "部署完成：全部步骤通过。": "Deployment complete: all steps passed.",
  "正在停止…当前步骤结束后不会再继续。":
    "Stopping… nothing else runs after the current step.",
  "正在执行部署计划：已完成 {{n}}/{{total}} 步":
    "Running the deployment plan: {{n}}/{{total}} steps done",
  "正在执行部署计划…": "Running the deployment plan…",
  "影响未知：这一步会改动服务器上的内容。":
    "Impact unknown — this step changes something on the server.",
  "这个附件没有可预览的内容（读取失败或已被清理）。":
    "This attachment has no preview (read failed or it was cleaned up).",
  "右侧真实终端还没有输出可以加入。":
    "The real terminal on the right has no output to add yet.",
  "真实终端最近 {{n}} 行": "Last {{n}} lines of the real terminal",
  "已加入本次对话：{{n}} 行终端输出。":
    "Added to this conversation: {{n}} lines of terminal output.",
  "没有需要上传的附件：已经在服务器上了。":
    "Nothing to upload — the attachments are already on the server.",
  "创建临时目录失败": "Failed to create the temp directory",
  "没有可写入的内容": "No content to write",
  "上传失败：{{reason}}": "Upload failed: {{reason}}",
  "docker ps 失败": "docker ps failed",
  "更新现有服务：{{name}}": "Update the existing service: {{name}}",
  "这个容器没有可写的挂载目录":
    "This container has no writable mounted directory",
  "更新 {{name}}：备份 {{dir}} → 解压 → 替换 → 重启 → 验证":
    "Update {{name}}: back up {{dir}} → extract → replace → restart → verify",
  "先拖入 compose.yaml 或项目文件，再生成计划。":
    "Drop compose.yaml or project files in first, then generate a plan.",
  "用这些附件生成部署计划": "Generate a deployment plan from these attachments",
  "没有找到容器 {{name}}：先说清要更新哪个服务，我再列一遍在跑的容器。":
    "No container named {{name}} — tell me which service to update and I will list the running containers again.",
  "已生成 {{name}} 的更新计划（备份 → 解压 → 替换 → 重启 → 验证）。":
    "Generated an update plan for {{name}} (backup → extract → replace → restart → verify).",
  "已按你的要求生成部署计划。":
    "Generated the deployment plan as requested.",
  "已生成部署计划。": "Deployment plan generated.",
  "右侧真实终端打不开：这条会话的终端通道没有起来，重连服务器再试。":
    "The real terminal on the right cannot open: its channel did not come up. Reconnect the server and try again.",
  "已在右侧真实终端开始监听：{{command}}\n最近输出：\n{{tail}}":
    "Started watching in the real terminal on the right: {{command}}\nRecent output:\n{{tail}}",
  "（暂时没有输出，日志一有内容就会出现在终端里）":
    "(No output yet — it will appear in the terminal as soon as the log has content)",
  "还没有可执行的计划，先说明要做什么。":
    "There is no executable plan yet — describe what you want to do first.",
  "计划还没有得到用户确认：请用一句话请用户回复「开始吧」，不要假设已经执行。":
    "The plan is not confirmed yet: ask the user to reply with the go-ahead in one sentence, and do not assume it ran.",
  "在左栏「设置」里配置默认模型与 API Key。":
    "Configure the default model and API key in Settings in the left rail.",
  "回复「重试」重新执行。": "Reply with retry to run it again.",
  "正在检查服务器连接…": "Checking the server connection…",
  "服务器未连接：重新连接后才能使用手动终端。":
    "Server not connected — reconnect to use the manual terminal.",
  "未连接服务器，请先选择或添加一台服务器后再发送":
    "No server connected — select or add a server before sending",
  "未连接服务器：请先选择或添加一台服务器后再发送。":
    "No server connected: select or add a server before sending.",
  "服务器未连接：请先重新连接服务器后再发送。":
    "Server not connected: reconnect the server before sending.",
  "编辑": "Edit",
  "引用": "Quote",
  "引用回复": "Quoted reply",
  "引用文本": "Quoted text",
  "粘贴文本": "Pasted text",
  "{{n}} 行": "{{n}} lines",
  "移除粘贴文本": "Remove pasted text",
  "展开全文": "Show full text",
  "收起全文": "Collapse text",
  "移除引用": "Remove quote",
  "在浏览器打开": "Open in browser",
  "选择要更新的服务（{{n}} 个候选）":
    "Choose the service to update ({{n}} candidates)",
  "无端口映射": "No port mappings",
  "等待执行": "Waiting to run",
  "终端": "Terminal",
  "计划": "Plan",
  "执行计划": "Execution plan",
  "收起计划": "Collapse plan",
  "步骤 {{n}}": "{{n}} steps",
  "已全部完成": "All steps done",
  "需要确认的前提": "Premises to confirm",
  "执行前提": "Execution prerequisites",
  "已完成 {{done}} / {{total}} 步": "{{done}} / {{total}} steps done",
  "拖动调整宽度；聚焦后可用左右方向键（Shift 加大步长）":
    "Drag to resize; once focused, use the left/right arrows (Shift for bigger steps)",
  "展开视图": "Expand view",
  "收起右栏": "Collapse the sidebar",
  "服务器未连接：可以查看历史，重新连接后才能继续执行。":
    "Server not connected — history is readable, but reconnect to continue running.",
  "真实终端": "Real terminal",
  "把真实终端的最近输出加进这次发送":
    "Add the real terminal's recent output to this send",
  "加入本次对话": "Add to this conversation",
  "读取失败 · 按路径使用": "Read failed · use by path",
  "二进制 · 按路径使用": "Binary · use by path",
  "已读取 · 在服务器上": "Loaded · on the server",
  "待上传": "Pending upload",
  "已选 {{n}} 个，用于本次发送": "{{n}} selected for this send",

  /* ---- 任务状态 / 历史筛选（值在 t() 里） ---- */
  "、": ", ",
  "检查中": "Checking",
  "等待补充信息": "Waiting for more information",
  "验证中": "Verifying",
  "完成": "Done",
  "全部": "All",
  "部署": "Deploy",
  "检测": "Probe",
  "自动化": "Automation",
  "等待用户": "Waiting for you",

  /* ---- 部署计划步骤标题 ---- */
  "上传 Compose 文件": "Upload the Compose file",
  "准备部署目录": "Prepare the deployment directory",
  "拉取镜像": "Pull images",
  "构建镜像": "Build images",
  "启动服务": "Start services",
  "验证容器状态": "Verify container status",
  "检查 ZIP 布局与站点目录": "Check the ZIP layout and site directory",
  "备份当前站点": "Back up the current site",
  "解压并替换静态文件": "Extract and replace the static files",
  "验证站点响应": "Verify the site responds",
  "校验 ZIP 完整性": "Verify ZIP integrity",
  "备份线上目录": "Back up the live directory",
  "解压到暂存目录": "Extract to the staging directory",
  "替换线上目录内容": "Replace the live directory contents",
  "检查容器状态": "Check container status",
  "验证页面": "Verify the page",
  "清理暂存目录": "Clean up the staging directory",
  "上传 {{name}}": "Upload {{name}}",
  "重启服务 {{name}}": "Restart service {{name}}",
  "没有找到 compose.yaml / docker-compose.yml。请先把它拖进来，或告诉我用别的方式部署。":
    "No compose.yaml / docker-compose.yml found. Drop one in first, or tell me to deploy another way.",
  "compose 文件里没有解析到 services，请检查缩进或内容是否完整。":
    "No services were parsed from the compose file — check the indentation and content.",

  /* ---- 文件改动面板（历史快照） ---- */
  "复制差异": "Copy diff",
  "更改所在运行": "Changed in run",
  "清除筛选": "Clear filter",
  "服务器未连接：只展示历史快照":
    "Server not connected — showing a historical snapshot only",
  "这次写入与写入前一致：没有产生改动。若文件此前已被改过，差异在更早那次运行里。":
    "This write matched the file as it already was — nothing changed. If it was edited earlier, the diff is in that earlier run.",

  /* ---- 执行耗时 / 队列 / 确认后收口 ---- */
  "用时 {{duration}}": "Took {{duration}}",
  "{{n}} 秒": "{{n}}s",
  "{{m}} 分 {{s}} 秒": "{{m}}m {{s}}s",
  "{{m}} 分钟": "{{m}} min",
  "{{h}} 小时 {{m}} 分": "{{h}}h {{m}}m",
  "{{h}} 小时": "{{h}}h",
  "待发送 {{n}} 条": "{{n}} queued",
  "已拒绝 · 未执行": "Rejected — not executed",
  "执行中发送方式": "Sending while running",
  "执行中：补充给当前任务": "While running: steer the current task",
  "执行中：任务完成后发送": "While running: queue after this task",
  "任务执行中，新消息怎么处理": "While a task is running, how should new messages be handled?",
  "下一步开始前生效": "Applies before the next step",
  "当前任务结束后按顺序发送": "Sent in order after the current task finishes",
  "Shell 写入（未采集 Diff）": "Shell write (diff not captured)",
  "命令已经执行，但没有采集到逐行差异（shell 直接改写）。":
    "The command ran, but no line-by-line diff was captured (shell edited the file directly).",
  "收起侧栏": "Collapse sidebar",
  "展开任务列表": "Expand task list",
  "收起任务列表": "Collapse task list",
  "任务列表已收起": "Task list collapsed",
  "任务列表已收起，还有 {{n}} 个任务在后台":
    "Task list collapsed — {{n}} more task(s) running in the background",
  "管理": "Manage",
  "设置": "Settings",
  "返回对话": "Back to chat",
  "模型、上下文能力与对话偏好": "Models, context capabilities and chat preferences",
  "上下文窗口上限（Token）": "Context window limit (tokens)",
  "模型真实支持的窗口上限；下面的预算档位不应超过它。":
    "The model's real context window; keep the budgets below within this limit.",
  "可选上下文预算": "Context budgets",
  "输入区「上下文」菜单里可选的预算；应不超过上面的窗口上限":
    "Budgets offered in the composer; keep them within the context window above.",
  "停用": "Disable",
  "启用": "Enable",
  "该模型未登记上下文档位：请到左栏「设置」里填上下文窗口":
    "This model has no declared context budgets — set the context window in Settings in the left rail.",
  "该模型未登记能力：请到左栏「设置」里填上下文窗口与思考强度档位":
    "This model has no declared capabilities — set the context window and reasoning efforts in Settings in the left rail.",

  /* ---- 超能：审批与权限 ---- */
  "已批准": "Approved",
  "{{n}} 个操作 · 已批准，等待执行": "{{n}} actions · approved, waiting to run",
  "只执行查询；写入 / 删除会被拒绝，提权禁用":
    "Queries only; writes / deletes are rejected and sudo is disabled",
  "按需确认": "Ask before changes",
  "查询直接执行；写 / 改 / 删逐条确认":
    "Queries run directly; every write / edit / delete needs confirmation",
  "完全访问": "Full access",
  "写入 / 修改 / 删除直接执行；严重操作仍确认":
    "Writes / edits / deletes run directly; severe operations still ask",
  "管理权限": "Manage permissions",
  "默认值、提权、备份与外部工具": "Defaults, sudo, backups and external tools",
  "执行权限": "Execution permissions",
  "只读直接拒绝写入；按需确认逐条询问；完全访问只对严重操作二次确认。仅作用于超能 Agent 的工具调用。":
    "Read-only rejects writes; Ask confirms each one; Full access only double-checks severe operations. Applies to Extreme Agent tool calls only.",
  "新任务默认值": "Defaults for new tasks",
  "当前任务覆盖": "This task's override",
  "跟随默认": "Follow default",
  "这条对话使用上面的覆盖值；新任务仍使用默认值。":
    "This conversation uses the override above; new tasks keep the defaults.",
  "这条对话当前跟随默认值；改这里会为它单独记住。":
    "This conversation follows the defaults; changing this remembers a value just for it.",
  "外部工具": "External tools",
  "当前会话已启用、已连接且绑定到这台服务器 / 工作区的 MCP 连接。调用仍受上面的权限与审批约束。":
    "MCP connections enabled in this session, connected, and bound to this server / workspace. Calls still follow the permissions and approvals above.",
  "可调用范围：{{mode}}。只读模式下写入型工具会被拦截。":
    "Callable scope: {{mode}}. In read-only mode, write tools are blocked.",
  "管理 MCP": "Manage MCP",
  "当前会话没有可用的外部 MCP 连接。": "No external MCP connections are available in this session.",
  "{{n}} 个工具（{{read}} 只读）": "{{n}} tools ({{read}} read-only)",
  "备份与恢复": "Backups and restore",
  "覆盖超能 Agent 的文件修改与删除；新建文件无需备份。备份失败会取消本次改动并在步骤里说明原因。":
    "Covers the Extreme Agent's file edits and deletions; new files need no backup. A failed backup cancels the change and explains why in the step.",
  "备份保留期限": "Backup retention",
  "当前生效：{{n}} 天，下次备份时清理同目录下过期的本应用备份。":
    "Active: {{n}} days; the next backup prunes expired backups of this app in the same directory.",
  "当前生效：永久保留，不会自动清理。": "Active: kept forever, never pruned automatically.",
  "永久": "Forever",
  "{{n}} 天": "{{n}} days",
  "查看已有备份": "View existing backups",
  "{{n}} 份已验证": "{{n}} verified",
  "只列出当前会话里已确认存在的备份；还原会走 Agent 的权限、审批与变更登记。":
    "Lists only backups confirmed in this session; restoring goes through the Agent's permissions, approvals and change log.",
  "当前会话还没有已登记的备份。": "No backups have been registered in this session yet.",
  "备份：{{path}}": "Backup: {{path}}",
  "应用范围": "Coverage",
  "这一页的权限与备份由 Rust 执行器裁决；未接入的入口保留各自原有确认。":
    "Permissions and backups here are enforced by the Rust executor; entries not wired in keep their own confirmations.",
  "Agent 工具 / 写文件 / 删除 / 服务重启":
    "Agent tools / write file / delete / service restart",
  "已覆盖": "Covered",
  "MCP 工具调用": "MCP tool calls",
  "右栏远程编辑保存 / 删除": "Right-pane remote edit save / delete",
  "保留原有确认": "Keeps its own confirmation",
  "标准模式手工文件操作": "Manual file operations in standard mode",
  "保留原有确认与备份": "Keeps its own confirmation and backup",
  "部署执行器": "Deploy executor",
  "使用部署自己的确认": "Uses the deploy's own confirmation",
  "权限只决定要不要确认，不改变“只查询”任务的只读边界；列出计划本身不授予执行权限。":
    "Permissions only decide whether to ask; they never widen a read-only task. Listing a plan does not grant execution rights.",
  "还原备份": "Restore backup",
  "将用备份覆盖 {{target}}：\n{{backup}}\n\n执行前会按当前权限重新核对版本与目标，成功后记为一条真实文件变更。":
    "The backup will overwrite {{target}}:\n{{backup}}\n\nBefore running, the version and target are re-checked against current permissions; a success is recorded as a real file change.",
  "打开备份文件": "Open backup file",
  "二进制已修改": "Binary file changed",
  "允许提权": "Allow sudo",
  "允许 Agent 执行 sudo；只读模式仍禁用。需要提权的操作按实际影响确认。":
    "Let the Agent run sudo; still disabled in read-only mode. Operations that need elevation are confirmed by their actual impact.",
  "修改或覆盖前备份": "Back up before modify / overwrite",
  "只保护本次会被覆盖 / 修改的文件，在同目录留旧版本（.bls-bak. 标记）；新建文件显示「无需备份」。":
    "Only the files overwritten / modified this time are protected, keeping the old version in the same directory (.bls-bak. marker); new files show “no backup needed”.",
  "删除前备份": "Back up before delete",
  "删除文件时保护该文件，删除目录时保护整个目标目录；目录同步只保护本次会被覆盖 / 删除的具体文件。":
    "Deleting a file protects that file; deleting a directory protects the whole target directory; directory sync protects only the specific files overwritten / deleted this time.",
  "操作权限与备份策略": "Operation permissions and backup policy",

  /* ---- 超能：MCP 菜单 / 市场 / 连接 ---- */
  "核对集群、工作负载与事件": "Confirm cluster, workloads and events",
  "核实当前集群与命名空间，关联工作负载、实例状态和近期事件，指出异常开始时间。": "Confirm cluster and namespace, correlate workloads, instance state and recent events, and identify when anomalies began.",
  "查看版本、工作区和提交差异": "Review revisions, working tree and changes",
  "先确认仓库、分支和未提交变更，比较指定版本并保留本地改动。": "Confirm repository, branch and local changes before comparing revisions. Preserve uncommitted work.",
  "构建部署": "Build and deploy",
  "核实构建产物、发布目标和回滚条件": "Check build artifacts, release targets and rollback options",
  "核实构建方式、制品和目标版本，变更前说明回退条件，发布后验证实际版本和服务健康。": "Check build method, artifact and target version. Explain rollback conditions before changes and verify deployed version and health.",
  "资源分析": "Resource analysis",
  "对比 CPU、内存、磁盘采样": "Compare CPU, memory and disk samples",
  "对比带时间的资源样本，区分瞬时高峰与持续压力。缺少历史样本时说明观察窗口。": "Compare timestamped samples and distinguish spikes from sustained load. Report the observation window.",
  "查看 Cron 和系统定时器": "Review cron jobs and system timers",
  "核实调度来源、执行用户、时区、最近结果与下次触发时间，标注无法确认项。": "Identify scheduler, user, time zone, most recent result and next run. Mark unknowns.",
  "备份恢复": "Backup and recovery",
  "核对备份、差异与恢复结果": "Compare backups and check recovery results",
  "核验备份和目标身份，先展示差异及恢复影响，得到明确恢复授权后再按权限执行，最后回读验证。": "Verify backup and target, show differences and impact, require explicit restoration intent and verify after recovery.",
  "应用诊断": "App diagnostics",
  "关联运行时、服务状态与错误日志": "Correlate runtime, service health and errors",
  "根据实际运行时关联服务、版本、启动方式与近期异常，区分已核实原因和待验证推断。": "Correlate runtime, service, version, startup and errors. Separate verified causes from hypotheses.",
  "性能分析": "Performance analysis",
  "分析延迟、慢查询和资源瓶颈": "Analyze latency, slow queries and bottlenecks",
  "对齐同一时间窗口的耗时、吞吐、已有慢查询统计和资源数据，不根据单点断定原因。": "Align latency, throughput, available slow query statistics and resource samples. Avoid diagnosing from one sample.",
  "仅限服务器": "Only on server",
  "仅限对话": "Only in chat",
  "技能 {{skills}} · MCP {{connections}}": "Skills {{skills}} · MCP {{connections}}",
  "技能与 MCP": "Skills and MCP",
  "全选可用技能": "Select all available",
  "查看{{name}}的详情": "View details for {{name}}",
  "收起{{name}}的详情": "Hide details for {{name}}",
  "收起": "Collapse",
  "技能": "Skills",
  "技能 · {{name}}": "Skill · {{name}}",
  "确认前请核对命令原文和影响范围。": "Review the command and its scope before approving.",
  "命令执行": "Shell",
  "读取文件": "Read file",
  "写入文件": "Write file",
  "列出目录": "List directory",
  "解压文件": "Extract archive",
  "本次写入": "Written this run",
  "相关文件": "Related file",
  "预览文件 {{path}}": "Preview file {{path}}",
  "按写入操作审批，影响范围需人工核对": "Requires write approval. Review the command and its scope.",
  "预期结果为{{result}}": "Expected result is {{result}}",
  "工具 · {{name}}": "Tool · {{name}}",
  "异常连接": "Connections needing attention",
  "外接 MCP": "External MCP",
  "部分技能共用命令工具。勾选只影响工具选择，操作仍受会话权限限制。": "Some skills share command tools. Selections affect tool availability. Session permissions still apply.",
  "未检测到 docker 命令": "Docker CLI not detected",
  "宿主机未检测到 Nginx，仍可排查容器和自定义安装": "No host Nginx detected. Containers and custom installations can still be checked.",
  "未检测到 systemctl 命令": "systemctl not detected",
  "宿主机未检测到数据库客户端，仍可排查容器和服务状态": "No database client detected on the host. Containers and service status can still be checked.",
  "未检测到 dig、getent 或 curl": "No dig, getent or curl command detected",
  "Docker 已检测到，Compose 版本检查未通过": "Docker detected. The Compose version check failed.",
  "已启用但暂不可用": "Enabled but currently unavailable",
  "{{n}} 个工具": "{{n}} tools",
  "可用": "Available",
  "当前服务器不可用": "Unavailable on this server",
  "未测试": "Not tested",
  "未绑定当前服务器": "Not bound to this server",
  "没有启用的工具": "No enabled tools",
  "检测失败": "Check failed",
  "检测中…": "Checking…",
  "检测连接": "Check connections",
  "{{n}} 项异常": "{{n}} need attention",
  "已启用 {{n}} 项": "{{n}} enabled",
  "检查环境…": "Checking environment…",
  "重新检测": "Re-detect",
  "已连接 MCP": "MCP connected",
  "还没有连接。先从市场添加一个，或自定义远程 / 本地服务。":
    "Nothing connected yet — add one from the marketplace, or define a custom remote / local server.",
  "打开 MCP 市场": "Open MCP marketplace",
  "管理连接": "Manage connections",
  "支持": "Supported",
  "客户端测试中": "Being tested",
  "暂不支持": "Not supported yet",
  "编辑 MCP 连接": "Edit MCP connection",
  "添加 {{name}}": "Add {{name}}",
  "自定义 MCP 连接": "Custom MCP connection",
  "官方文档": "Official docs",
  "上游来源": "Upstream source",
  "同一服务可以配多个实例，例如「Grafana · 生产」。":
    "One service can have several instances, e.g. “Grafana · Production”.",
  "必填": "Required",
  "可选": "Optional",
  "服务地址（可修改）": "Server URL (editable)",
  "已按模板预填；实例地址不同或模板变更时以这里为准。":
    "Prefilled from the template; if the instance URL differs or the template changed, this value wins.",
  "启动命令（可修改）": "Launch command (editable)",
  "默认使用目录模板。": "Defaults to the catalog template.",
  "当前目标：{{url}}": "Current target: {{url}}",
  "远程 HTTP": "Remote HTTP",
  "本地进程": "Local process",
  "本地进程（stdio）": "Local process (stdio)",
  "服务地址": "Server URL",
  "Streamable HTTP 的 MCP 端点（http/https）。": "Streamable HTTP MCP endpoint (http/https).",
  "请求 Header": "Request headers",
  "一行一个 KEY=VALUE；令牌写入系统钥匙串，值留空表示保留原值。":
    "One KEY=VALUE per line; tokens go to the system keychain — leave the value empty to keep the current one.",
  "启动命令": "Launch command",
  "例如 npx、uvx 或服务自己的可执行文件。":
    "e.g. npx, uvx or the service's own executable.",
  "参数": "Arguments",
  "一行一个参数。": "One argument per line.",
  "一行一个 KEY=VALUE；值写入系统钥匙串，留空表示保留原值。":
    "One KEY=VALUE per line; values go to the system keychain — leave empty to keep the current value.",
  "绑定范围": "Binding",
  "当前工作区": "This workspace",
  "当前服务器": "This server",
  "全局": "Global",
  "工作区": "Workspace",
  "启用这个连接": "Enable this connection",
  "连接成功后默认勾选": "Enabled by default once connected",
  "已连接 · 发现 {{n}} 个工具（{{ms}} ms）":
    "Connected · {{n}} tools discovered ({{ms}} ms)",
  "连接失败：{{error}}": "Connection failed: {{error}}",
  "请填写 {{label}}": "Please fill in {{label}}",
  "导入 JSON": "Import JSON",
  "自定义添加": "Add custom",
  "市场": "Marketplace",
  "我的连接": "My connections",
  "搜索服务、发布者或用途": "Search services, publishers or use cases",
  "运维精选": "Ops picks",
  "本地维护的清单": "Locally maintained list",
  "没有匹配的服务": "No matching services",
  "添加": "Add",
  "需要授权": "Authorization required",
  "搜索更多": "Search more",
  "官方 MCP Registry": "Official MCP Registry",
  "关键词，例如 postgres、github": "Keywords, e.g. postgres, github",
  "需要本机安装对应的运行环境。": "The required runtime must be installed on this computer.",
  "查看运行环境安装说明": "View runtime installation guide",
  "运行方式：Docker 镜像": "Runs as a Docker image",
  "运行方式：{{runtime}} 自动下载": "Runs with {{runtime}} (automatic download)",
  "本机环境已就绪": "Local runtime ready",
  "本机未安装运行环境": "Local runtime not installed",
  "运行环境不可用或未启动": "Runtime unavailable or not running",
  "运行环境状态未确认": "Runtime status not confirmed",
  "任务中断，子任务未开始": "The task was interrupted before this subtask started",
  "任务中断，子任务结果未知": "The task was interrupted; the subtask result is unknown",
  "子任务累计用量（估算）：输入 {{input}}，输出 {{output}}": "Subtask total (estimated): {{input}} input, {{output}} output",
  "前置子任务未完成，未执行": "Not run because a prerequisite did not complete",
  "{{n}} 个子任务正在进行": "{{n}} subtasks in progress",
  "子任务有未完成项": "Some subtasks did not complete",
  "子任务已停止": "Subtasks stopped",
  "{{n}} 个子任务已完成": "{{n}} subtasks completed",
  "{{n}} 个子任务": "{{n}} subtasks",
  "{{n}} 个子任务 · {{waiting}} 个等待确认": "{{n}} subtasks · {{waiting}} waiting for approval",
  "{{n}} 个子任务 · {{running}} 个运行中": "{{n}} subtasks · {{running}} running",
  "{{n}} 个子任务 · {{failed}} 个失败": "{{n}} subtasks · {{failed}} failed",
  "{{n}} 个子任务 · {{skipped}} 个未执行": "{{n}} subtasks · {{skipped}} not run",
  "{{count}} 个等待确认": "{{count}} waiting for approval",
  "{{count}} 个待执行": "{{count}} queued",
  "{{count}} 个运行中": "{{count}} running",
  "{{count}} 个失败": "{{count}} failed",
  "{{count}} 个未执行": "{{count}} not run",
  "{{count}} 个完成": "{{count}} completed",
  "已允许 · 结果待核实": "Allowed · result needs verification",
  "{{n}} 项操作": "{{n}} operations",
  "{{count}} 项成功": "{{count}} succeeded",
  "{{count}} 项失败": "{{count}} failed",
  "{{count}} 项未执行": "{{count}} not run",
  "{{count}} 项结果待核实": "{{count}} need verification",
  "执行情况": "Execution",
  "等待确认时任务结束，命令没有发出": "The task ended while awaiting approval; the command was not sent",
  "任务结束前没有开始执行，命令没有发出": "This step never started before the task ended; no command was sent",
  "结果来自中断前，需要重新核实": "Result predates the interruption and needs re-verification",
  "Docker 服务未启动": "The Docker service is not running",
  "MCP 进程启动失败": "The MCP process failed to start",
  "Docker 已安装，服务尚未启动": "Docker is installed, but the service is not running",
  "安装后点「重新检测」即可，不需要重启应用：每次检测和启动都会重新读取用户级与系统级 PATH。":
    "After installing, click \"Check again\"; no restart is needed. Every check and launch re-reads the user-level and system-level PATH.",
  "检测命令：{{command}}": "Check command: {{command}}",
  "路径：{{path}}": "Path: {{path}}",
  "版本：{{version}}": "Version: {{version}}",
  " · {{stale}} 个需重新核实": " · {{stale}} need re-verification",
  "子任务服务器": "Subtask server",
  "需重新核实": "Needs re-verification",
  "结果来自中断前，服务器状态可能已变化；使用前请重新核实。":
    "This result predates the interruption and server state may have changed; re-verify before relying on it.",
  "任务中断，子任务结果未知；恢复后先核实服务器状态":
    "The task was interrupted; the subtask result is unknown. Verify server state before resuming.",
  "目标服务器已断开，子任务没有执行":
    "The target server is disconnected; the subtask did not run.",
  "MCP 服务或配置当前不可用，这次调用没有执行（不是权限拒绝）":
    "The MCP service or configuration is currently unavailable; this call did not run (this is not a permission denial).",
  "搜索中…": "Searching…",
  "正在搜索 MCP 服务…": "Searching MCP servers…",
  "没有找到匹配的 MCP 服务，请尝试其他关键词。": "No matching MCP servers found. Try a different search.",
  "搜索": "Search",
  "由 BLS-OPS 现有能力提供": "Provided by BLS-OPS's existing capabilities",
  "当前服务器：{{name}}。勾选后会出现在输入框下栏的 MCP 菜单里。":
    "Current server: {{name}}. Enabled tools appear in the MCP menu under the composer.",
  "可用 · 经由 {{server}}": "Available · via {{server}}",
  "当前连接": "Current connection",
  "需要先连接服务器": "Connect the server first",
  "{{n}} 个实例": "{{n}} instances",
  "正在加载…": "Loading…",
  "还没有 MCP 连接": "No MCP connections yet",
  "从市场添加，或自定义远程 / 本地服务。":
    "Add one from the marketplace, or define a custom remote / local server.",
  "默认勾选": "Enabled by default",
  "绑定：{{scope}}": "Binding: {{scope}}",
  "停用服务": "Disable service",
  "启用服务": "Enable service",
  "测试 / 刷新": "Test / refresh",
  "可用能力": "Available capabilities",
  "{{tools}} 个工具": "{{tools}} tools",
  "{{n}} 个资源": "{{n}} resources",
  "{{n}} 个提示": "{{n}} prompts",
  "资源": "Resources",
  "提示模板": "Prompt templates",
  "配置与能力缓存存本地 SQLite；env / Header 的值存系统钥匙串，界面只显示是否已保存。":
    "Configuration and capability cache live in local SQLite; env / header values live in the system keychain — the UI only shows whether they are saved.",
  "添加连接": "Add connection",
  "连接方式：{{transport}} · 授权：{{auth}}": "Transport: {{transport}} · Auth: {{auth}}",
  "无": "None",
  "当前客户端不支持这个传输方式。": "This client does not support that transport.",
  "已配置的实例": "Configured instances",
  "正在切换任务…": "Switching tasks…",
  "已添加 · 未验证": "Added · Unverified",
  "正在连接服务…": "Connecting…",
  "已连接但无可用工具": "Connected · No tools",
  "工具发现失败": "Tool discovery failed",
  "导入 MCP JSON": "Import MCP JSON",
  "确认添加 {{n}} 个": "Add {{n}}",
  "解析预览": "Preview",
  "将添加这些连接：": "These connections will be added:",
  "粘贴 mcpServers / servers 配置": "Paste a mcpServers / servers config",
  "识别常见的 mcpServers、servers 对象；先预览再确认。":
    "Recognizes common mcpServers / servers objects; preview first, then confirm.",
  "删除 MCP 连接": "Delete MCP connection",
  "删除「{{name}}」？它的工具会从后续任务中移除。":
    "Delete “{{name}}”? Its tools will be removed from future tasks.",
  "未找到 mcpServers / servers 配置": "No mcpServers / servers config found",
  "没有可导入的服务": "No importable services",
  "市场、连接与可用能力": "Marketplace, connections and available capabilities",
  "监控与日志": "Monitoring and logs",
  "容器与集群": "Containers and clusters",
  "云服务与 DNS": "Cloud services and DNS",
  "该服务只提供旧版 SSE 传输，当前客户端暂不支持。":
    "This service only offers the legacy SSE transport, which this client does not support yet.",
  "目录没有提供可用的远程地址或 stdio 启动信息，暂不支持。":
    "The catalog entry has no usable remote URL or stdio launch info, so it is not supported yet.",
  "官方 Registry": "Official Registry",
  "来自官方 MCP Registry": "From the official MCP Registry",
  "访问令牌（如服务要求）": "Access token (if the service requires one)",
  "服务器安全巡检": "Server security review",
  "检查暴露面、账号权限、补丁、异常登录与持久化": "Review exposure, account permissions, patches, unusual logins and persistence",
  "服务器巡检": "Server inspection",
  "查看系统状态、进程、端口与资源": "Inspect system status, processes, ports and resources",
  "通过当前 SSH 连接执行只读命令，适合先了解机器现状。":
    "Runs read-only commands over the current SSH connection — good for a first look at the machine.",
  "读取服务日志与 journal / 容器输出": "Read service logs plus journal / container output",
  "沿用现有日志通道；连接断开时不可用。":
    "Reuses the existing log channel; unavailable while disconnected.",
  "读取、修改、上传与解压文件": "Read, edit, upload and extract files",
  "受任务权限与备份策略约束；只读档会拒绝写入。":
    "Governed by task permissions and the backup policy; read-only rejects writes.",
  "解析域名、检查证书与 HTTP 响应": "Resolve DNS, check certificates and HTTP responses",
  "需要当前服务器能执行 dig / curl 等只读命令。":
    "Requires the server to run read-only commands such as dig / curl.",
  "查看容器、Compose 服务与镜像": "Inspect containers, Compose services and images",
  "检测到 docker 后默认启用；未安装时不可用。":
    "Enabled by default once docker is detected; unavailable when not installed.",
  "Nginx / 站点排查": "Nginx / site troubleshooting",
  "检查站点配置、语法与容器内 Nginx": "Check site config, syntax and Nginx inside containers",
  "支持宿主机和容器中的 Nginx。根据实际部署方式核对站点与配置，操作受当前权限限制。": "Check Nginx sites and configuration on the host or in containers, subject to session permissions.",
  "查看与操作 systemd 服务": "Inspect and control systemd services",
  "检测到 systemctl 后默认启用；重启关键服务仍按严重操作确认。":
    "Enabled by default once systemctl is detected; restarting key services is still confirmed as a severe action.",
  "数据库排查": "Database troubleshooting",
  "连接 MySQL / PostgreSQL / Redis 排查": "Investigate through MySQL / PostgreSQL / Redis",
  "支持宿主机和容器中的 MySQL、MariaDB、PostgreSQL 与 Redis。查询数据库仍需要相应的连接权限。": "Supports MySQL, MariaDB, PostgreSQL and Redis on the host or in containers. Queries still require database access.",
  "环境检测失败，基础技能仍可使用。请重新检测。": "Environment check failed. Basic skills are still available. Try checking again.",
  "下载并连接": "Download and connect",
  "下载与连接": "Downloads and connections",
  "搜索过于频繁，请稍后重试。": "Too many searches. Try again shortly.",
  "搜索超时，请检查网络后重试。": "Search timed out. Check your connection and try again.",
  "MCP 市场暂时不可用，请稍后重试。": "The MCP marketplace is temporarily unavailable. Try again shortly.",
  "暂时无法搜索 MCP 市场，请检查网络后重试。": "Could not search the MCP marketplace. Check your connection and try again.",
  "本页没有适配当前客户端的 MCP 服务。": "No compatible MCP servers on this page.",
  "请输入至少 3 个字符，或留空浏览全部服务。": "Enter at least 3 characters or leave blank to browse all services.",
  "配置授权": "Configure access",
  "请检查服务地址": "Check the server URL",
  "访问令牌（Bearer）": "Access token (Bearer)",
  "请使用该服务签发的令牌。保存后将重新测试连接。": "Use a token issued by this service. The connection will be tested after saving.",
  "如需自定义请求头，请编辑连接。仅支持网页登录的服务暂时无法在此授权。": "Edit the connection to set custom headers. Services that require browser sign-in alone cannot be authorized here.",
  "请在编辑连接中确认 HTTPS 服务地址。": "Edit the connection to check the HTTPS server URL.",
  "查看服务文档": "View service documentation",
  "授权信息保存失败，请检查系统钥匙串后重试。": "Could not save authorization. Check your system credential store and try again.",
  "下载并连接中…": "Downloading / connecting…",
  "{{count}} 项进行中": "{{count}} in progress",
  "{{count}} 项需处理": "{{count}} need attention",
  "清除已结束记录": "Clear finished items",
  "将在本机运行": "Runs locally",
  "首次连接会在本机下载并运行此服务，请确认来源可信。": "The first connection downloads and runs this service locally. Check that you trust the source.",
  "重新检测运行环境": "Check runtimes again",
  "上次发现的工具": "Previously discovered tools",
  "镜像拉取失败": "Image download failed",
  "包或版本不可用": "Package or version unavailable",
  "正在保存连接…": "Saving connections…",
  "正在连接本地服务，首次运行可能需要下载依赖或镜像。": "Connecting locally. The first run may download packages or images.",

  /* ---- 超能：检查项 / 部署计划 / 环境提示 ---- */
  "条件未满足": "Precondition not met",
  "无权限": "No permission",
  "无法验证": "Cannot verify",
  "不适用": "Not applicable",
  "已在监听": "Already listening",
  "未被占用": "Free",
  "读不到 df 输出": "Could not read df output",
  "没有可读取的证书（可能还没配 HTTPS）":
    "No readable certificate (HTTPS probably not configured yet)",
  "请求没有返回": "The request returned nothing",
  "续签证书": "Renew the certificate",
  "把 A 记录改为本机地址，或确认应部署到记录指向的那台机器":
    "Point the A record at this machine, or confirm you should deploy to the host it resolves to",
  "为这个域名添加 A 记录": "Add an A record for this domain",
  "确认占用它的服务是否可以停止，或改用其他端口":
    "Check whether the service holding it can stop, or use another port",
  "换一个有写权限的目录，或用提权账号执行":
    "Use a writable directory, or run with an elevated account",
  "清理磁盘或更换部署目录": "Free up disk space or choose another deploy directory",
  "为这个域名重新签发证书，或改用已覆盖的域名":
    "Reissue a certificate for this domain, or use a covered domain",
  "确认上游服务是否在运行、监听端口与路径是否正确":
    "Check whether the upstream service runs and whether its port and path are correct",
  "compose 里有 build 段，需要在服务器上构建（会下载依赖，耗时较长）":
    "The compose file has a build section, so it must build on the server (downloads dependencies, takes a while)",
  "读取 compose 项目里每个容器的实际状态，非 running 即视为失败":
    "Read the real state of every container in the compose project; anything not running counts as failure",
  "没有读到任何容器状态": "No container state was read",
  "没有读到 HTTP 状态码": "No HTTP status code was read",
  "本机带 Host: {{domain}} 请求首页，只看 HTTP 状态":
    "Requests the home page from this machine with Host: {{domain}}; only the HTTP status is checked",
  "（未指定域名）": "(no domain specified)",
  "没有健康检查，退化为确认容器在 running":
    "No health check is defined, so it falls back to confirming the container is running",
  "正在分析": "Analyzing",
  "上次运行已中断：最后一步是否生效需要先在服务器上核对。":
    "The previous run was interrupted: check on the server whether the last step took effect.",
  "未找到上游": "Upstream not found",
  "未找到目录": "Directory not found",
  "上传附件到服务器临时目录": "Upload attachments to a temporary directory on the server",
  "域名已指向本机，可以在本机验证公网入口":
    "The domain already points at this machine — the public entry can be verified locally",
  "域名指向别的主机 —— 改动前先确认目标机器，否则改完也访问不到":
    "The domain points at another host — confirm the target machine first, or the change will not be reachable",
  "域名当前解析不到，部署完成后也无法通过域名访问":
    "The domain does not resolve right now, so it will not be reachable after deployment either",
  "缺少本机对外地址，无法判断域名是否指向本机":
    "No public address for this machine, so we cannot tell whether the domain points here",
  "实测可用工具：（未探测到，或探测未执行）":
    "Available tools (measured): (none detected, or the probe did not run)",
  "无记录": "No record",
  "已运行": "Uptime",
  "新任务继承；MAX 仍会触发强制计划。切换模型时按模型实际支持的档位校验。":
    "New tasks inherit these; MAX still forces a plan. When switching models, the tier is validated against what the model actually supports.",
  "管理 MCP 连接": "Manage MCP connections",
  "待确认通知可以直接允许或拒绝，与聊天审批卡共用同一个审批 ID。":
    "Approval notifications can allow or deny directly, sharing the same approval ID as the chat approval card.",
  "通过 macOS 系统通知提醒，回到应用即可允许或拒绝。":
    "Notifies via macOS Notification Center; return to the app to allow or deny.",

  /* ---- 超能：设置页 ---- */
  "模型与供应商": "Models and providers",
  "这里是超能模式的模型默认与能力来源；普通模式不再单独提供入口，但仍读取同一份配置。":
    "This is where Extreme mode gets its model defaults and capabilities; standard mode no longer has its own entry but reads the same configuration.",
  "对话与上下文": "Conversation and context",
  "默认值用于新任务；当前会话可在输入框底栏覆盖，下面会显示实际生效值。":
    "Defaults apply to new tasks; the current conversation can override them from the composer, and the effective value is shown below.",
  "默认上下文范围": "Default context scope",
  "当前会话含本任务历史、工具结果与已纳入的附件；仅本条只带这句话；自选只带勾选材料。":
    "Conversation includes this task's history, tool results and included attachments; This message sends only the sentence itself; Picked sends only the selected material.",
  "发送前自选": "Pick before sending",
  "默认回复详略": "Default reply detail",
  "只影响回答的写法；命令、路径、日志与错误原文保持可复制。":
    "Affects wording only; commands, paths, logs and raw errors stay copyable.",
  "默认回复语言": "Default reply language",
  "跟随输入使用界面语言；固定语言会覆盖界面语言，仅影响回答正文。":
    "Follow input uses the UI language; a fixed language overrides it for reply bodies only.",
  "跟随输入": "Follow input",
  "中文": "Chinese",
  "英文": "English",
  "模型、对话、执行、通知与界面偏好":
    "Model, conversation, execution, notifications and interface preferences",
  "默认思考强度": "Default reasoning effort",
  "默认上下文预算": "Default context budget",
  "只影响本轮带入多少内容；模型窗口与最大输出仍由后端按模型能力校验。":
    "Only controls how much content is included this round; the model window and max output are still validated by the backend against model capabilities.",
  "当前会话覆盖": "This conversation's override",
  "输入框底栏与此处共用": "Shared with the composer",
  "当前没有打开的对话": "No conversation open",
  "回复详略": "Reply detail",
  "思考 / 预算": "Reasoning / budget",
  "未配置": "Not configured",
  "恢复默认": "Reset to default",
  "点击输入框的上下文用量可查看历史、附件、工具结果与裁剪情况；当前上下文和任务累计分别统计。":
    "Click the context usage in the composer to see history, attachments, tool results and trimming; current context and task totals are counted separately.",
  "执行与计划": "Execution and plan",
  "计划卡显隐与工具详情默认展开只影响界面；权限与审批仍在「权限」页。":
    "Plan-card visibility and tool-detail expansion are display-only; permissions and approvals live on the Permissions page.",
  "计划卡": "Plan card",
  "「生成后展开」只在第一份计划出现时展开一次；手动收起后进度更新不再抢焦点。":
    "“Expand on generation” expands once when the first plan appears; after you collapse it, progress updates no longer steal focus.",
  "生成后展开": "Expand on generation",
  "默认收起": "Collapsed by default",
  "工具详情": "Tool details",
  "普通命令行的默认展开状态；当前对话里手动展开优先，失败原因和待确认操作始终可见。":
    "Default expansion for ordinary command rows; manual expansion in the current conversation wins, and failure reasons plus pending approvals are always visible.",
  "默认折叠": "Collapsed by default",
  "默认展开": "Expanded by default",
  "执行前说明": "Note before running",
  "每组操作开始前保留一句简短说明；相同目的连续命令共用一次，目的改变时再补。":
    "Keep one short note before each group of operations; consecutive commands with the same goal share it, and a new one appears when the goal changes.",
  "始终开启": "Always on",
  "管理权限与备份": "Manage permissions and backups",
  "通知": "Notifications",
  "只在主窗口最小化、隐藏或收进托盘时发桌面通知；主窗口可见时只在会话里显示状态。重进与历史恢复不补发。":
    "Desktop notifications fire only while the main window is minimized, hidden or in the tray; when it is visible, status stays in the conversation. Re-entering or restoring history does not resend them.",
  "已发送": "Sent",
  "已排队": "Queued",
  "已补充": "Follow-up sent",
  "已允许": "Approved",
  "已回复": "Replied",
  "等待回答": "Waiting for your answer",
  "发送失败": "Send failed",
  "操作提示音": "Interaction sounds",
  "全部操作提示音": "All interaction sounds",
  "仅重要提醒": "Important events only",
  "提示音音量": "Sound volume",
  "试听": "Preview sounds",
  "试听{{sound}}提示音": "Preview sound for {{sound}}",
  "前台操作提示音和后台桌面通知可分别设置。切换对话或恢复历史时不会重复提醒。": "In-app sounds and background notifications are independent. Switching chats or restoring history will not replay alerts.",
  "仅在当前对话播放。重要提醒包括任务结果、等待确认和提问，连续命令不逐条响铃。": "Sounds play only in the current chat. Important events include results, approvals and questions. Individual commands stay silent.",
  "只调整应用内提示音，不改变系统音量。": "Adjusts in-app sounds only. System volume stays unchanged.",
  "当前无法播放提示音，文字提示仍然可用。": "Audio is unavailable. Visual feedback remains on.",
  "后台通知": "Background notifications",
  "总开关；关闭后三类通知都不发。":
    "Master switch; turning it off disables all three notification types.",
  "等待确认": "Waiting for approval",
  "等待确认执行": "Waiting for approval to run",
  "任务完成": "Task finished",
  "点击通知回到对应任务。": "Clicking the notification returns to that task.",
  "任务失败": "Task failed",
  "点击通知回到失败的任务与真实错误。":
    "Clicking the notification returns to the failed task and the real error.",
  "界面与动效": "Interface and motion",
  "浅色外观": "Light appearance",
  "仅在超能模式使用浅色主题时生效。": "Applies to Extreme Mode when the light theme is active.",
  "护眼": "Eye comfort",
  "渐变": "Gradient",
  "跟随最新回复": "Follow the latest reply",
  "在底部时平滑跟随；向上阅读时暂停，点「回到底部」恢复。":
    "Smoothly follows while at the bottom; pauses when you scroll up, resumes with “Back to bottom”.",
  "新任务右侧工作区": "Right pane for new tasks",
  "只决定新建任务的默认展开；已有会话仍保留自己的标签、宽度与展开状态。":
    "Only sets the default for new tasks; existing conversations keep their own tabs, width and expansion state.",
  "动效": "Motion",
  "跟随系统会尊重系统的减弱动效偏好；减弱后只压缩时长，不改变结果。":
    "Follow system respects the OS reduced-motion preference; reduced only shortens durations, never changes results.",
  "跟随系统": "Follow system",
  "正常动效": "Normal motion",
  "跟随系统会尊重系统的减弱动效偏好；选择正常动效可在应用内恢复加载动画。":
    "Follow system respects your reduced motion preference; choose normal motion to restore loading animations in the app.",
  "减弱动效": "Reduced motion",
  "默认值只影响之后新建的任务；当前会话可用上面的「恢复默认」逐项切换。模型与连接测试仍需保存成功后才生效。":
    "Defaults only affect tasks created afterwards; use “Reset to default” above to switch individual items for the current conversation. Models and connection tests take effect only after a successful save.",
  "实际请求：{{endpoint}}": "Actual request: {{endpoint}}",
  "上下文与输出": "Context and output",
  "思考能力": "Reasoning capabilities",
  "上下文 {{window}} · 输出上限 {{output}}": "Context {{window}} · output limit {{output}}",

  /* ---- 超能：桌面通知 / 预览里仍会漏中文的 key ---- */
  "正在提交…": "Submitting…",
  "确认没有送达": "The approval did not reach the app",
  "超能模式 · 已处理": "Extreme mode · Handled",
  "超能模式 · 需要确认": "Extreme mode · Needs approval",
  "本地文件（未上传）": "Local file (not uploaded)",
  "没有可预览的来源": "Nothing to preview",
  "后续计划：补齐该引擎的真实驱动后，这张表会逐项变为「支持」，届时才开放连接与查询。":
    "Next: once this engine has a real driver, the table below turns “Supported” item by item — only then are connections and queries enabled.",
  "删除不可撤销。这不是事务：多个键会逐条删除，中途失败的部分不会回滚。":
    "Deletion cannot be undone. This is not a transaction: keys are deleted one by one and a mid-way failure is not rolled back.",

  /* ---- 超能：权限模式的整段说明（权限页三张卡片直接展示） ---- */
  "只读：只执行查询；写入、修改、删除会被直接拒绝，不产生确认。sudo 禁用。":
    "Read-only: queries only. Writes, edits and deletes are rejected outright with no confirmation, and sudo is disabled.",
  "按需确认：查询直接执行；命令确实要写文件、改配置、改服务或删数据时，逐条请你确认。sudo 需确认。":
    "Ask before changes: queries run directly; when a command really writes files, changes config or services, or deletes data, you are asked one by one. sudo needs confirmation.",
  "完全访问：你明确要求的写入、修改与删除（含 sudo、服务重启）直接执行；严重操作（改 SSH / 防火墙 / 磁盘 / 删系统目录等）仍会确认。备份按权限页的策略执行，备份文件带 .bls-bak. 标记。":
    "Full access: writes, edits and deletes you explicitly asked for (including sudo and service restarts) run directly; severe operations (SSH / firewall / disk / deleting system directories) still ask. Backups follow the policy on the Permissions page and carry the .bls-bak. marker.",

  /* ---- 超能：未执行原因 / 失败摘要 / 通知（用户能行动的那一层） ---- */
  "{{count}} 次命令未执行（展开查看原因）":
    "{{count}} command(s) not executed (expand for the reason)",
  "查看诊断（{{count}} 项调整）": "View diagnostics ({{count}} adjustments)",
  "子任务用量（估算）": "Subtask usage (estimated)",
  "输入 {{input}}，输出 {{output}}": "Input {{input}}, output {{output}}",
  "诊断详情": "Diagnostic details",
  "{{count}} 次操作失败（展开查看原因）":
    "{{count}} operation(s) failed (expand for the reason)",
  "Work 模式在执行前退回了这一步，命令没有发到服务器":
    "Work mode sent this step back for adjustment before running it; the command never reached the server",
  "当前是只读模式，写操作没有执行":
    "Read-only mode is on, so the write did not run",
  "这次只做查询，写操作没有执行":
    "This task is query-only, so the write did not run",
  "你拒绝了这个操作，没有执行":
    "You rejected this operation; it did not run",
  "等待确认超时，没有执行": "The approval timed out, so it did not run",
  "任务已停止，没有执行": "The task was stopped, so it did not run",
  "这一步需要提权（sudo），当前未允许，没有执行":
    "This step needs sudo, which is not allowed right now; it did not run",
  "权限或授权不足，没有执行": "Permissions or authorization are insufficient; it did not run",
  "已按你补充的新要求撤回，没有执行":
    "Withdrawn per your new requirement; it did not run",
  "确认期间文件被改动，这次写入没有执行":
    "The file changed during approval, so this write did not run",
  "同一操作已连续失败两次，没有再重试":
    "The same operation failed twice in a row; it was not retried",
  "上一处写入结果未知，先核对再继续":
    "The previous write has an unknown result; verify it before continuing",
  "这一步失败": "This step failed",
  "关闭通知": "Dismiss notification",
  "还有任务在后台运行": "Tasks are still running in the background",
  "{{count}} 个任务尚未完成，收起窗口不会中断它们。":
    "{{count}} task(s) have not finished; hiding the window does not interrupt them.",
  "任务已执行完成，点击回到超能模式查看结果。":
    "The task finished. Click to return to Super Mode and review the result.",
  "任务执行失败，点击回到超能模式查看详情。":
    "The task failed. Click to return to Super Mode for details.",
  "服务器：{{server}}": "Server: {{server}}",
  "刚刚": "Just now",

  /* ---- 超能：任务卡 / 历史记录的进度说法（纯 TS 模块里也会用到） ---- */
  "查询": "Query",
  "构建": "Build",
  "卡在「{{title}}」": "Stopped at \"{{title}}\"",
  "{{done}}/{{total}} 步完成": "{{done}}/{{total}} steps done",
  "{{n}} 次未执行": "{{n}} not executed",

  /* ---- 超能：Codex 式交互、队列补充与上下文快捷操作 ---- */
  "查看文件变更": "View file changes",
  "打开右侧文件变更与 Diff 面板": "Open the file changes and diff panel on the right",
  "调整只读 / 确认 / 完全访问与备份策略": "Configure read-only, approval, full-access and backup policies",
  "配置技能与外部工具": "Configure skills and external tools",
  "清空当前会话消息，重新开始上下文": "Clear messages in this conversation to start with fresh context",
  "开启一条全新上下文的对话": "Start a new conversation with clean context",
  "自选模式未勾选材料：本次仅发送输入的文字": "Selected context has no materials: only your typed message will be sent",
  "Enter 补充给当前任务 · Alt+Enter 加入队列": "Enter to steer the running task · Alt+Enter to queue",
  "Enter 加入队列 · Alt+Enter 立即补充": "Enter to queue · Alt+Enter to steer now",
  "补充": "Steer",
  "补充对话": "Steer",
  "补充并发送": "Steer & send",
  "正在处理…": "Working…",
  "已发送，等待当前步骤结束…": "Sent; waiting for the current step to finish…",
  "正在提交补充…": "Submitting instructions…",
  "已补充给当前任务，等待当前步骤结束…": "Instructions sent to the current task. Waiting for its current step to finish…",
  "已排队，任务「{{task}}」结束后自动发送": "Queued. Sends automatically when “{{task}}” finishes.",
  "已排队，当前任务结束后自动发送": "Queued. Sends automatically when the current task finishes.",
  "已排队，等待按顺序发送": "Queued. Waiting to send in order.",
  "跳到待确认操作": "Go to pending approval",
  "待补充": "Needs input",
  "已应用，正在处理…": "Applied; working on it…",
  "任务已结束，这条补充没有生效：请重新发送。":
    "The task has ended and this follow-up was not applied. Please send it again.",
  "排队": "Queue",
  "已压缩": "Compacted",
  "恢复当前会话上下文": "Use full conversation context",
  "仅带本条发送": "Send this message only",
  "新开干净上下文": "New clean thread",
  "立即补充": "Steer",
  "立即补充给当前任务": "Steer running task now",

  /* ---- 超能：结构化服务列表与右侧服务详情 ---- */
  "服务详情": "Service details",
  "Nginx 实例": "Nginx instance",
  "Nginx 站点": "Nginx site",
  "其他服务": "Other service",
  "进程 · 待确认": "Process · Unconfirmed",
  "二进制 · 待确认": "Binary · Unconfirmed",
  "脚本 · 待确认": "Script · Unconfirmed",
  "检查": "Check",
  "检查中…": "Checking…",
  "检查完成": "Check completed",
  "检查失败": "Check failed",
  "检查请求未能发出": "The check request could not be sent",
  "只读检查服务器「{{server}}」上的服务「{{name}}」：确认其实际运行方式、加载的配置文件路径、监听端口与日志位置，并用结构化服务卡片更新结果；不要修改任何配置或运行状态。":
    "Read-only check of service “{{name}}” on server “{{server}}”: confirm how it is managed, its loaded config paths, listening ports and log location, then update the structured service card with the results; do not modify any configuration or runtime state.",
  "运行状态待确认": "Runtime state pending confirmation",
  "重启中…": "Restarting…",
  "重启命令：已执行": "Restart command: executed",
  "重启命令：执行失败": "Restart command: failed",
  "执行结果：待核实": "Execution result: unverified",
  "状态核查：{{status}}": "Post-restart check: {{status}}",
  "状态核查：未完成": "Post-restart check: not completed",
  "重启目标待确认，请先检查": "Restart target is not confirmed yet; run Check first",
  "连接已断开，请先连接服务器": "Disconnected; connect to the server first",
  "配置路径": "Config path",
  "日志入口": "Log access",
  "可查看": "Available",
  "未获取": "Not available",
  "核查证据": "Verification evidence",
  "运行方式": "Runtime",
  "验证来源": "Evidence",
  "已核验配置": "Verified config",
  "已记录路径": "Recorded path",
  "通过通用工具发现的服务，可在核实管理方式后执行操作":
    "Service discovered via general tools; confirm how it is managed before taking actions",
  "尚未确认配置文件路径，可点击「检查」继续调查":
    "Config file path not confirmed yet; click “Check” to investigate further",
  "重启": "Restart",
  "停止": "Stop",
  "启动": "Start",
  "重载配置": "Reload config",
  "校验配置": "Test config",
  "查看配置": "View config",
  "查看日志": "View logs",
  "核验中…": "Verifying…",
  "结果待核实": "Needs verification",
  "已批准，等待执行": "Approved, waiting to run",
  "结果待核实：尚未收到服务器的执行结果。": "Unverified: the server has not reported an execution result.",
  "显示完整输出": "Show full output",
  "收起长输出": "Collapse long output",
  "只读模式受限": "Restricted in read-only mode",
  "连接已断开": "Disconnected",
  "历史记录需先重新核验": "Re-verify historical record first",
  "当前不可操作": "Action unavailable",
  "服务器未连接，无法重新核验。": "Server is disconnected; unable to re-verify.",
  "已核验当前状态": "Current status verified",
  "重新核验失败": "Re-verification failed",
  "执行结果未知，请复查状态": "Execution result unknown; please check status",
  "操作准备失败": "Failed to prepare action",
  "只读模式": "Read-only",
  "类型": "Type",
  "简要信息": "Summary",
  "操作": "Actions",
  "重新核验": "Re-verify",
  "更多操作": "More actions",
  "未读取": "Not read",
  "不可用": "Unavailable",
  "已脱敏": "Redacted",
  "打开文件": "Open file",
  "加载服务详情失败": "Failed to load service details",
  "在对话中的服务列表里点击「详情」，即可在此查看服务状态与脱敏配置。":
    "Click “Details” on any service in the conversation to inspect its status and redacted config here.",
  "所属服务器": "Server",
  "刷新详情": "Refresh details",
  "正在读取服务详情…": "Loading service details…",
  // 服务详情 / 列表里由 Rust 生成的固定标题、字段名与空状态说明。
  "概览": "Overview",
  "端口": "Ports",
  "挂载": "Mounts",
  "配置": "Configuration",
  "依赖": "Dependencies",
  "资源类型": "Resource type",
  "命名空间": "Namespace",
  "资源名称": "Resource name",
  "集群上下文": "Cluster context",
  "阶段": "Phase",
  "副本状态": "Replicas",
  "创建时间": "Created at",
  "镜像": "Image",
  "容器名称": "Container name",
  "容器 ID": "Container ID",
  "重启策略": "Restart policy",
  "健康检查": "Health check",
  "来源": "Source",
  "Compose 配置": "Compose config",
  "Compose 项目": "Compose project",
  "服务名": "Service name",
  "项目目录": "Project directory",
  "说明": "Description",
  "开机自启": "Start on boot",
  "主进程 PID": "Main PID",
  "Unit 定义文件": "Unit file",
  "Drop-in 覆写": "Drop-in override",
  "主配置": "Main config",
  "站点名称": "Site name",
  "域名": "Domain",
  "托管方式": "Managed by",
  "站点状态": "Site status",
  "监听端口": "Listen ports",
  "标识": "Identifier",
  "未声明容器端口": "No container port declared",
  "无卷挂载": "No volume mounts",
  "环境变量与 Secret 已按安全策略隐藏，未读取额外配置":
    "Environment variables and Secrets are hidden by policy; no extra configuration was read",
  "未暴露宿主机端口": "No host ports exposed",
  "无卷或绑定挂载": "No volumes or bind mounts",
  "安全摘要已隐藏环境变量与启动命令；可查看挂载路径中的配置文件":
    "The safe summary hides environment variables and the start command; open config files under the mounted paths",
  "无现成服务适配能力，仅提供只读概览":
    "No ready-made adapter for this service; read-only overview only",
  "该服务类型暂无结构化配置读取适配器":
    "No structured configuration reader for this service type yet",
  "未声明": "Not declared",
  "解析 Kubernetes 资源详情失败：{{error}}":
    "Failed to parse the Kubernetes resource details: {{error}}",
  "未知": "Unknown",
  "未运行": "Not running",
  "已启用": "Enabled",
  "未启用": "Disabled",
  "容器内部": "Inside container",
  "仅容器内部暴露": "Container-internal only",
  "语法正常": "Syntax OK",
  "存在语法错误": "Syntax error",
  "重启中": "Restarting",
  "降级": "Degraded",
  "由 {{manager}} 管理": "Managed by {{manager}}",
  "{{n}} 个站点配置 · {{path}}": "{{n}} site configs · {{path}}",
  "镜像 ({{name}})": "Image ({{name}})",
  "站点配置 ({{name}})": "Site config ({{name}})",
  "恢复与备份": "Backup & restore",
  "选择对话…": "Choose conversations…",
  "导出对话…": "Export conversations…",
  "对话同步失败，未导出备份。请检查存储状态后重试。": "Could not sync conversations, so the backup was not exported. Check storage and try again.",
  "打包为带完整性校验的 .blschat 文件。对话中输入的敏感信息可能包含在备份中，请妥善保管。": "Export a .blschat backup with an integrity check. It may include sensitive information from conversations; keep it safe.",
  "选择要备份的对话。备份可能包含对话中的敏感信息，请妥善保管。": "Choose conversations to back up. The backup may contain sensitive information from conversations; keep it safe.",
  "选择要导出的对话": "Choose conversations to export",
  "选择一个或多个对话，导出为不包含密码和私钥的备份文件。": "Select one or more conversations to export to a backup without passwords or private keys.",
  "新任务继承；AI 根据任务复杂度决定是否制定计划。切换模型时按模型实际支持的档位校验。": "New tasks inherit these settings. The AI decides whether to plan based on task complexity. Available effort levels depend on the model.",
  "已选 {{n}} / {{total}}": "{{n}} of {{total}} selected",
  "全选": "Select all",
  "取消全选": "Clear selection",
  "导出选中（{{n}}）": "Export selected ({{n}})",
  "新对话": "New conversation",
  "点击文件直达右侧 Diff": "Click a file to open its diff on the right",
  "打开全部 Diff": "Open all diffs",
  "全部变更": "All changes",
  "删除任务记录失败：{{msg}}": "Failed to delete the task record: {{msg}}",
  "保存任务名称失败：{{msg}}": "Failed to save the task name: {{msg}}",
  "正在上传附件（{{names}}），上传完成后将自动发送…": "Uploading attachments ({{names}}); they will be sent automatically once the upload finishes…",
  "{{size}} 可用": "{{size}} available",
  "复制输出": "Copy output",
  "复制错误输出": "Copy error output",
  "任务说明": "Task description",
  "任务列表": "Task list",
  "队列消息": "Queued messages",
  "导出": "Export",
  "导入": "Import",
  "导出对话": "Export conversations",
  "打包为压缩且带完整性校验的 .blschat 文件，体积小、不易损坏；不含任何密码或私钥。":
    "Save conversations into a compressed, SHA-256 verified .blschat archive. Compact, corruption-resistant, and contains no passwords or private keys.",
  "导出当前对话": "Export current",
  "导出全部对话": "Export all",
  "导出中…": "Exporting…",
  "导入对话": "Import conversations",
  "校验 .blschat 文件并预览内容，导入时自动为所有对话与任务分配全新 ID（按新增保存，不覆盖已有记录）。":
    "Verify and preview a .blschat archive. All imported conversations and tasks receive brand-new IDs as new entries without overwriting existing records.",
  "导入…": "Import…",
  "导入中…": "Importing…",
  "确认导入（新增）": "Import as new",
  "导入将以新增方式保存，所有对话与关联任务均会重新分配全新 ID，不会覆盖或影响现有记录。":
    "Conversations will be added as new entries with freshly allocated IDs for every conversation and task. Existing records are untouched.",
  "已导出 {{workspaces}} 条对话（{{messages}} 条消息、{{tasks}} 条任务，{{size}}）至 {{path}}":
    "Exported {{workspaces}} conversations ({{messages}} messages, {{tasks}} tasks, {{size}}) to {{path}}",
  "已导入 {{workspaces}} 条对话（{{messages}} 条消息、{{tasks}} 条任务），已重新分配全新 ID 并保留现有记录。":
    "Imported {{workspaces}} conversations ({{messages}} messages, {{tasks}} tasks) with fresh IDs while keeping existing records.",
  "来自 {{path}} · 版本 {{version}} · {{size}}": "From {{path}} · v{{version}} · {{size}}",
  "{{workspaces}} 条对话 · {{messages}} 条消息 · {{tasks}} 条任务":
    "{{workspaces}} conversations · {{messages}} messages · {{tasks}} tasks",
  "{{n}} 条消息": "{{n}} messages",
  "其余 {{n}} 条对话": "{{n}} more conversations",
  "BLS-OPS 对话备份": "BLS-OPS Chat Archive",
  "编辑排队消息": "Edit queued message",
  "变更文件": "Changed files",
  "正在上传附件，上传完成后将自动发送；你也可以先切换到其他对话操作。":
    "Uploading attachments; they will be sent automatically when finished. You can switch to another conversation in the meantime.",
  "复制配置内容": "Copy config",
  "操作已完成": "Action completed",
  "已取消执行": "Execution cancelled",
  "操作执行失败": "Action failed",
  "搜索服务名或摘要…": "Search service name or summary…",
  "搜索服务": "Search services",
  "清除搜索": "Clear search",
  "异常/停止": "Unhealthy / stopped",
  "没有匹配当前筛选条件的服务": "No services match the current filter",
  "取消置顶": "Unpin",
  "置顶对话": "Pin conversation",
  "复制任务名称": "Copy task name",
  "在此服务器新建任务": "New task on this server",
  "查看历史与产物": "View history and artifacts",
  "任务状态筛选": "Filter by task status",
  "待关注": "Needs attention",
  "搜索任务": "Search tasks",
  "搜索任务或服务器…": "Search tasks or servers…",
  "清空搜索": "Clear search",
  "没有匹配的任务": "No matching tasks",
  "已置顶": "Pinned",
  "输入对话名称（留空恢复默认）": "Conversation name (leave empty to restore the default)",
  "正在执行 · 回到底部": "Running · Back to bottom",
  "回到底部": "Back to bottom",
  "绑定目标缺失": "Binding target missing",
  "修改绑定": "Change binding",
  "服务握手失败": "Service handshake failed",
  "运行环境未就绪": "Runtime not ready",
  "包下载失败": "Package download failed",
  "包不存在": "Package not found",
  "等待工具发现（首次运行可能正在下载依赖包或拉取镜像）…":
    "Waiting for tool discovery (the first run may be downloading packages or pulling images)…",
  "作用范围：全局": "Scope: global",
  "所有服务器的任务都可以使用这个连接；实际调用仍受会话权限、连接状态和工具级权限约束，不绑定到某台服务器。":
    "Tasks on every server can use this connection; actual calls are still limited by session permissions, connection state and per-tool permissions, and it is not bound to a single server.",
  "绑定：全局": "Binding: global",
  "重新检测并重试": "Re-detect and retry",
  "已就绪": "Ready",
  "未安装": "Not installed",
  "无法运行": "Cannot run",
  "服务未启动": "Service not running",
  "未确认": "Unconfirmed",
  "暂无诊断信息": "No diagnostics yet",
  "尚未检测本机运行环境；搜索或点「重新检测」后会显示最新状态。":
    "The local runtime has not been checked yet; search or click \"Re-detect\" to see the latest status.",
  "正在重新检测运行环境…": "Re-checking the runtime…",
  "连接已切换，请在原任务中重新发送。": "The connection has changed; please resend in the original task.",
  "没执行": "Not executed",
  "入口脚本": "Entry script",
  "远程终端": "Remote terminal",
  "内置浏览器": "Built-in browser",
  "目录没有提供客户端可直接配置的连接方式。":
    "The catalog does not provide a connection method the client can use directly.",
  "本地连接": "Local connections",
  "本应用内已配置的全部 MCP 连接，含市场添加、JSON 导入与自定义配置。":
    "All MCP connections configured in this app, including marketplace, JSON imports, and custom servers.",
  "已保存的记忆": "Saved memories",
  "记忆设置": "Memory settings",
  "操作经验": "Learned method",
  "失败 → 成功": "Failed → Succeeded",
  "仅限服务器 {{server}}": "Only on {{server}}",
  "已过期，不再引用": "Expired and no longer used",
  "30 天内可参考": "Used for up to 30 days",
  "操作自动纠错": "Automatically correct operation errors",
  "命令失败后换方法成功并通过验证时，记住命令写法。30 天内同一服务器的相同任务会优先参考，执行前仍需核实权限。": "Remember the command pattern when a different method succeeds after a failure and the result is verified. For 30 days, prefer it for the same task on this server. Permission checks still apply.",
  "已参考这台服务器上次成功的操作方法。": "Included the method that worked last time on this server.",
  "已记住本次成功的替代方法，仅用于这台服务器。": "Remembered the successful alternative for this server only.",
  "任务已完成，但这次操作经验未能保存。": "The task finished, but the successful method could not be saved.",
  "编辑记忆": "Edit memory",
  "发送快捷键": "Send shortcut",
  "适合多行贴日志或命令时改成 {{mod}} + Enter 发送，普通 Enter 换行。":
    "Switch to {{mod}} + Enter when pasting multi-line logs or commands so Enter inserts a newline.",
  "Enter 发送": "Enter to send",
  "{{mod}} + Enter 发送": "{{mod}} + Enter to send",
  "{{primary}} 补充给当前任务 · {{alt}} 加入队列":
    "{{primary}} to steer current task · {{alt}} to queue",
  "{{primary}} 加入队列 · {{alt}} 立即补充":
    "{{primary}} to queue · {{alt}} to steer now",
  "执行中发消息": "While running",
  "运行中直接发消息时的默认处理方式；输入框底栏仍可按次切换。":
    "Default behavior when sending while a task is running; still switchable per message in the composer.",
  "排队等待完成": "Queue until finished",
  "最大执行轮数": "Max execution rounds",
  "单次任务最多自动执行多少轮工具调用；简单巡检可调小，复杂部署可调大。":
    "Maximum automatic tool-call rounds per task; lower for quick checks or raise for complex deployments.",
  "{{n}} 轮": "{{n}} rounds",
  "单条命令超时": "Command timeout",
  "单条远程命令的最长运行时间；构建或大文件解压可适当调长。":
    "Maximum duration for a single remote command; increase for builds or large archive extractions.",
  "{{n}} 分钟": "{{n}} min",
  "审批等待超时": "Approval timeout",
  "写/危险操作挂起等待人工确认的最长时间；选「不超时」将一直等待直到你操作或取消。":
    "How long a pending write/danger approval waits before expiring; choose No timeout to wait until you respond or cancel.",
  "不超时": "No timeout",
  "当前服务器默认": "Current server default",
  "跟随全局": "Follow global",
  "这台服务器使用上面的默认权限；新开对话会优先继承这里，不受全局默认变化影响。":
    "This server uses the default permission above; new conversations inherit it before the global default.",
  "这台服务器当前跟随全局默认；改这里可为生产机单独加护栏。":
    "This server currently follows the global default; override it here to guard production hosts.",
  "受保护路径": "Protected paths",
  "命中这些路径或其子目录的写入、删除或 Shell 改动，即使在「完全访问」下也会强制要求人工确认；只读模式下直接拒绝。":
    "Writes, deletes, or shell modifications targeting these paths (or their subpaths) always require confirmation even in Full access mode; blocked in Read-only mode.",
  "例如 /data/mysql 或 /etc/kubernetes": "e.g. /data/mysql or /etc/kubernetes",
  "请输入以 / 开头的绝对路径": "Please enter an absolute path starting with /",
  "还没有配置受保护路径。": "No protected paths configured yet.",
  "这台服务器的新任务默认使用上面的权限；生产环境建议设为只读或按需确认。":
    "New tasks on this server use the permission above; Read-only or Confirm on demand is recommended for production hosts.",
  "这台服务器当前跟随全局默认；改这里会为它单独记住。":
    "This server follows the global default; changing it here is remembered for this server only.",
  "写入、修改或删除这些路径及其子目录时，即使在完全访问模式下也会强制二次确认。":
    "Writes, modifications, and deletions of these paths and their subdirectories always require confirmation, even in Full access mode.",
  "输入绝对路径，例如 /etc/nginx 或 /srv/prod":
    "Enter an absolute path, e.g. /etc/nginx or /srv/prod",
  "移除受保护路径 {{path}}": "Remove protected path {{path}}",
  "暂无自定义受保护路径。": "No custom protected paths yet.",
  "任务已停止，此步骤未完成": "Task stopped before this step finished",
  "任务已中断，此步骤结果未知": "Task interrupted; step outcome unknown",

  /* ---------- 新建任务：添加服务器并创建任务 ---------- */
  "主机地址不能为空": "Host cannot be empty",
  "用户名不能为空": "Username cannot be empty",
  "请填写本次使用的密码": "Enter the password to use for this connection",
  "请粘贴本次使用的私钥": "Paste the private key to use for this connection",
  "请选择凭据，或使用本次临时认证":
    "Select a credential, or use a one-time credential for this connection",
  "主机指纹被拒绝，连接取消": "Host key rejected; connection cancelled",
  "已取消主机指纹确认": "Host key confirmation cancelled",
  "先测试连接，成功后才能保存并创建任务":
    "Test the connection first; saving and creating the task requires a successful test",
  "请填写服务器名称": "Enter a server name",
  "正在保存…": "Saving…",
  "正在创建任务…": "Creating the task…",
  "保存并创建任务": "Save and create task",
  "正在连接…": "Connecting…",
  "测试成功：{{target}}": "Connected successfully: {{target}}",
  "测试失败": "Connection test failed",
  "重试测试": "Test again",
  "保存失败": "Save failed",
  "服务器尚未保存成功，表单内容都还在。":
    "The server was not saved successfully; everything you entered is still here.",
  "服务器已保存，但正式连接失败；修改后可直接重试连接。":
    "The server was saved, but the real connection failed; adjust and retry the connection.",
  "重试保存": "Retry saving",
  "尚未测试：先测试当前配置，成功后才能保存并创建任务":
    "Not tested yet: test this configuration before saving and creating the task",
  "凭证「{{name}}」已单独保存；取消添加服务器不会删除它。":
    "Credential “{{name}}” was saved separately; cancelling the server setup will not delete it.",

  /* ---------- 仅本次使用（不保存）的临时认证 ---------- */
  "临时认证（不保存）": "One-time credentials (not saved)",
  "改用已保存的凭证": "Use a saved credential",
  "Key passphrase (optional)": "Key passphrase (optional)",
  "只用于本次测试与创建任务；不会写入系统凭据管理器。":
    "Used only for this test and task creation; it is never written to the system credential manager.",
  "仅本次使用（不保存凭证）": "Use once (do not save a credential)",

  /* ---------- 新建任务页的连接状态 ---------- */
  "正在连接 {{name}}…": "Connecting to {{name}}…",
  "等待确认主机指纹：确认后会自动重试连接。":
    "Waiting for host key confirmation; the connection retries automatically once confirmed.",
  "服务器与当前选择都还在：修正后可直接重试。":
    "The server and your selection are still here; fix the issue and retry.",
  "已取消主机指纹确认，未进入对话":
    "Host key confirmation was cancelled; the conversation was not opened",
  "已取消添加服务器": "Adding the server was cancelled",
  "连接到的目标与所选服务器不一致（{{actual}}），已断开":
    "The connected target ({{actual}}) does not match the selected server; the connection was closed",
  "等待确认主机指纹…": "Waiting for host key confirmation…",
  "在右侧查看": "Open in sidebar",
  "返回服务列表": "Back to services",
  "收起服务": "Show fewer services",
  "展开全部 {{count}} 个服务": "Show all {{count}} services",
  "服务器关联方式": "Server association",
  "关联服务器导出：同时备份服务器和跳板机配置，导入时匹配或创建并关联；不包含密码、私钥和凭据，新建的服务器需重新配置；服务器分组不导出。": "Include server and jump host configurations: match or create and link them on import. Passwords, private keys, and credentials are excluded and must be configured for new servers. Server groups are not included.",
  "不导出服务器配置：导入时为每条对话选择已有服务器。历史服务记录仅供参考，需要重新检查。": "Do not export server configurations: select an existing server for each conversation during import. Historical service records are for reference and must be checked again.",
  "将匹配或创建 {{n}} 个服务器配置并关联对话；密码和私钥不会导入，新建的服务器需重新配置凭据。": "{{n}} server configurations will be matched or created and linked. Passwords and private keys are not imported; configure credentials for new servers.",
  "请为每条对话选择已有服务器。历史服务记录仅供参考，需要重新检查。": "Select an existing server for each conversation. Historical service records are for reference and must be checked again.",
  "为 {{title}} 选择服务器": "Choose a server for {{title}}",
  "服务器列表刷新失败，请重新打开应用后查看。": "Could not refresh the server list; reopen the app to view it.",
  "当前没有服务器，请先添加服务器后再导入。": "There are no servers. Add a server before importing.",
  "（导入）": " (Imported)",
  "导入选项与说明": "Import options & behavior",
  "导入后置顶显示": "Pin imported conversations to top",
  "开启后将导入对话的活跃时间设为当前时刻，直接显示在左栏顶部；关闭则保留原记录时间。":
    "Updates active time to now so imported conversations appear at the top of the sidebar; turn off to keep original timestamps.",
  "标题追加「（导入）」标识": "Append “(Imported)” to titles",
  "便于区分本机原有对话与重复导入的副本（已有标识不重复追加）；关闭则保持原标题不变。":
    "Helps distinguish imported copies from existing conversations without duplicating the tag; turn off to keep original titles.",
  "跨机按主机地址自动关联服务器": "Auto-match local server by host address",
  "当前备份需为每条对话手动选择服务器，此项不适用。":
    "Not applicable because this backup requires selecting a server for each conversation.",
  "本机已有同地址、同端口且无跳板机的唯一服务器时直接复用（保留原凭据，不新建重复配置）；存在多台或关闭时按备份新建。":
    "Reuses an existing local server when exactly one direct server matches the same host, port, and user (keeping its credentials); creates from backup otherwise.",
  "原服务器 ID 在本机不存在时，仅当本机恰好有一台同地址服务器才自动绑定；存在多台或关闭时保持「未关联服务器」，避免误绑。":
    "When the original server ID is missing locally, binds only if exactly one local server matches the host address; stays unlinked if multiple match or disabled.",
  "补充需求继续": "Resume with changes",
  "基于此任务加需求": "Follow up with new request",
  "补充需求重新执行": "Re-run with new request",
  "将在原对话中继续": "Will continue in the original conversation",
  "原对话已删除，将在 {{server}} 新开对话继续":
    "Original conversation deleted — will start a new conversation on {{server}}",
  "原对话已删除，将在对应服务器新开对话继续":
    "Original conversation deleted — will start a new conversation on its server",
  "输入补充或调整的需求，将结合检查点继续执行…":
    "Add or adjust requirements to resume from the checkpoint…",
  "输入新需求，将带入此任务上下文发起新一轮执行…":
    "Enter a new request to run a follow-up turn with this task's context…",
  "补充需求": "Additional requirement",
  "带需求继续": "Resume with request",
  "发送并执行": "Send & run",
  "当前连接与该任务所属服务器不一致，已取消执行。":
    "The active connection does not match this task's server; action cancelled.",
  "这条历史任务缺少服务器归属信息，无法自动新建对话。":
    "This task record has no server association, so a new conversation cannot be started automatically.",
  "从检查点继续（含补充需求）：先只读核对已完成的步骤，再继续未完成的部分。":
    "Resuming from checkpoint (with your updated requirement): checking completed steps read-only before continuing.",
  "基于历史任务「{{title}}」（上次结果：{{summary}}）继续处理：\n{{instruction}}":
    "Follow up on previous task “{{title}}” (previous result: {{summary}}):\n{{instruction}}",
  "基于历史任务「{{title}}」继续处理：\n{{instruction}}":
    "Follow up on previous task “{{title}}”:\n{{instruction}}",
  "暂无已打开的标签": "No open tabs",
  "正在运行": "Running",
  "运行了操作": "Ran operations",
  "运行了命令": "Ran commands",
  "操作记录": "Operation history",
  "操作失败": "Operation failed",
  "操作未执行": "Operation not executed",
  "正在执行步骤": "Running steps",
  "已完成 {{n}} 个步骤": "Completed {{n}} steps",
  "已执行 {{n}} 个步骤": "Ran {{n}} steps",
  "Work 模式内部调整 · 未执行": "Internal adjustment · not run",
  "权限或确认拦截 · 未执行": "Blocked by policy or approval · not run",
  "拦截说明": "Block details",
  "子任务失败": "Subtask failed",
  "模型响应异常": "Model response error",
  "技术错误详情": "Technical error details",
  "并行检查存在失败": "Parallel check had failures",
  "汇总详情": "Summary details",
  "MCP 工具调用失败": "MCP tool call failed",
  "文件操作失败": "File operation failed",
  "错误详情": "Error details",
  "服务器命令失败（退出码 {{code}}）": "Server command failed (exit {{code}})",
  "服务器命令执行失败": "Server command failed",
  "错误输出 (stderr)": "Standard error (stderr)",
  "{{done}}/{{total}} · {{failed}} 失败": "{{done}}/{{total}} · {{failed}} failed",
  "待核实": "Unverified",
  "执行中 · 暂无输出": "Running · no output yet",
  "已完成 · 无输出": "Completed · no output",
  "等待开始": "Waiting to start",
  "复制本条输出": "Copy this output",
  "定位到对话": "Locate in chat",
  "已收到结果": "Received result",
  "标准输出": "Standard output",
  "回到最新": "Jump to latest",
  "对话中未找到该步骤记录": "This step was not found in the conversation",
  "有附件，将在本轮完成后发送": "Attachments included — will send after the current run finishes",
  "恢复到输入框": "Restore to input",
  "当前对话有 {{count}} 项待审批操作，请直接点击对应审批卡表态。":
    "There are {{count}} pending approvals in this conversation. Please use the corresponding approval card.",
  "审批决定正在提交：请稍候。": "Approval decision is already being submitted. Please wait.",
  "未找到该次执行对应的对话消息。": "Could not find the conversation message for this run.",
  "写操作审计": "Write operation audit",
  "{{n}} 条": "{{n}} record(s)",
  "未知目标": "Unknown target",
  "权限：{{mode}}": "Permission: {{mode}}",
  "操作 {{id}}": "Operation {{id}}",
  "审批：{{decision}}": "Approval: {{decision}}",
  "证据：{{text}}": "Evidence: {{text}}",
  "已计划": "Planned",
  "已发出": "Sent",
  "已执行": "Executed",
  "已核实": "Verified",
  "已取消": "Cancelled",
  "服务": "Service",
  "允许": "Allow",
} as const;
