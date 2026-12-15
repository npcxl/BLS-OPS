## 中文

### 内置运维技能
- MCP 市场和对话菜单共用当前服务器的检测结果。重连后重新检测，检测失败时仍可使用基础技能，也可以手动重试。
- 修复市场把所有技能都显示为可用的问题。服务器安全巡检默认关闭，保留已有的手动选择。

### 外部 MCP 下载与连接
- 同一服务提供多种本地安装方式时，优先使用本机已就绪的运行环境。添加前可查看将运行的包或镜像。
- 市场列表和详情页统一检查运行环境。连接时显示等待时间，区分包下载、镜像拉取和握手失败，重试复用已有连接。

### 交互体验
- 各连接独立显示检测进度。工具开关保存失败时保留原设置，断开的连接会标明上次发现的工具。

### 普通模式数据库
- 修改连接参数后清除旧的库表缓存，测试 Redis 连接时保留当前连接和订阅。
- SQL 脚本在结果读取中断时停止后续语句并提示结果未知。切库失败后，重试仍使用原先选择的目标库。
- 修复表格分页行号偏移。翻页或筛选失败时清除旧页数据，可直接重试。

## English

### Built-in operations skills
- The MCP marketplace and chat menu now share checks for the current server. Reconnecting triggers a fresh check. If it fails, basic skills remain available and you can retry manually.
- Fixed the marketplace showing every skill as available. Server security checks remain off by default and existing manual choices are preserved.

### External MCP downloads and connections
- When a service offers several local packages, the marketplace prefers a runtime that is ready on your computer. You can see the package or image before adding it.
- Listings and details now apply the same runtime checks. Connections show elapsed time and distinguish package download, image pull and handshake failures. Retrying reuses the existing connection.

### Interaction improvements
- Each connection shows its own check progress. Tool switches keep their previous setting if saving fails, and disconnected services label previously discovered tools.

### Databases in Normal Mode
- Changing connection settings clears cached database and table lists. Testing Redis keeps the active connection and subscriptions intact.
- SQL scripts stop after an interrupted read and report an unknown outcome. Retrying a failed database switch keeps the selected target.
- Fixed incorrect row numbers across pages. If loading a page or applying a filter fails, the previous rows are cleared and you can retry in place.
