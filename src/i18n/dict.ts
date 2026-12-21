export type Lang = "zh" | "en";

export const LANGS: readonly Lang[] = ["zh", "en"];

/**
 * 中文基准词条。其余语言按 `Dict` 全量补齐 —— 少一条 key 就编译失败。
 */
export const zh = {
  meta: {
    htmlLang: "zh-CN",
    title: "BLS-OPS｜Windows 服务器运维工作台（SSH / SFTP / 数据库 / AI 运维）",
    description:
      "开源 Windows 服务器运维工作台：内置 SSH 终端、跟随目录的 SFTP 文件管理、资源监控、MySQL / PostgreSQL / Redis 客户端，以及按需确认的超能模式 AI 运维助手。",
  },

  header: {
    navLabel: "主导航",
    nav: {
      extreme: "超能模式",
      workbench: "工作台",
      security: "安全边界",
      faq: "常见问题",
    },
    download: "GitHub 下载",
    downloadShort: "下载",
    languageLabel: "切换语言",
    languages: { zh: "中文", en: "English" },
  },

  hero: {
    kicker: "Windows 正式版 · macOS 适配中 · MIT 开源",
    kickerMacReady: "Windows & macOS · MIT 开源",
    title: "桌面端服务器运维工作台",
    subtitle:
      "连上 Linux 服务器后，SSH 终端、SFTP 远程文件、资源监控、数据库客户端和超能模式 AI 运维都在同一个窗口里。",
    download: "下载 Windows 安装包",
    downloadMac: "下载 macOS Universal (.dmg)",
    watchDemo: "观看完整功能演示",
    note: "Windows 10 / 11 (x64) 提供 .exe / .msi 安装包与自动更新；macOS Universal 代码已适配，签名公证 .dmg 安装包正在发布收尾中。",
    noteMacReady: "支持 Windows 10 / 11 (x64) 与 macOS (Apple Silicon / Intel Universal)，来自 GitHub Releases，内置自动更新。",
    platformWin: "Windows 10/11 (x64) · 已发布",
    platformMacSoon: "macOS (Apple Silicon / Intel) · .dmg 即将发布",
    platformMacReady: "macOS Universal · 已发布",
    screenshotAlt: "BLS-OPS 桌面运维工作台真实界面：左侧服务器分组，中间 SSH 终端，右侧跟随目录的 SFTP 文件列表。",
    screenshotCaption: "真实桌面界面（测试环境 staging-web-01）：左侧服务器列表 · 中间 SSH 终端 · 右侧跟随目录的 SFTP 文件",
    demoModalTitle: "BLS-OPS 完整功能演示（含超能模式全流程）",
    demoVideoAlt: "BLS-OPS 完整功能演示：SSH 连接、终端补全、监控、SFTP 编辑、数据库工作台与超能模式全部功能。",
    chaptersLabel: "跳转到对应功能片段",
    demoAlt: "超能模式完整演示：排查 Nginx 502、查看 Diff 确认、远程文件/实时日志/终端联动、权限模式、MCP、长期记忆、设置与任务历史。",
  },

  extreme: {
    kicker: "超能模式 · AI 运维助手",
    title: "看懂一次真实操作：查故障、审 Diff、确认再改",
    body: "选中一台已连接的服务器进入超能模式，命令沿用同一条 SSH 连接。默认「按需确认」模式下，只读排查直接运行，写文件、改配置或重启服务前先展示影响范围和逐行 Diff；同窗联动远程文件、实时日志、手动终端，并内置权限管理、MCP、长期记忆与任务历史。",
    moreAiOps: "超能模式详细说明",
    moreSafety: "阅读安全边界文档",
    stageCaption: "完整演示（测试环境 staging-web-01）：排查与计划 → Diff 确认与校验 → 远程文件 / 实时日志 / 终端 → 权限 / MCP / 记忆 / 设置 / 任务历史",
    facts: [
      {
        title: "只读排查直接执行",
        body: "查服务状态、读最近日志和读取配置文件直接走当前 SSH 会话，命令与原始输出留在对话里可展开核对。",
      },
      {
        title: "先给步骤和影响范围",
        body: "定位到超时配置与压缩缺失后，先列出要改动的具体路径（/etc/nginx/conf.d/api-gateway.conf）与拟执行动作。",
      },
      {
        title: "逐行 Diff + 写前备份",
        body: "右栏直接展示增删行差异，确认卡注明写入前同目录自动留存 .bls-bak- 备份，点击「允许本次」才写入。",
      },
      {
        title: "落盘后校验结果",
        body: "写入后执行 nginx -t 与平滑重载并回读服务状态，本次运行修改过的文件统一留在文件变更面板。",
      },
    ],
  },

  features: {
    kicker: "标准工作台",
    title: "不用 AI，也是一套完整的日常运维桌面工具",
    body: "切换下方标签查看 SSH、终端、监控、SFTP 和数据库五个常用模块的实际界面。",
    tabsLabel: "切换工作台模块",
    expandVideo: "放大查看",
    closeVideo: "关闭",
    learnMore: "查看专题说明",
    items: {
      ssh: {
        short: "SSH 连接",
        tag: "分组 · 跳板机",
        title: "服务器分组管理与一键直连",
        body: "支持密码、私钥和 ProxyJump 跳板机，断线自动重连；新主机首连核对指纹，凭据存放在 Windows 凭据管理器。",
        videoAlt: "SSH 连接界面：从分组列表点击 staging-web-01 建立会话。",
      },
      terminal: {
        short: "终端与补全",
        tag: "xterm.js · 300+ 命令",
        title: "SSH 终端与原位命令补全",
        body: "内置 300+ 常用 Linux / Docker / systemd 命令并按当前服务器历史排序；底部输入条给出候选，Tab 补全回车执行。",
        videoAlt: "终端操作界面：输入 doc 触发命令补全并执行 docker ps、systemctl status nginx。",
      },
      monitor: {
        short: "服务器监控",
        tag: "独立 exec 只读采集",
        title: "CPU、内存、磁盘、网络与进程监控",
        body: "走独立 exec 通道只读采集，不占用交互终端；可查看 30 分钟资源趋势，并切换到磁盘挂载、网卡和进程列表。",
        videoAlt: "服务器监控界面：查看 CPU、内存、网络趋势曲线与进程明细。",
      },
      sftp: {
        short: "SFTP 文件",
        tag: "目录跟随 · 在线编辑",
        title: "SFTP 远程文件与内置编辑器",
        body: "终端执行 cd 后右侧目录树自动跟随；支持拖拽上传、历史版本对比和内置语法高亮编辑，Ctrl+S 直接保存。",
        videoAlt: "SFTP 远程文件界面：目录跟随到 /etc/nginx/conf.d 并打开 api-gateway.conf 编辑保存。",
      },
      database: {
        short: "数据库工作台",
        tag: "MySQL · PG · Redis",
        title: "MySQL / PostgreSQL / Redis 客户端",
        body: "同时覆盖 MariaDB 与 SQLite；SQL 编辑器按当前连接引擎补全表和字段，分页结果支持直接改行写回与多格式导出。",
        videoAlt: "数据库工作台界面：展开库表、执行 SQL 查询并查看可编辑结果网格。",
      },
      aiOps: {
        short: "超能模式",
        tag: "AI 运维 · Diff 确认",
        title: "对话排查与确认后修改",
        body: "在已连接的 SSH 会话上查日志、列计划、看 Diff 并在确认后执行修改。",
        videoAlt: "超能模式演示，查看服务、排查 504 超时、审批变更并复测。",
      },
    },
  },

  capability: {
    title: "BLS-OPS 核心能力",
    body: "覆盖 SSH 终端、SFTP 文件、服务器监控、数据库客户端、Docker 与服务管理以及超能模式。",
    items: [
      { title: "SSH 终端", body: "多标签、分栏与断线重连，主机指纹首连确认。" },
      { title: "SFTP 远程文件", body: "目录跟随终端，支持传输与内置在线编辑。" },
      { title: "数据库客户端", body: "MySQL、MariaDB、PostgreSQL、SQLite 与 Redis。" },
      { title: "服务器监控", body: "独立通道只读采集 CPU、内存、磁盘、网络与进程。" },
      { title: "Docker 与服务", body: "容器、镜像、systemd 服务状态与 journald 日志。" },
      { title: "超能模式", body: "基于当前 SSH 连接排查问题，支持只读、按需确认与完全访问模式。" },
    ],
  },

  about: {
    kicker: "产品说明",
    title: "关于 BLS-OPS",
    lead: "面向 Windows 的开源服务器运维工作台，将 SSH 终端、SFTP 文件、监控、数据库客户端与按需确认的超能模式整合在一个桌面应用内。",
  },

  security: {
    kicker: "数据与权限边界",
    title: "凭据存储、模型输入与三种权限边界",
    body: "不笼统说“全部都在本地”。下面三条分别说明凭据存放、模型接口的数据去向，以及三种权限模式的实际边界。",
    safetyGuide: "查看完整安全边界说明",
    link: "在 GitHub 审查源码",
    pillars: [
      {
        title: "凭据与连接校验",
        body: "登录态和密钥不进入模型上下文，由 Rust 后端直接管理。",
        points: [
          "服务器密码、私钥口令与模型 API Key 写入系统 Keyring（Windows 凭据管理器），前端不读取明文。",
          "新主机与 ProxyJump 跳板机首次连接均需核对主机指纹，指纹变更立即提示。",
          "监控、服务与文件面板的远端命令由 Rust 侧模板生成，不拼接任意 Shell 字符串。",
        ],
      },
      {
        title: "哪些内容会发给模型",
        body: "只在主动使用超能模式时调用你自己配置的模型接口。",
        points: [
          "使用标准模式（SSH 终端、SFTP、监控、数据库）时直接本机直连目标机器，不经过任何 AI 服务。",
          "在超能模式发起任务时，你的提问、手动添加的附件，以及该任务读取的命令输出和配置片段会发送到你配置的模型 API。",
          "支持配置 OpenAI 兼容接口（含自建或内网模型服务），避免将敏感配置发往未知端点。",
        ],
      },
      {
        title: "权限模式与确认边界",
        body: "并非所有模式都逐条弹窗，确认行为取决于当前选择的权限档位。",
        points: [
          "只读：仅允许查状态、读日志和读文件，拦截写入、重启和删除操作。",
          "按需确认（默认）：只读排查直接跑；写文件、改配置、重启或删除先展示影响范围与 Diff，点允许才执行，写前留 .bls-bak- 备份且默认禁用 sudo。",
          "完全访问（需手动开启）：你明确要求的写入、修改和重启直接执行，严重操作（如改 SSH/防火墙/删系统目录）仍会二次确认，所有命令输出与变更记录仍会保留。",
        ],
      },
    ],
  },

  faq: {
    title: "常见问题",
    lead: "关于 Windows 安装包、权限模式、数据库引擎和工具对比的直接回答。",
    items: [
      {
        q: "从哪里下载？支持 Windows 和 macOS 吗？",
        a: "Windows 10 / 11（x64）可以下载 .exe 或 .msi 安装包，并在应用内更新。macOS 安装包的可用性请以 GitHub Releases 的附件为准。",
      },
      {
        q: "不用 AI，可以只当普通 SSH / SFTP / 数据库客户端用吗？",
        a: "可以。标准工作台不依赖任何 AI 配置：服务器分组、SSH 终端、目录跟随 SFTP、资源监控和数据库客户端全部本机直连使用，只有主动切到超能模式时才会调用你配置的模型 API。",
      },
      {
        q: "超能模式一定会每次改配置都确认吗？",
        a: "默认开启「按需确认」模式：只读排查直接跑，写文件、改配置、重启服务和删除操作逐条弹窗并展示 Diff 与备份路径。如果你在测试机上手动切到「完全访问」模式，写入步骤会直接执行；若需完全禁止改动，可切到「只读」模式。",
      },
      {
        q: "超能模式会把什么数据发给大模型？",
        a: "服务器密码、SSH 私钥和 API Key 保存在系统 Keyring，不会发给模型。发起任务时，你的提示词、附带的文件内容，以及该任务在服务器上读取的命令输出和配置文件片段会发往你自己配置的模型接口（支持自建或内网 OpenAI 兼容端点）。",
      },
      {
        q: "支持哪些数据库？能替代 Navicat 吗？",
        a: "已接入 MySQL、MariaDB、PostgreSQL、SQLite 和 Redis，覆盖日常连库、按引擎补全 SQL、分页查看、原位编辑写回以及 CSV / JSON / SQL 等格式导出。Navicat 的结构同步、定时备份和报表不在覆盖范围内。",
      },
      {
        q: "和 Xshell、FinalShell、MobaXterm 有什么区别？",
        a: "BLS-OPS 采用 MIT 开源许可，把 SSH 终端、SFTP、监控和数据库整合进同一个 Windows 窗口，并把绑定当前 SSH 会话的超能模式作为原生入口。不包含 MobaXterm 的 X11 转发和本地 Unix 工具集，依赖 X11 的场景建议配合使用。",
      },
      {
        q: "需要注册账号或付费吗？",
        a: "不需要。代码按 MIT 协议开源在 GitHub，下载安装包后配置自己的服务器、数据库或模型 API 即可使用。",
      },
    ],
  },

  download: {
    title: "获取桌面安装包",
    body: "安装包统一发布在 GitHub Releases，MIT 免费开源，支持应用内自动更新。macOS Universal .dmg 发布后页面将自动同步直链。",
    cta: "打开 GitHub 最新发布页",
    releases: "查看全部版本与更新日志",
    windowsCard: {
      name: "Windows",
      arch: "Windows 10 / 11 · x64",
      badge: "正式版",
      primary: "下载 .exe 安装包",
      secondary: "下载 .msi 安装包",
      note: "支持静默增量自动更新与系统凭据管理器",
    },
    macCard: {
      name: "macOS",
      arch: "Apple Silicon & Intel · Universal",
      badgeSoon: "即将发布 .dmg",
      badgeReady: "正式版",
      primaryReady: "下载 .dmg (Universal)",
      primarySoon: "查看 macOS 发布进度",
      secondarySoon: "从源码构建说明",
      noteSoon: "跨平台代码已适配并通过 macOS CI 编译，正在完善签名与公证打包流程。",
      noteReady: "单包原生支持 Apple Silicon 与 Intel，凭据写入 macOS Keychain。",
    },
    spec: {
      sourceHost: "下载来源",
      githubReleases: "GitHub Releases (.exe / .msi)",
      githubReleasesAll: "GitHub Releases (.exe / .msi / .dmg)",
      platform: "运行平台",
      windows: "Windows 10 / 11 (x64) · macOS 适配中",
      allPlatforms: "Windows 10 / 11 (x64) · macOS Universal",
      update: "更新方式",
      autoUpdate: "应用内签名自动更新",
      licence: "源码与许可",
      mit: "MIT 开源 (GitHub)",
    },
  },

  pages: {
    "ai-ops": {
      title: "超能模式 AI 运维助手：先查证、看 Diff、确认后执行 - BLS-OPS",
      description:
        "了解 BLS-OPS 超能模式如何基于当前 SSH 连接查日志、列计划、展示逐行 Diff 与写前备份，并支持只读、按需确认和完全访问三种模式。",
      h1: "超能模式：在已连接的服务器上查故障、审 Diff、再执行",
      lead: "超能模式直接复用你已经连上的 SSH 会话。输入排查或修改目标后，先读取真实服务状态与配置，再按当前权限模式决定是否等待你逐条确认。",
      sections: [
        {
          heading: "它直接操作哪台机器",
          body: "每条对话绑定一台具体服务器，查服务状态、读日志、改配置、按 compose.yaml 编排部署都走这条已验证指纹的 SSH 连接，每一步的真实命令与原始输出留在对话下方便核对。",
        },
        {
          heading: "三种权限模式与写前备份",
          body: "默认处于「按需确认」：只读检查直接执行，写入文件、重启服务或删除数据先列影响范围和逐行 Diff，并在同目录自动留 .bls-bak- 备份，sudo 默认禁用。也可按需切到「只读」或测试环境用的「完全访问」。",
        },
        {
          heading: "模型配置与数据去向",
          body: "支持配置 OpenAI 兼容接口（包含自建/内网部署），保存前可测试连通性。服务器凭据留在系统 Keyring 不发给模型；仅当前任务的提示词、附件与读取到的远端输出会发送给所选模型接口。",
        },
      ],
      faq: [
        {
          q: "默认模式下哪些动作需要确认？",
          a: "查服务、看日志、读配置等只读动作直接跑；写文件、改配置、重启服务、删数据等变更动作会展示影响范围与 Diff，点击允许后才执行，且 sudo 默认禁用。",
        },
        {
          q: "需要把服务器密码交给模型吗？",
          a: "不需要。服务器密码、私钥口令与 API Key 保存在系统 Keyring，命令由本机 Rust 执行器通过已建立的 SSH 会话运行。",
        },
        {
          q: "支持哪些模型服务？",
          a: "支持配置常见 OpenAI 兼容接口（包括自建或企业内网端点），可在设置中测试连通性并选择默认模型与思考强度。",
        },
      ],
    },
    "ssh-client": {
      title: "Windows SSH 客户端：终端、SFTP、监控与数据库在一个窗口 - BLS-OPS",
      description:
        "免费开源的 Windows SSH 客户端：服务器分组、多标签与分栏终端、命令补全、目录跟随 SFTP、资源监控与数据库客户端。",
      h1: "Windows SSH 客户端：终端、SFTP、监控与数据库在一个窗口",
      lead: "面向经常登录 Linux 服务器的后端开发者、运维工程师和小团队：以 SSH 为起点，把终端、文件传输、资源监控、Docker 与数据库放在同一个 Windows 桌面应用中。",
      sections: [
        {
          heading: "适合谁，覆盖哪些日常操作",
          body: "适合每天要连多台 Linux 服务器看日志、改配置、传文件、查容器和查数据库的人。支持密码、私钥和 ProxyJump 跳板机，新主机首次连接强制核对指纹，断线后自动重连。",
        },
        {
          heading: "终端旁边的文件、监控与数据库",
          body: "终端内置 300+ 常用运维命令并按服务器历史排序；执行 cd 后右侧 SFTP 文件树自动跟随并支持在线编辑保存；监控走独立 exec 通道只读采集；同窗口内还能直接连 MySQL / PostgreSQL / Redis。",
        },
        {
          heading: "和 Xshell、FinalShell、MobaXterm 怎么选",
          body: "Xshell 专注 SSH 会话，FinalShell 偏向监控和文件，MobaXterm 强在 X11 与多协议。BLS-OPS 采用 MIT 免费开源，除了常规 SSH/SFTP/监控/数据库外，内置绑定当前会话的超能模式；但不提供 MobaXterm 的 X11 转发和串口控制台，有这两类需求时建议并存。",
        },
      ],
      faq: [
        {
          q: "完全免费吗？安装包在哪下？",
          a: "MIT 许可证免费开源，前往 GitHub Releases 下载 Windows .exe 或 .msi 安装包，内置自动更新。",
        },
        {
          q: "能替代 PuTTY 和 WinSCP 吗？",
          a: "日常 SSH 会话、私钥登录、跳板机以及 SFTP 浏览、上传下载和在线编辑都覆盖；串口控制台等场景仍需专门工具。",
        },
        {
          q: "能同时连多台服务器吗？",
          a: "可以。左侧按分组和收藏管理服务器列表，右侧多标签与分栏支持同时打开多台主机会话。",
        },
      ],
    },
    database: {
      title: "数据库客户端：MySQL / PostgreSQL / Redis 一站管理 - BLS-OPS",
      description:
        "内置 MySQL、MariaDB、PostgreSQL、SQLite 与 Redis 客户端：按引擎补全表与字段、分页结果原位编辑写回、多格式导出。",
      h1: "数据库客户端：MySQL / PostgreSQL / Redis 一站管理",
      lead: "连库、写 SQL、查结果、原位改行与导出，和 SSH 终端、SFTP 在同一个 Windows 窗口里完成，排查线上数据时不用来回切换工具。",
      sections: [
        {
          heading: "按引擎补全，结果可直接编辑",
          body: "SQL 编辑器按当前连接的引擎与库表补全关键字、表名和字段；分页结果网格支持直接编辑并生成对应的写回语句，确认后再执行。",
        },
        {
          heading: "多引擎与常用导出格式",
          body: "已接入 MySQL、MariaDB、PostgreSQL、SQLite 和 Redis，结果支持导出 CSV、TSV、JSON、JSONL、SQL、HTML 与 XML。",
        },
        {
          heading: "和 Navicat 的能力边界",
          body: "覆盖日常连库查询、字段浏览、轻量改数和结果导出，且 MIT 开源免费；Navicat 的数据同步、定时备份计划、模型设计和报表生成不在覆盖范围内。",
        },
      ],
      faq: [
        {
          q: "支持哪些数据库引擎？",
          a: "MySQL、MariaDB、PostgreSQL、SQLite 与 Redis。不同引擎支持的面板操作有差异，以应用内实际界面为准。",
        },
        {
          q: "能替代 Navicat 吗？",
          a: "日常查表、写 SQL、原位改行和导出足够替代；若依赖结构/数据同步、定时备份或报表功能，仍建议使用 Navicat。",
        },
        {
          q: "数据库凭据和查询结果会上传云端吗？",
          a: "不会。数据库连接直接从本机发起，密码保存在 Windows 凭据管理器，标准数据库工作台不调用任何云端或 AI 接口。",
        },
      ],
    },
    "ai-ops-safety": {
      title: "AI 运维的安全边界：凭据、模型输入与三种权限模式 - BLS-OPS",
      description:
        "详细说明 BLS-OPS 的凭据存储方式、发送给模型接口的数据范围，以及只读、按需确认、完全访问三种模式的确认与备份机制。",
      h1: "AI 运维的安全边界：数据流向与权限模式",
      lead: "把 AI 接入真实服务器前，最需要核对的是三件事：凭据有没有交给模型、什么内容发往了模型接口、以及什么情况下命令会自动执行。",
      sections: [
        {
          heading: "一、凭据与主机指纹留在本地 Rust 层",
          body: "服务器密码、私钥口令和模型 API Key 写入系统 Keyring（Windows 凭据管理器），不暴露给前端也不拼进模型上下文。首次连接新主机或 ProxyJump 跳板机必须核对指纹，指纹变化立即拦截提示。",
        },
        {
          heading: "二、明确区分本机直连与发往模型的数据",
          body: "标准模式（SSH 终端、SFTP、监控、数据库）完全本机直连，不发送任何数据给 AI。只有在主动使用超能模式时，你的提问、所选附件以及该任务读取的远端命令输出和配置片段会发送到你自己配置的模型 API（支持自建/内网端点）。",
        },
        {
          heading: "三、三种权限模式：只读 / 按需确认 / 完全访问",
          body: "默认「按需确认」：只读操作直接跑，写文件、改配置、重启服务、删数据逐条列出影响范围和逐行 Diff，确认后才执行，写前在同目录生成 .bls-bak- 备份且默认禁用 sudo。「只读」禁止一切写入；「完全访问」需手动开启，会跳过写入确认，适合隔离测试机。",
        },
        {
          heading: "四、命令输出与文件变更全程可回看",
          body: "每一步执行的原始命令和标准输出都保留在对话下，右栏文件变更面板统一记录本次任务的逐行 Diff、写入路径和备份文件名，排查或回滚时无需靠记忆。",
        },
      ],
      faq: [
        {
          q: "只读排查也需要每次点确认吗？",
          a: "不需要。在默认的「按需确认」模式下，查服务状态、读日志和读配置文件直接执行，确认弹窗留给写文件、改配置、重启和删除操作。",
        },
        {
          q: "如果不希望任何配置片段发给公网模型怎么办？",
          a: "可以在超能模式设置中配置内网或本机部署的 OpenAI 兼容模型端点；如果不使用超能模式，标准工作台本身不会发起任何模型请求。",
        },
        {
          q: "写错配置后怎么回滚？",
          a: "超能模式写文件前默认会在同目录生成带 .bls-bak- 后缀的备份文件，且右栏文件变更面板保留完整逐行 Diff 和备份路径，可直接对比恢复。",
        },
      ],
    },
  },

  landing: {
    related: "相关文档与专题",
    links: {
      "ai-ops": "超能模式 AI 运维",
      "ssh-client": "Windows SSH 客户端",
      database: "数据库工作台",
      "ai-ops-safety": "数据与安全边界",
    },
  },

  footer: {
    tagline: "开源桌面运维工作台",
    latestRelease: "最新安装包",
    github: "GitHub 源码",
    releases: "全部版本",
  },
};

export type Dict = typeof zh;

/** 支持 `{name}` 占位的模板替换。 */
export const fill = (template: string, vars: Record<string, string | number>): string =>
  template.replace(/\{(\w+)\}/g, (_, key: string) => (vars[key] === undefined ? `{${key}}` : String(vars[key])));
