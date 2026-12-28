## 中文

### BLS-OPS Work 0.1.52 · Windows x64

- 新增当前用户安装包。首次请从托盘退出旧版，运行下方的 setup.exe。旧便携版需手动升级一次，原有会话、设置和凭据继续使用。
- 启动后自动检查并后台下载 Windows 原生版更新。设置出现红点后，打开「版本更新」查看进度，等待任务结束并保存草稿，再点「重启并更新」。
- 安装前验证更新清单签名和安装包哈希。替换时保留旧程序，新版启动失败且文件可替换时自动恢复。此签名用于应用内更新，安装程序没有 Windows 代码签名。
- 优化对话工作区、目标选择和托盘菜单，减少误提交自动化任务的情况。支持按项清理本地数据。

此版本仅适用于 Windows 原生 Work。Tauri 和 macOS 的更新通道保持独立。

## English

### BLS-OPS Work 0.1.52 · Windows x64

- Added a per-user installer. Quit the old version from the tray and run the setup.exe asset below. Older portable builds require this one manual upgrade. Existing conversations, settings and credentials carry over.
- Work checks for native Windows updates at launch and downloads them in the background. When a red dot appears on Settings, open Updates to view progress. Finish tasks and save drafts before choosing Restart and update.
- Work verifies the signed manifest and installer hash before installation. It retains the previous executable during replacement and restores it if startup fails and the files can be replaced. The signature protects in-app updates. The installer does not carry a Windows code signature.
- Improved the chat workspace, target selection and tray menu. Added safeguards against accidental automation submissions and selective local data cleanup.

This release is for native Windows Work only. Tauri and macOS use separate update channels.
