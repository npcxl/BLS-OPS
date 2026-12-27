# BLS Work 原生 macOS 客户端

适用于 macOS 14 及以上。原生端只提供 Work，既有 Windows Tauri 客户端继续提供 Work 和 OPS。主窗口、对话、检查器和管理页使用 SwiftUI 与 AppKit。只有检查器中主动打开的网页预览使用非持久化 WKWebView，未注入脚本桥。

## 本地开发

准备 Xcode、Swift 6 和 Rust stable。在仓库根目录运行以下命令。

```sh
macos/Scripts/build-rust.sh --debug
cd macos
swift build
swift test
xcodebuild -project BLSWork.xcodeproj -scheme BLSWork \
  -destination "platform=macOS,arch=$(uname -m)" \
  -derivedDataPath "$TMPDIR/BLSWork-DerivedData" \
  CODE_SIGN_IDENTITY=- ONLY_ACTIVE_ARCH=YES test
```

使用 Xcode 打开 `BLSWork.xcodeproj` 并运行 BLSWork scheme。图标、菜单、更新和通知由应用包提供。SwiftPM 入口主要用于编译与测试。SwiftTerm 和 Sparkle 的版本固定在两个依赖锁文件中。修改 Rust、C 头或构建目标后先重新生成静态库。若变更源文件清单或工程设置，更新 `project.yml` 并在此目录运行 `xcodegen generate`。生成的工程也在版本控制中。

左侧提供新聊天、自动化任务、安全中心、置顶和服务器分组，设置放在左下角。点击「设置」可进入模型与应用设置、记忆、权限与备份、MCP、自动化和安全中心。管理页按 ⌘[ 回到原对话。⌃⌘S 隐藏或显示整个侧栏。运行状态、待确认和未读提示显示在各自的对话行内。

首次启动用 ⌘, 配置 OpenAI 兼容模型，用 ⌘N 选择或添加服务器，核对 SSH 主机指纹后连接。⌘K 搜索，⌥⌘I 切换检查器，⇧↩ 换行，↩ 发送。等待确认时可用数字键选择并用 ⌘↩ 提交。Touch ID 是本机启动解锁选项。更新菜单只有在应用包配置了 HTTPS 源与公钥后才可用。

## 本机试用

在根目录运行以下脚本可以生成本机试用的通用应用和 ZIP。已有最新的双架构 Rust 静态库时，可给脚本传入 `--reuse-rust`。本地包采用临时签名。由于 Sparkle 的签名与本地签名不同，只有这个脚本关闭 Hardened Runtime。正式签名和公证仍使用下方的 DMG 流程。

```sh
macos/Scripts/build-local.sh
open target/macos-local/DerivedData/Build/Products/Release/BLSWork.app
```

输入框「+」或左下角设置菜单的「体验对话演示」会打开一条独立的示例对话。可先展开磁盘检查步骤、查看回执，选择保留天数后检查 Diff、拒绝或允许。等待审批时可先发一条排队消息。点「重新演示」可试另一条分支。「退出演示」会丢弃示例消息并回到原对话。演示使用预设的本地数据，不运行模型、SSH 命令或文件变更。正常任务的后台执行不受演示影响。

## 对照 Work 的交互

界面复查使用 Xcode 生成的应用。用 `xcrun vtool -show-build BLSWork.app/Contents/MacOS/BLSWork` 对照修改前后构建的 `sdk` 和 `minos`。两份应用的部署目标即使相同，链接的 SDK 仍会影响系统控件的外观和尺寸。各页面使用的控件、实机测量及待验项见[原生控件核对记录](NATIVE_UI.md)。

- 向上阅读长对话会暂停跟随，滚回末尾或点击下箭头回到底部。运行中的任务显示「回到最新」。左侧刻度可跳转轮次。对话设置可关闭自动跟随或调整正文字号。编辑器随内容增高，达到上限后在框内滚动。上限随可用高度变化，普通对话为 4 至 16 行，欢迎页最多 6 行。
- 左下角设置菜单的「体验服务卡片」提供九条本地样例，可搜索、筛选、展开和查看详情。样例不会连接或操作服务器。
- 真实服务卡默认展示六条。点击服务名或详情打开右栏，在已核验的会话中可按后端提供的能力查看日志、定位配置目录和管理服务。断线后先重新连接并核验。执行反馈与后续核验分开显示，打开详情时保留最近一次操作回执。
- 点「新聊天」进入服务器选择页。首次打开时也可以先写草稿，建立任务后继续编辑。点击服务器可核对地址，双击会发起连接。
- 将指针移到自己发出的消息上可复制、编辑或重新发送。点击工具行可展开命令和输出。审批时可在右栏预览拟修改的文件。只有「允许本次」或选中允许再按 ⌘↩ 才会放行。
- 输入框上方可折叠计划、回看变更和管理排队消息。输入框的任务工具可查看任务、筛选调用、导出不含原始参数与输出的 Markdown 报告、保存本地模板、定时、从已结束的轮次分支或查看用量。分支只复制截至所选轮次的记录，不继承排队消息或数据库授权。
- 在右栏点「+」添加工具，右键可关闭其他标签。工具标签按对话在进程内保留。点击对话中的 HTTP 或 HTTPS 链接在隔离的浏览器标签预览，点 Safari 图标可转到系统默认浏览器。

## 真实对话操作

| 操作 | 用法 |
| --- | --- |
| 创建任务 | ⌘N 搜索服务器或数据库。支持密码、私钥文件、已存凭据和跳板机。取消勾选「保存认证信息到本机加密凭据库」可使用一次性密码或私钥。断开后再次登录需要重新提供。连接失败可编辑后重试，已连接服务器需要断开后才能修改。首次连接及密钥变化时请通过可信渠道核对指纹。 |
| 查找历史 | ⌘K 全局搜索，⌘F 在当前任务查找消息、命令、输出和路径。打开历史轮次可定位当时的计划、服务和变更，点击「回到最新」取消历史定位。 |
| 编辑与补全 | ↩ 发送，⇧↩ 换行。输入法选词时保留系统行为。输入 @ 或 / 后可用上下键选择、Tab 或回车接受，Esc 收起。/diff、/permissions、/mcp 等可直接打开面板。 |
| 执行中 | 默认排队，⌥↩ 尝试补充给当前任务。等待确认或携带媒体时强制排队。输入框为空时按 Esc 停止。失败、停止、应用重启或队列配置不再匹配时暂停自动发送。 |
| 提问与审批 | 在卡片使用数字键选择，⌘↩ 提交。点击审批卡的「拒绝执行」或「允许本次」会直接提交。用户输入的「允许」只是一条消息，不能代替审批。 |
| 附件 | 上传文件和目录前核对目标，完成后可复制路径或去掉引用，失败可重试。去掉引用会保留服务器上的文件。给模型的图片或视频保存在本次进程内，单次选择最多 16 MB。重启后需重新选择。 |
| 侧边聊天 | 每个任务单独保留一份内存记录。只使用本侧栏最近十轮完整回复和本次问题，不发送主对话或执行命令。关闭时可清空。 |
| 部署 | 选择含 Compose 文件的项目，或在远程文件菜单选择「生成 Compose 部署计划」。核对服务器、项目名、配置、构建和拉取选项后提交。每步前复查原文件与会话，完成后对照服务清单核验容器状态。停止只阻止后续步骤，已发出的远程命令可能继续执行。 |
| 容器 | 在「服务与监控」查看容器配置和日志，根据运行状态提供启动、重启和停止操作。只读模式禁用更改，按需确认模式需核准目标。 |
| 数据库 | 新连接默认为只读。右栏可独立查询。模型提出的 SQL、对象列表、表结构和 Redis 键扫描逐项确认。可写连接还能按对话开启新增、修改、维护、删除权限。Rust 会核对连接版本和语句种类。删除还需输入连接名。结果默认仅在本机显示，主动勾选继续分析才会发送最多十行样本，最多连续六次工具调用，每次单独审批。请留意敏感字段。 |

### 兼容范围

在左下角设置菜单选择「导入旧版 Work 对话」。选择本机 SQLite 中的记录，复制消息、草稿、计划和可还原的步骤。按原连接 ID 绑定，找不到连接的历史仅供查看。新旧任务 ID 独立，旧版中未结束的任务、待审批操作、媒体文件、秘密、临时会话和排队发送状态都不会自动恢复。重复导入会打开已有副本。

部署计划使用独立的 Compose 项目名，当前进程中同一对话和路径复用项目名。只会启动所选文件定义的项目，不主动移除孤立容器。请核对项目名、挂载、环境变量和宿主机端口。ZIP 展开、既有项目升级与自动回滚不在此入口中。数据库对话的连续推理需要明确同意发送样本，Redis 目前提供扫描和频道订阅。长任务的分组、部分工具卡、历史导入和附件操作仍与 Tauri 客户端有差异。

## 数据与操作边界

- 默认复用 `~/Library/Application Support/ops-workbench/ops-workbench.sqlite3` 和现有凭据存储。原生会话单独存放于 `native_workspaces`，旧 Tauri 对话保留在 `extreme_workspaces`。服务器、模型、任务记录和部分设置共享。两个客户端的自动化和安全检查都可能运行，建议一次使用一个客户端。
- 同一进程中切换对话会按任务 ID 更新后台事件和快照。退出后有工具步骤的任务通过历史检查点恢复，需要先重新连接服务器。应用退出期间不会运行定时任务。
- 已核验的只读改法可以生成操作经验。自动引用按服务器和同一请求的摘要精确匹配，30 天后过期。服务器专属用户记忆按服务器 ID 筛选。凭据和工具输出不写入自动经验。
- SFTP 预览把文件下载到独立临时目录。选中文件按空格预览，单文件可拖到 Finder。从服务配置路径打开文本预览后点「编辑」，或在「文件」中双击常用文本文件、右键选择「编辑…」。编辑器会重新读取完整的远程文件，仅支持 2 MiB 以内的 UTF-8 文本。
- ⌘F 查找，⌘S 保存到服务器。「保存本地…」只导出到 Mac。只读模式下无法写回。服务器版本变化时可重新加载、另存远程副本或确认覆盖。覆盖前会再次校验远程版本。打开「历史版本」可载入本机按路径保留的最近 5 份旧内容，同一路径可能来自不同服务器。载入后仍须手动保存。
- 「变更」中标记「编辑器保存」的条目属于当前对话的手动保存。文件变更显示 Rust 保存的脱敏 Diff。已验证的备份可生成还原请求，发送后按当前操作权限执行。
- 数据库面板提供连接、对象、历史、只读查询和监听。双击历史行回填语句，双击对象下钻。点击表头排序，右键复制单元格或整行。CSV 按返回顺序导出，防止常见公式前缀被电子表格执行。Redis 支持键扫描和频道订阅。点击「引用到对话」仅把最多十行样本放进草稿，请检查后再发送。
- 终端使用 SwiftTerm，SSH PTY 和实时日志走原始字节回调。切换检查器标签保持当前终端，关闭检查器或切换任务会关闭该终端通道。

## Rust 与 C 接口

`crates/ops-core` 实现服务与状态。宿主负责实现 `EventSink` 和 `HostBridge`。Tauri 壳保留原命令，原生应用通过 `crates/ops-ffi/include/ops.h` 调用已注册的服务，支持 snake_case 与 camelCase 方法名。FFI 接收 UTF-8 JSON 对象，参数字段与 Rust 服务约定一致。

`ops_invoke` 返回 true 后，完成回调恰好执行一次，包括关闭时取消的请求。回调线程不保证是主线程。完成回调负责用 `ops_free_string` 释放所收到的 JSON，事件和字节缓冲区只在回调期间有效。原生宿主回调使用 `strdup` 交回内存。关闭前停止新请求并保持上下文存活，禁止在回调中关闭运行时。

从仓库根目录验证 Rust。

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --lib
cargo test --workspace -- --test-threads=4
cargo test -p ops-workbench --test ssh_e2e native::work_round_trip
```

最后一项仅在 macOS 运行。测试使用临时 HOME、回环 SSH 和脚本化 SSE 模型，覆盖主机指纹、PTY、提问、追加要求、拒绝写操作、取消与恢复。外部数据库测试需要另行提供相应服务，配置见仓库 CI。

### Swift 到 Rust 的完整联调

单独运行的 Swift 测试会跳过需要本地服务的 LiveWorkTests。准备好 Rust 静态库后，在仓库根目录执行以下命令，Rust 测试将启动独立的本机 SSH、内存 SFTP 和脚本化模型服务，再调用 Swift 测试包。可设置环境变量 WORK_RENDER_DIR 指向已有目录，保存审批、Compose、数据库和远程文件编辑流程的截图。

```sh
swift build --package-path macos --build-tests
BLS_WORK_XCTEST="$(swift build --package-path macos --show-bin-path)/WorkTests.xctest" \
  cargo test -p ops-workbench --test ssh_e2e native::swift_workspace -- --ignored --exact --nocapture
```

测试使用临时 HOME 和测试凭据，经过真实的 Swift 状态、FFI、Rust 服务、SSH 与 SQLite。模型按脚本返回事件。远端文件写入内存文件系统，Compose 命令由受限测试处理器应答，未启动实际容器。此测试覆盖交互状态和命令、事件路径，无法替代真实模型、实际集群和鼠标键盘的现场验证。

### 自选的联网联调

默认测试不会读取外部凭据。先编译 Swift 测试包和本机 SSH 测试程序，完成编译后再把相应的凭据注入测试进程。请勿把凭据放入命令行、源代码或终端历史。

```sh
swift build --package-path macos --build-tests
export BLS_WORK_XCTEST="$(swift build --package-path macos --show-bin-path)/WorkTests.xctest"
cargo test -p ops-workbench --test ssh_e2e --no-run
```

在仓库根目录运行 `macos/Scripts/test-connections.sh`，指定下表中一种模式。脚本使用独立临时 HOME，结束后清理该目录。使用 OpenAI 的测试会产生 API 费用。

| 模式 | 环境变量 | 覆盖范围 |
| --- | --- | --- |
| `https` | `WORK_HTTPS_HOSTS`，多个主机名以逗号分隔 | HTTPS HEAD，记录状态码，不跟随重定向 |
| `ssh` | `WORK_SSH_HOST`、`WORK_SSH_USER`、`WORK_SSH_FINGERPRINT`，以及 `WORK_SSH_KEY_FILE` 或 `WORK_SSH_PASSWORD` | 主机指纹、一次性认证、随机回显、SFTP、PTY 打开与尺寸变化 |
| `openai` | `OPENAI_API_KEY`，可选 `OPENAI_MODEL` | 官方 API 连通和侧边聊天随机回显 |
| `work` | 上述 SSH 和模型变量，加上 `BLS_WORK_SSH_FIXTURE` 指向上一步 Cargo 输出的 ssh_e2e 可执行文件绝对路径 | SSH 断开后在独立工作区测试提问、跨会话切换、拒绝与批准，并核验目录和回执 |

SSH 端口默认 22，可通过 `WORK_SSH_PORT` 调整。私钥口令用 `WORK_SSH_PASSPHRASE` 提供。指纹须预先通过可信渠道核对，采用 SHA256 格式。工作流联调只把本机生成并经远端原样返回的随机校验码片段带入模型对话。模型只能使用本地回环测试服务器，目录写入内存文件系统。可选 `WORK_RENDER_DIR` 指定测试截图保存目录。

## 通用构建与发布

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
macos/Scripts/build-rust.sh
xcrun lipo -archs macos/Frameworks/libops_ffi.a
```

脚本在 `macos/Frameworks` 生成通用静态库、C 头和 modulemap。正式发布还需要安装 Developer ID Application 证书，预先把公证凭证和 Sparkle 的 EdDSA 私钥存入构建机钥匙串。

| 变量 | 用途 |
| --- | --- |
| `DEVELOPER_ID_APPLICATION`、`TEAM_ID` | 签名证书名称与团队 ID |
| `NOTARY_PROFILE` | notarytool 钥匙串配置名 |
| `BUILD_NUMBER` | 单调递增的正整数版本号 |
| `SPARKLE_FEED_URL`、`SPARKLE_PUBLIC_KEY` | HTTPS appcast 地址与 EdDSA 公钥 |
| `SPARKLE_SIGN_UPDATE` | 可选，用于覆盖 Sparkle 的 sign_update 工具路径 |

在发布环境中运行 `macos/Scripts/package-dmg.sh`。脚本读取根目录 package.json 的版本，构建并校验通用应用，签名 DMG，提交 Apple 公证并装订票据，最终输出 DMG 和 Sparkle 签名到 `target/macos-release`。脚本不会自动发布更新。对外发布时应将签名与长度写入对应 appcast 条目并托管最终 DMG。
