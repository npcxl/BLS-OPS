/**
 * zh-CN —— 终端模块（TerminalView / 建议面板 / ParamPicker / 结果抽屉 / 快照视图 /
 * 补全 providers / 命令历史 / 选区菜单 / 终端字体）。
 *
 * 注意：
 * - 前端自绘的连接状态行（Connected / Connection failed）走 i18n；远程输出与结果快照不翻译。
 * - 结果快照中的文本是远程服务器输出，不翻译。
 * - 知识库建议的 title/detail 来自 Rust catalog（数据驱动），前端不翻译。
 * - 通用词（Copy / Close / Retry / Search / Copied / Enabled / Running 等）复用 common。
 */
export default {
  "Saved servers": "已保存服务器",
  "Connection method": "连接方式",
  "Connection details": "连接信息",
  // —— TerminalView：右键菜单 / 工具栏 ——
  "Expanded": "已展开",
  "Copy": "复制",
  "Paste": "粘贴",
  "Paste failed — the clipboard could not be read": "粘贴失败——无法读取剪贴板",
  "Terminal input could not be sent": "终端输入发送失败",
  "Paste multiple lines?": "粘贴多行文本？",
  "Tab to complete · Enter to run · Shift+Enter for a new line": "Tab 补全 · 回车执行 · Shift+回车换行",
  "This terminal may execute pasted lines immediately.": "当前终端可能会立即执行粘贴的命令。",
  "Schedule and Deployment…": "计划与发布设置…",
  "Configure deployment…": "配置发布…",
  "Split Vertically": "垂直分栏",
  "Split Horizontally": "水平分栏",
  "Clear Screen": "清空屏幕",
  "Command History": "命令历史",
  "Search command history": "搜索命令历史",
  "Remote Files": "远程文件",
  "Refresh Environment": "刷新环境",
  "Re-probe Docker / Nginx": "重新探测 Docker / Nginx",
  "Disconnect": "断开连接",
  "Reconnect": "重新连接",
  "Font": "字体",
  "No matches": "无匹配",
  "Copy error message": "复制错误信息",
  "Copy output": "复制输出",
  "Closes in {{seconds}}s": "{{seconds}} 秒后自动关闭",

  // —— TerminalView：参数提示 / 连接状态 ——
  "The command still has unfilled parameters ({{command}}); please select values for them first":
    "命令里还有未替换的参数（{{command}}），请先选择具体值",
  "This command has parameters that must be filled manually; the command body has been filled in, please complete the rest":
    "该命令含需要手填的参数，已为你填入命令主体，请自行补全",
  "The host fingerprint of {{host}} has changed; please confirm before connecting":
    "{{host}} 的主机指纹已变化，请确认后再连接",
  "First connection to {{host}}; please confirm the host fingerprint":
    "首次连接 {{host}}，请确认主机指纹",
  "Waiting for host key confirmation": "等待主机指纹确认",
  "Connection lost: {{message}}": "连接已断开：{{message}}",
  "Connection failed: {{message}}": "连接失败：{{message}}",
  "连接超时：{{seconds}} 秒内服务器没有响应": "连接超时：{{seconds}} 秒内服务器没有响应",
  "连接在握手阶段中断：{{reason}}": "连接在握手阶段中断：{{reason}}",
  "连接在握手阶段中断，请重新连接": "连接在握手阶段中断，请重新连接",

  // —— TerminalView：风险确认弹窗（补全候选"补全并立即执行"）——
  "Run this command?": "执行该命令？",
  "This command will modify the server run state ({{risk}}):\n{{command}}":
    "该命令会修改服务器运行状态（{{risk}}）：\n{{command}}",
  "Run": "执行",

  // —— TerminalSuggest：建议面板 ——
  "Run {{command}}": "执行 {{command}}",
  "Complete and run": "补全并立即执行",
  "↑↓ select · → or Enter to fill · ← or Esc to close · Enter again to run":
    "↑↓ 选择 · → 或 Enter 填入 · ← 或 Esc 关闭（不动已填入的内容）· 再按 Enter 执行",
  "↑↓ select · → or Enter to fill · ← or Esc to close · Enter again to run · ▶ / Ctrl+Enter to run directly":
    "↑↓ 选择 · → 或 Enter 填入 · ← 或 Esc 关闭（不动已填入的内容）· 再按 Enter 执行 · ▶ / Ctrl+Enter 直接执行",
  // 输入法式候选条（数字键直接选）
  "1-9 pick · ↑↓ select · → or Tab to fill · ← or Esc to close":
    "1-9 直接选 · ↑↓ 选择 · → 或 Tab 填入 · ← 或 Esc 关闭",
  history: "历史",
  "Type a command, Enter to run · Tab to complete · Ctrl+Space for the list":
    "输入命令，回车执行 · Tab 补全 · Ctrl+Space 展开列表",
  "↑↓ to pick · Tab to fill · Esc to close": "↑↓ 选择 · Tab 填入 · Esc 关闭",
  "1-6 pick · = / - page · Tab to fill · Esc to close":
    "1-6 选择 · = / - 翻页 · Tab 填入 · Esc 关闭",
  "Tab to fill": "Tab 补全",

  // —— 超能模式：界面文案（中文 key 自反，带插值的必须登记，否则 {{}} 不展开）——
  "超能模式": "超能模式",
  "返回终端": "返回终端",
  "点击查看预检详情": "点击查看预检详情",
  "正在检查…": "正在检查…",
  "尚未检查": "尚未检查",
  "Docker 可用": "Docker 可用",
  "未发现 Docker": "未发现 Docker",
  "Docker 未知": "Docker 未知",
  "预检失败": "预检失败",
  "附件 {{n}} 个": "附件 {{n}} 个",
  "{{done}}/{{total}}": "{{done}}/{{total}}",
  "第 {{n}} 步失败：{{detail}}": "第 {{n}} 步失败：{{detail}}",
  "超过 {{size}}，只显示元信息": "超过 {{size}}，只显示元信息",
  "已写入 {{path}}": "已写入 {{path}}",
  "已按附件里的 Compose 生成 {{n}} 个步骤，确认前不会改动服务器。":
    "已按附件里的 Compose 生成 {{n}} 个步骤，确认前不会改动服务器。",
  // 首页 / 右键菜单进入超能（带插值，必须登记）
  "无法连接到 {{name}}，超能模式打不开": "无法连接到 {{name}}，超能模式打不开",

  // —— 超能模式（extreme-core）——
  "Extreme mode": "超能模式",
  "Exit extreme mode": "退出超能",
  "Operating system": "操作系统",
  Architecture: "架构",
  Available: "可用",
  "Not available": "不可用",
  "Not checked": "尚未检查",
  Connected: "已连接",
  "Connecting…": "连接中…",
  "Extreme mode: drop files or describe the goal. Attachments are read on your machine and never trigger commands on their own.":
    "超能模式：拖入文件或描述目标。附件只在本机读取，文件里的文字没有权力触发任何命令。",
  "Not a text file; only metadata is shown": "不是文本文件，只显示元信息",
  "Larger than {{size}}; only metadata is shown": "超过 {{size}}，只显示元信息",
  "Read failed": "读取失败",
  "Add files": "添加文件",
  Remove: "移除",
  "Describe the goal, or drop a compose.yaml here": "描述目标，或把 compose.yaml 拖进来",
  "AI planning is not wired up yet in this build. Attachments are read locally and ready for analysis.":
    "当前版本尚未接入 AI 计划生成；附件已在本机读取，可供后续分析。",
  "Tab fills the suggestion · Enter runs it · ↑↓ for history":
    "Tab 补全首选 · 回车执行 · ↑↓ 翻历史",
  "1-9 pick · ↑↓ select · → or Tab to fill · ← or Esc to close · ▶ / Ctrl+Enter to run":
    "1-9 直接选 · ↑↓ 选择 · → 或 Tab 填入 · ← 或 Esc 关闭 · ▶ / Ctrl+Enter 直接执行",
  "Reading candidates…": "正在读取候选…",

  // —— TerminalComposer：对话式输入条 ——
  "Send": "发送",
  "Send · Enter": "发送（Enter）",
  "Not connected": "未连接",
  "Tab to complete · ↑↓ to pick · Esc to dismiss": "Tab 补全 · ↑↓ 选择 · Esc 关闭",
  "1-9 or Tab to complete · ↑↓ to pick · Esc to dismiss":
    "1-9 或 Tab 补全 · ↑↓ 选择 · Esc 关闭",
  "A full-screen program is running — type directly in the terminal above":
    "全屏程序运行中 —— 请直接在上方终端里操作",
  "Input is captured by the running program": "输入由正在运行的程序接管",
  "Type a command, Enter to send · Shift+Enter for a new line · ↑↓ for history":
    "输入命令，回车发送 · Shift+Enter 换行 · ↑↓ 翻历史",
  "Type a command, Enter to send · ↑↓ for history": "输入命令，回车发送 · ↑↓ 翻历史",
  "Terminal command": "终端命令",
  "{{count}} commands in history · ↑↓ to recall": "历史 {{count}} 条 · ↑↓ 翻看",
  "Ctrl+C interrupts": "Ctrl+C 中断",
  Interrupt: "中断",

  // —— ParamPicker：参数取值选择器 ——
  "Select service unit": "选择服务单元",
  "Select container": "选择容器",
  "Select directory": "选择目录",
  "Filter…": "筛选…",
  "Loading services on the server…": "正在读取服务器上的服务…",
  "Loading containers on the server…": "正在读取服务器上的容器…",
  "Loading directories on the server…": "正在读取服务器上的目录…",
  "No values available": "没有可用的取值",
  "↑↓ select · Enter to fill · Esc to cancel": "↑↓ 选择 · Enter 填入 · Esc 取消",

  // —— TerminalPicker：空态 / 会话标签 ——
  "Select a server to start an SSH session": "选择一个服务器以开始 SSH 会话",
  "No servers yet. Add one under \"Servers\" on the left first.":
    "左侧“服务器”中还没有任何条目，请先新增服务器。",
  "Close this tab": "关闭此标签",

  // —— 命令块悬浮复制（TerminalCommandBlocks）——
  "Copy command": "复制命令",
  "Click to copy this line": "点击复制该行",

  // —— CommandHistoryPanel：命令历史 ——
  "Commands run in this terminal are recorded here": "在此终端执行的命令会记录下来",

  // —— terminal-font：终端字体（专有名词保持原样，未命中 key 原样显示）——
  "Sarasa Mono SC (CJK)": "更纱黑体（中文等宽）",
  "System default mono": "系统默认等宽",

  // —— ModulePage：区块标题 ——
  "History": "历史命令",

  // —— completion/providers：补全提示（notice 显示在建议面板底部）——
  "Remote working directory is unknown; cannot complete (waiting for Shell Integration or run a cd first)":
    "还不知道当前远程目录，无法补全（等 Shell Integration 上报或执行一次 cd 后即可）",
  "Remote home directory is unknown; cannot complete ~": "还不知道远程家目录，无法补全 ~",
  "Failed to read remote directory: {{message}}": "读取远程目录失败：{{message}}",
  "No matching remote directories": "没有匹配的远程目录",
  "Probing server environment…": "正在探测服务器运行环境…",
  "No Nginx detected on this server": "这台服务器上没有检测到 Nginx",
  "Previously selected container has stopped or no longer exists; please select again":
    "之前选择的容器已停止或不存在，请重新选择",
  "Multiple Nginx containers detected; select one first": "检测到多个 Nginx 容器，请先选择要操作的容器",
  "No matching Nginx commands ({{kind}})": "没有匹配的 Nginx 命令（{{kind}}）",
  "Container {{name}}": "容器 {{name}}",
  "Image {{image}}": "镜像 {{image}}",
  "Ports {{ports}}": "端口 {{ports}}",
  "Config {{source}} → {{destination}}": "配置 {{source}} → {{destination}}",
  "Failed to read Docker {{kind}} list: {{message}}": "读取 Docker {{kind}} 列表失败：{{message}}",
  "No matching Docker {{kind}}": "没有匹配的 Docker {{kind}}",
  "Container": "容器",
  "Image": "镜像",
  "Network": "网络",
  "Failed to read process list: {{message}}": "读取进程列表失败：{{message}}",
  "No matching processes": "没有匹配的进程",
  "Process name": "进程名",
  "Failed to read service unit list: {{message}}": "读取服务列表失败：{{message}}",
  "No matching service units": "没有匹配的服务单元",
  "systemd service unit": "systemd 服务单元",

  // —— completion/providers/environment：Nginx 命令建议标题 ——
  "View Compose service status": "查看 Compose 服务状态",
  "View last 200 log lines": "查看最近 200 行日志",
  "Validate config (nginx -t)": "校验配置（nginx -t）",
  "Gracefully reload config": "平滑重载配置",
  "Restart service": "重启服务",
  "View version": "查看版本",
  "Validate config": "校验配置",
  "View full config": "查看完整配置",
  "Graceful reload": "平滑重载",
  "View logs (last 200 lines)": "查看日志（最近 200 行）",
  "Follow logs": "实时跟踪日志",
  "View container details": "查看容器详情",
  "Enter container": "进入容器",
  "View port mapping": "查看端口映射",
  "View config mounts": "查看配置挂载",
  "View run status": "查看运行状态",

  // —— completion/providers/environment：容器归属标签 ——
  "Compose {{project}}/{{service}}": "Compose {{project}}/{{service}}",

  // —— Prompt Bar（官方 React Bits 组件的内置文案）——
  "Sources": "引用来源",
  "Commands": "命令",
  "Models": "模型",
  "Effort": "思考强度",
  "Higher effort thinks longer before answering": "强度越高，回答前思考得越久",
  "Faster": "更快",
  "Smarter": "更聪明",
  "Add files and sources": "添加文件与引用来源",
  "Choose model": "选择模型",
  "Choose effort": "选择思考强度",
  "Dictate": "语音输入",
  "Stop dictation": "停止语音输入",
  "Listening…": "正在听…",
  "No matches for “{{query}}”": "没有匹配“{{query}}”的条目",
  "Remove {{file}}": "移除 {{file}}",
  "No reasoning levels are configured. Using the provider default.":
    "当前没有可调的思考强度，使用服务商默认值。",
} as const;
