# Airlock Windows 原生版升级

Windows 原生版在 `win-dev` 开发。便携包使用 `Airlock-Windows-<版本>-x64-<提交>.zip`。可执行文件保留 `bls-ops-windows.exe`，安装路径、卸载注册表项、登录启动项、单实例锁和通知身份继续沿用原值。不要手工清空旧数据或凭据。

## 更名过渡

1. 首个更名版本使用 `win-work-v<版本>` 标签。安装器界面显示 Airlock，文件名仍为 `bls-ops-windows-work-<版本>-x86_64-setup.exe`。工作流将同一份签名清单写入 `win-work-updates` 分支的 `windows-work.json` 和 `airlock-windows.json`。
2. 确认过渡版覆盖安装和更新成功后，更高版本才使用 `airlock-win-v<版本>` 标签，安装包改为 `airlock-windows-<版本>-x86_64-setup.exe`。此时仅推进 `airlock-windows.json`。`windows-work.json` 保留上一个过渡版本，旧客户端可以先升级到过渡版。
3. 两类 GitHub Release 都附带 `windows-work.json`。只要新清单存在，客户端和官网就校验新清单。仅当新地址返回 404 时，才读取旧清单。不能用历史清单绕过签名或哈希校验。Tauri 的 `latest.json` 不参与本流程。

发布前同步根目录 `RELEASE_NOTES.md` 与 `crates/app/WINDOWS_NOTES.md` 的中英文内容，使用高于已发布版本的 Cargo 版本。手动运行 Windows 工作流仅生成构建产物。安装器签名清单与 Windows 程序代码签名是两种不同的校验。
