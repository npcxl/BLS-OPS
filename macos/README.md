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

首次启动用 ⌘, 配置 OpenAI 兼容模型，用 ⌘N 选择或添加服务器，核对 SSH 主机指纹后连接。⌘K 搜索，⌥⌘I 切换检查器，⇧↩ 换行，↩ 发送。等待确认时可用数字键选择并用 ⌘↩ 提交。Touch ID 是本机启动解锁选项。更新菜单只有在应用包配置了 HTTPS 源与公钥后才可用。

## 数据与操作边界

- 默认复用 `~/Library/Application Support/ops-workbench/ops-workbench.sqlite3` 和现有凭据存储。原生会话单独存放于 `native_workspaces`，旧 Tauri 对话保留在 `extreme_workspaces`。服务器、模型、任务记录和部分设置共享。两个客户端的自动化和安全检查都可能运行，建议一次使用一个客户端。
- 同一进程中切换对话会按任务 ID 更新后台事件和快照。退出后有工具步骤的任务通过历史检查点恢复，需要先重新连接服务器。应用退出期间不会运行定时任务。
- 已核验的只读改法可以生成操作经验。自动引用按服务器和同一请求的摘要精确匹配，30 天后过期。服务器专属用户记忆按服务器 ID 筛选。凭据和工具输出不写入自动经验。
- SFTP 预览把文件下载到独立临时目录。空格切换预览，单文件可拖到 Finder。文件变更显示 Rust 保存的脱敏 Diff。已验证的备份可生成还原请求，发送后按当前操作权限执行。
- 数据库面板提供只读连接、对象、历史、查询和监听。SQL 走 Rust Work 权限检查。Redis 支持键扫描和频道订阅。点击「引用到对话」仅把最多十行样本放进草稿，请检查后再发送。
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
