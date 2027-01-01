# Airlock Atelier · 全场景精工图标体系（v2 设计稿）

> **应用范围** Windows 客户端从 `manifest.json` 和 `svg-line/` 构建 161 枚线性功能图标，静态与悬停动效共用线稿。品牌与技术标志按模型、数据库、服务、容器和文件类型匹配。双色稿保留在画廊中供对照。

## 品牌与技术图标

在 [离线画廊](./index.html) 中切换到「品牌与技术」，可以查看 835 个图标，按名称、别名或分类搜索并点击复制 SVG。常用区优先展示 MinIO、Node.js、Java 等，其他图标按用途排列。请保留同目录下的 [补充图标数据](./brands/catalog.js)。[来源与许可](./brands/SOURCES.md) 列出了各图标库版本和配色说明。

## 核心设计原则

1. **原有品牌标志**
   - **运维与开发生态（10 款）**：Docker、Kubernetes、Nginx、systemd、Git、Node.js、Python、Rust、Go、Java 均直接使用官方原版图形（`brands/ops/`）。
   - **数据库引擎（5 款浅/深双套）**：MySQL、PostgreSQL、Redis、MariaDB、SQLite 官方原版图形（`brands/db/`）。
   - **AI 模型与供应商（26 款）**：OpenAI、Claude、Gemini、DeepSeek、Qwen、Kimi、GLM、MiniMax、Doubao、Hunyuan、Grok、Mistral、Meta、NVIDIA 等官方原版标志（`brands/ai/`）。
   - **产品自身**：Airlock 官方主标（`brands/airlock-mark.svg`）。
2. **功能交互图标采用 Airlock Atelier 精工语言（161 枚）**
   - **1.5px 光学纤细描边** + **`3.5..20.5` 留白安全框** + **连续圆角（rx 2.5–4）**。
   - **11% 单色微透腔体（Atelier Duotone）** 与 **极细纯线稿（Hairline）** 双套输出（`svg/` 与 `svg-line/`），完美融入浅色石墨、深色石墨、松柏绿、暖砂棕、鸢尾灰等全部 Airlock 主题。
   - **去机械化、去模板化**：彻底剔除锯齿齿轮、昆虫图标、杂乱雨棚与繁杂大脑折线；专项解决 12 处现有语义借用冲突。

## 目录结构

- [`index.html`](./index.html)：零外部依赖交互预览画廊（含实景顶栏/侧栏/监控预览、品牌与技术区、11 大模块功能图标区、12 处冲突对照、Airlock 真实主题切换、24px 网格详检与一键复制 SVG / Rust 宏）
- [`brands/`](./brands/)：官方原生品牌 SVG 资产（`ops/`、`db/`、`ai/`、`airlock-mark.svg`）
- [`svg/`](./svg/)：161 枚 Atelier 双层微透版功能图标
- [`svg-line/`](./svg-line/)：161 枚极细纯线版功能图标
- [`manifest.json`](./manifest.json)：完整结构化图标元数据

## 功能图标 11 大模块（共 161 枚）

| 模块 | 数量 | 覆盖场景 |
| --- | ---: | --- |
| **壳层与窗口** (Shell & Layout) | 20 | 标题栏、三栏分屏、独立窗口、导航与置顶控制 |
| **对话与推理** (Chat & Agent) | 23 | 对话流、输入框、Agent 模式、思考过程、分支与编辑 |
| **状态与审阅** (Status & Review) | 10 | 验证通过、警告、失败、提问、拦截与加载状态 |
| **主机与网络** (Servers & Network) | 14 | SSH 连接态、跳板机、隧道、集群、DNS/TLS 与代理 |
| **终端与日志** (Terminal & Logs) | 11 | SSH 终端、命令块、实时日志、输出流、筛选与诊断 |
| **文件与预览** (Files & Preview) | 18 | 远程文件、SFTP 传输、附件预览、Diff 与编辑器操作 |
| **服务与部署** (Services & Deploy) | 13 | Docker、K8s、systemd、Nginx、启停重载与发布回滚 |
| **监控与硬件** (Monitor & Hardware) | 9 | CPU、物理内存 RAM、磁盘、GPU、温度与性能负载 |
| **数据库与 SQL** (Database & SQL) | 10 | 数据实例、表结构、外键、SQL/DDL、Redis 键与导出 |
| **安全与凭据** (Security & Access) | 10 | 三级执行权限、OPSKey 凭据库、主机指纹、巡检与策略 |
| **自动化与主题** (Automation & Themes) | 23 | 定时任务、告警通知、MCP 模块、快捷键、外观与四季风格 |

## 12 处语义冲突重构对照

| 冲突场景 | 原借用 | 新专配 | 设计说明 |
| --- | --- | --- | --- |
| 监控「内存 RAM」 vs 「AI 持久记忆」 | `Memory` | `Ram` | 监控面板使用极简硅片 Ram，AI 记忆改用三点星环神经网络 Memory。 |
| 设置「快捷键」 vs 「SSH 终端」 | `Terminal` | `Keyboard` | 快捷键设置独立使用柔角 Keyboard，不再与终端撞车。 |
| 「MCP 市场」 vs 「网络与代理」 | `Network` | `Modules` | 抛弃嘈杂店铺雨棚，改用现代 4 格浮菱模块阵 Modules。 |
| 监控「系统负载」 vs 「任务清单」 | `Tasks` | `Gauge` | 系统负载与性能延迟分析使用极简 270° 精密仪表弧 Gauge。 |
| 风险警告 / 失败 vs 中性提示 | `Info` | `AlertTriangle` | 圆润三角警示 AlertTriangle + 环叉 XCircle + 策略拦截 Ban 彻底分流。 |
| 对话「提问卡片」 vs 「普通对话」 | `Chat` | `HelpCircle` | 需要用户确认的问题卡片使用 HelpCircle，视线焦点清晰。 |
| 「SSH 已断开」 vs 「MCP 插件」 | `Plug` | `Unplug` | 断开态用 Unplug、重连用 PlugZap，Plug 专属于 MCP 扩展。 |
| 「服务列表 / systemd」 vs 「网络」 | `Network` | `ServiceUnit` | 抛弃锯齿齿轮与网络借用，采用安静的三叶片精密涡轮环 ServiceUnit。 |
| 「OPSKey 凭据库」 vs 「只读锁」 | `Lock` | `KeyRound` | OPSKey、SSH 私钥与 API Key 采用极简圆环几何钥匙 KeyRound。 |
| 三级执行权限阶梯可视化 | `Shield` | `ShieldAlert` | 只读 ShieldBan / 按需确认 ShieldAlert / 完全访问 Shield 一目了然。 |
| 「自动化定时任务」 vs 「任务清单」 | `Tasks` | `CalendarClock` | 侧栏自动化任务与 Cron 卡片使用柔角日历时钟 CalendarClock。 |
| 运维品牌与技能标签：使用官方原生品牌标 | `Sparkles` | `Deploy` | Docker / Kubernetes / Nginx / systemd / Git 直接用官方品牌标；非品牌技能按域配 Deploy / GlobeLock / Archive / Diagnostics。 |
