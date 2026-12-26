// ---------------------------------------------------------------------------
// 变更记录
// ---------------------------------------------------------------------------

/// `stage`：这条记录展示哪一版内容。
/// * `proposed` —— 拟修改（还没写）；
/// * `actual`   —— 服务器上实际回读的结果；
/// * `none`     —— 没有可展示的 Diff（未采集 / 读取失败 / 二进制）。
#[derive(Debug, Clone)]
pub struct ChangeRecord {
    pub id: String,
    pub task_id: String,
    pub call_id: String,
    pub step_index: u32,
    pub workspace_id: Option<String>,
    pub server_id: Option<String>,
    pub server: String,
    pub tool: String,
    pub path: String,
    pub status: String,
    pub stage: String,
    pub before: Option<FileSnapshot>,
    pub proposed: String,
    pub actual: Option<FileSnapshot>,
    /// 工具提交的内容是否已脱敏（影响展示提示）。
    pub redacted: bool,
    pub backup_path: Option<String>,
    /// 备份是否**已被验证存在**（只有写入成功后 `cp` 的标记才作数）。
    pub backup_verified: bool,
    pub note: Option<String>,
    /// 这条记录是"该操作未采集文件差异"的说明项（普通 shell）。
    pub uncollected: bool,
    /// 已确认发生变化、但**没有逐行差异**时的原因（新增空文件 / 二进制已修改 /
    /// 敏感内容已变化…）。界面在没有 `+N / -N` 时用它代替计数。
    pub reason: Option<String>,
    /// 缓存的增删行数：列表要显示 `+N / -N`，但不能为每条记录跑一次逐行比较。
    ///
    /// 内容变化（写入预览 / 回读完成）时由 [`ChangeRecord::recount`] 重算。
    pub additions: u32,
    pub deletions: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ChangeRecord {
    /// 能不能逐行比较。
    ///
    /// **读不到原文就不比较**：把"没读到"当成空文件会凭空生成一份"全新增"的假 Diff。
    fn comparable(&self) -> bool {
        // 没有原文做基准就没有可信的 Diff：宁可显示"未采集"，也不生成"全新增"。
        let before_ok = self
            .before
            .as_ref()
            .is_some_and(|snapshot| snapshot.comparable());
        match self.stage.as_str() {
            "actual" => {
                before_ok
                    && self
                        .actual
                        .as_ref()
                        .is_some_and(|snapshot| snapshot.comparable())
            }
            "proposed" => before_ok,
            _ => false,
        }
    }

    fn diff(&self) -> FileDiff {
        if !self.comparable() {
            return FileDiff::default();
        }
        let before = self
            .before
            .as_ref()
            .map(|snapshot| snapshot.content.as_str())
            .unwrap_or("");
        let after = match self.stage.as_str() {
            "actual" => self.actual.as_ref().map(|item| item.content.as_str()),
            _ => Some(self.proposed.as_str()),
        };
        let Some(after) = after else {
            return FileDiff::default();
        };
        diff_lines(before, after)
    }

    /// 内容变了就重算一次增删行数（缓存给列表用）。
    pub fn recount(&mut self) {
        let diff = self.diff();
        self.additions = diff.additions;
        self.deletions = diff.deletions;
    }

    pub fn summary(&self) -> FileChangeSummary {
        let exists = match self.stage.as_str() {
            "actual" => self.actual.as_ref().is_some_and(|item| item.exists),
            _ => self.before.as_ref().is_some_and(|item| item.exists),
        };
        FileChangeSummary {
            id: self.id.clone(),
            task_id: self.task_id.clone(),
            call_id: self.call_id.clone(),
            step_index: self.step_index,
            workspace_id: self.workspace_id.clone(),
            server: self.server.clone(),
            server_id: self.server_id.clone(),
            tool: self.tool.clone(),
            path: self.path.clone(),
            status: self.status.clone(),
            stage: self.stage.clone(),
            created: self.before.as_ref().is_some_and(|item| !item.exists),
            binary: self.binary(),
            too_large: self.too_large(),
            additions: self.additions as i64,
            deletions: self.deletions as i64,
            diff_ready: self.comparable(),
            backup_path: self.backup_path.clone(),
            backup_verified: self.backup_verified,
            can_open: exists,
            uncollected: self.uncollected,
            note: self.note.clone(),
            reason: self.reason.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    fn binary(&self) -> bool {
        self.before.as_ref().is_some_and(|item| item.binary)
            || self.actual.as_ref().is_some_and(|item| item.binary)
    }

    fn too_large(&self) -> bool {
        self.before.as_ref().is_some_and(|item| item.too_large)
            || self.actual.as_ref().is_some_and(|item| item.too_large)
    }

    pub fn detail(&self) -> FileChangeDetail {
        let mut limits: Vec<String> = Vec::new();
        if self.binary() {
            limits.push("二进制文件：只显示指纹与大小，不做逐行比较".to_string());
        }
        if self.too_large() {
            limits.push(format!(
                "文件超过 {} KB：未抓取正文，不生成逐行 Diff",
                MAX_SNAPSHOT_BYTES / 1024
            ));
        }
        if self.redacted {
            limits.push("密码 / 令牌等敏感内容已脱敏，Diff 中显示为 ***".to_string());
        }
        if let Some(note) = &self.note {
            if !limits.contains(note) {
                limits.push(note.clone());
            }
        }
        let diff = self.diff();
        if let Some(note) = &diff.note {
            if !limits.contains(note) {
                limits.push(note.clone());
            }
        }
        let comparable = self.comparable();
        let before_text = comparable
            .then(|| self.before.as_ref().map(|item| item.content.clone()))
            .flatten();
        let after_text = comparable
            .then(|| match self.stage.as_str() {
                "actual" => self.actual.as_ref().map(|item| item.content.clone()),
                "proposed" => Some(self.proposed.clone()),
                _ => None,
            })
            .flatten();
        // 详情里的计数以刚算出的 Diff 为准（与正文逐行一致）。
        let mut summary = self.summary();
        if comparable {
            summary.additions = diff.additions as i64;
            summary.deletions = diff.deletions as i64;
        }
        FileChangeDetail {
            summary,
            before: self.before.as_ref().map(|item| SnapshotView {
                exists: item.exists,
                path: item.path.clone(),
                sha: item.sha.clone(),
                size: item.size,
                binary: item.binary,
                too_large: item.too_large,
                note: item.note.clone(),
            }),
            after: self.actual.as_ref().map(|item| SnapshotView {
                exists: item.exists,
                path: item.path.clone(),
                sha: item.sha.clone(),
                size: item.size,
                binary: item.binary,
                too_large: item.too_large,
                note: item.note.clone(),
            }),
            diff,
            before_text,
            after_text,
            limits,
            redacted: self.redacted,
        }
    }
}

/// 变更列表项：**只带标识与摘要**，正文按需用 [`FileChangeDetail`] 取。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeSummary {
    pub id: String,
    pub task_id: String,
    pub call_id: String,
    pub step_index: u32,
    pub workspace_id: Option<String>,
    pub server: String,
    pub server_id: Option<String>,
    pub tool: String,
    pub path: String,
    /// `proposed` / `written` / `unchanged` / `write_failed` / `readback_failed` /
    /// `rejected` / `withdrawn` / `stale` / `uncollected` / `unavailable`
    pub status: String,
    /// `proposed` / `actual` / `none`。
    pub stage: String,
    /// 修改前不存在 = 全新增。
    pub created: bool,
    pub binary: bool,
    pub too_large: bool,
    pub additions: i64,
    pub deletions: i64,
    /// 有没有可逐行展示的 Diff。
    pub diff_ready: bool,
    pub backup_path: Option<String>,
    /// 备份**已验证存在**（只是计划中的备份名为 false）。
    pub backup_verified: bool,
    /// 目标文件在最近一次回读里确认存在。
    pub can_open: bool,
    /// 普通 shell 之类的"未采集差异"说明项。
    pub uncollected: bool,
    /// 已确认变化、但没有逐行差异时的原因（新增空文件 / 二进制已修改 / 敏感内容已变化）。
    ///
    /// 老数据里没有这个字段（`serde(default)`）；界面在计数为 0 时用它代替 `+0 -0`。
    #[serde(default)]
    pub reason: Option<String>,
    pub note: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotView {
    pub exists: bool,
    pub path: String,
    pub sha: String,
    pub size: u64,
    pub binary: bool,
    pub too_large: bool,
    pub note: Option<String>,
}

/// 按需加载的 Diff 正文。历史记录用的是**当时的快照**，不会随服务器再变。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeDetail {
    pub summary: FileChangeSummary,
    pub before: Option<SnapshotView>,
    pub after: Option<SnapshotView>,
    pub diff: FileDiff,
    /// 两版正文（已脱敏）：界面用它展开被折叠的未修改长段。
    ///
    /// 只有能逐行比较时才带；二进制 / 过大 / 未采集的内容不会出现在这里。
    pub before_text: Option<String>,
    pub after_text: Option<String>,
    /// 可见的限制说明（二进制 / 过大 / 脱敏 / 回读失败…）。
    pub limits: Vec<String>,
    pub redacted: bool,
}

/// 新建一条变更记录用的草稿。
pub struct ChangeDraft {
    pub id: String,
    pub task_id: String,
    pub call_id: String,
    pub step_index: u32,
    pub workspace_id: Option<String>,
    pub server_id: Option<String>,
    pub server: String,
    pub tool: String,
    pub path: String,
}

/// 落库的历史变更：摘要 + 当时的 Diff 正文（已脱敏、已限长）。
///
/// 应用重启后内存注册表是空的：打开历史任务时用它把同一条记录原样放回来，
/// id 不变，面板照旧按 changeId 取详情。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredChange {
    pub summary: FileChangeSummary,
    pub detail: FileChangeDetail,
}

/// 落库前单份正文的截断上限（脱敏在前，这里只防体积）。
pub const MAX_STORED_TEXT_BYTES: usize = 64 * 1024;
/// 落库前单条记录保留的 Diff 行数上限。
const MAX_STORED_HUNK_LINES: usize = 2_000;

impl StoredChange {
    pub fn from_record(record: &ChangeRecord) -> Self {
        let mut detail = record.detail();
        detail.before_text = clip_text(detail.before_text);
        detail.after_text = clip_text(detail.after_text);
        let mut kept = 0usize;
        detail.diff.hunks = detail
            .diff
            .hunks
            .into_iter()
            .filter_map(|mut hunk| {
                if kept >= MAX_STORED_HUNK_LINES {
                    return None;
                }
                let room = MAX_STORED_HUNK_LINES - kept;
                hunk.lines.truncate(room);
                kept += hunk.lines.len();
                Some(hunk)
            })
            .collect();
        Self {
            summary: record.summary(),
            detail,
        }
    }
}

fn clip_text(text: Option<String>) -> Option<String> {
    text.map(|value| {
        if value.len() <= MAX_STORED_TEXT_BYTES {
            return value;
        }
        let mut cut = MAX_STORED_TEXT_BYTES;
        while cut > 0 && !value.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}\n…（历史 Diff 已截断）", &value[..cut])
    })
}

/// 一次运行的**净变化**结果。
///
/// 与逐条列表分开是有意的：`rows` 为空既可能表示"本轮确实没有净变化"，
/// 也可能表示"内存里没有本轮记录"。`available` 把这两种情况分开，
/// 界面据此决定显示「本轮无文件净变化」还是回落到逐条历史。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetChangeSet {
    /// 有没有可用于计算净变化的本轮记录（重启后为 false）。
    pub available: bool,
    /// 有净变化 / 未确认 / 未采集的条目；无净变化的已经被剔除。
    pub rows: Vec<FileChangeSummary>,
    /// 被剔除的「无净变化」路径数（原样保存 / A→B→A / 写失败但没有改动）。
    pub unchanged: usize,
}

/// 一条路径的净变化结论：决定它要不要出现在默认列表里。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NetVerdict {
    /// 有净变化（含"确认变了但没有逐行差异"）。
    Changed,
    /// 首末一致：隐藏。
    Unchanged,
    /// 拿不到可信的最终状态：照常显示，但不算已确认变更。
    Unconfirmed,
}

/// 存在状态 + 类型 + 指纹的比较结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NetDiff {
    Same,
    Created,
    Deleted,
    Modified,
    TypeChanged,
    /// 缺指纹，判断不了（过大 / 只读到元信息）。
    Unknown,
}

fn net_diff(before: &FileSnapshot, after: &FileSnapshot) -> NetDiff {
    if before.is_dir != after.is_dir {
        return NetDiff::TypeChanged;
    }
    match (before.exists, after.exists) {
        (false, false) => NetDiff::Same,
        (false, true) => NetDiff::Created,
        (true, false) => NetDiff::Deleted,
        (true, true) => {
            if before.is_dir {
                // 目录只看存在性：目录里的文件按各自路径单独记账。
                return NetDiff::Same;
            }
            if !before.sha.is_empty() && !after.sha.is_empty() {
                return if before.sha == after.sha {
                    NetDiff::Same
                } else {
                    NetDiff::Modified
                };
            }
            // 没有正文就没有指纹：大小不同能确定改了，大小相同不能证明没改。
            if before.too_large || after.too_large {
                if before.size == after.size {
                    NetDiff::Unknown
                } else {
                    NetDiff::Modified
                }
            } else {
                NetDiff::Unknown
            }
        }
    }
}

/// 已确认变化、但没有逐行差异时的原因文案。
fn net_reason(
    before: &FileSnapshot,
    after: &FileSnapshot,
    diff: NetDiff,
    additions: u32,
    deletions: u32,
) -> Option<String> {
    if before.is_dir || after.is_dir {
        return Some("目标是目录：只记录存在状态".to_string());
    }
    if before.binary || after.binary {
        return Some("二进制已修改（只记录指纹与大小）".to_string());
    }
    if before.too_large || after.too_large {
        return Some("文件超过 256 KB：只确认了大小，未逐行比较".to_string());
    }
    match diff {
        NetDiff::Created if after.size == 0 => Some("新增空文件".to_string()),
        NetDiff::Deleted if before.size == 0 => Some("删除空文件".to_string()),
        NetDiff::TypeChanged => Some("文件类型发生了变化（文件 ↔ 目录）".to_string()),
        _ if additions == 0 && deletions == 0 => Some(if before.redacted || after.redacted {
            "敏感内容已变化，差异已隐藏".to_string()
        } else {
            "内容已变化，但没有逐行差异".to_string()
        }),
        _ => None,
    }
}

/// 变更记录注册表：**会话级内存**，按 taskId / workspaceId 查询。
///
/// 历史 Diff 保留当时的快照；服务器上的文件之后再改，这里也不会跟着变。
/// `history` 是从任务历史恢复的只读记录：内存里有同 id 的记录时以内存为准。
#[derive(Debug, Clone, Default)]
pub struct ChangeRegistry {
    records: Arc<Mutex<Vec<ChangeRecord>>>,
    history: Arc<Mutex<std::collections::HashMap<String, StoredChange>>>,
}

impl ChangeRegistry {
    pub fn create(&self, draft: ChangeDraft, status: &str, stage: &str) -> String {
        let now = crate::db::AppDb::now();
        let record = ChangeRecord {
            id: draft.id.clone(),
            task_id: draft.task_id,
            call_id: draft.call_id,
            step_index: draft.step_index,
            workspace_id: draft.workspace_id,
            server_id: draft.server_id,
            server: draft.server,
            tool: draft.tool,
            path: draft.path,
            status: status.to_string(),
            stage: stage.to_string(),
            before: None,
            proposed: String::new(),
            actual: None,
            redacted: false,
            backup_path: None,
            backup_verified: false,
            note: None,
            uncollected: false,
            reason: None,
            additions: 0,
            deletions: 0,
            created_at: now,
            updated_at: now,
        };
        if let Ok(mut records) = self.records.lock() {
            records.push(record);
            if records.len() > RETAIN_RECORDS {
                let drop = records.len() - RETAIN_RECORDS;
                records.drain(0..drop);
            }
        }
        draft.id
    }

    pub fn update<F: FnOnce(&mut ChangeRecord)>(&self, id: &str, change: F) {
        if let Ok(mut records) = self.records.lock() {
            if let Some(record) = records.iter_mut().find(|record| record.id == id) {
                change(record);
                record.updated_at = crate::db::AppDb::now();
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<FileChangeSummary> {
        let live = self.records.lock().ok().and_then(|records| {
            records
                .iter()
                .find(|record| record.id == id)
                .map(|record| record.summary())
        });
        if live.is_some() {
            return live;
        }
        self.history
            .lock()
            .ok()
            .and_then(|history| history.get(id).map(|item| item.summary.clone()))
    }

    /// 这个任务下的全部记录（落库时用）。
    pub fn records_for_task(&self, task_id: &str) -> Vec<ChangeRecord> {
        self.records
            .lock()
            .map(|records| {
                records
                    .iter()
                    .filter(|record| record.task_id == task_id)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /**
     * 本轮**净变化**：同一路径只留一条，前 = 首次操作前，后 = 最后一次验证后。
     *
     * 面板默认显示这个：一轮里同一文件改三次，列表只出现一行，增删行按
     * "第一次操作前 → 最后一次回读后"统计，不会把三次的增删累加。
     *
     * **前后一致的文件不出现在结果里**（原样保存 / A→B→A / 写失败但没有改动），
     * 只把数量放进 `unchanged`。所以 `rows` 为空且 `available=true` 表示
     * "本轮确实没有净变化"，与"内存里没有本轮记录"（`available=false`）是两件事。
     */
    pub fn net_changes(&self, workspace_id: Option<&str>, task_id: &str) -> NetChangeSet {
        let Ok(records) = self.records.lock() else {
            return NetChangeSet::default();
        };
        let mut groups: Vec<(String, Vec<ChangeRecord>)> = Vec::new();
        let mut total = 0usize;
        for record in records.iter().filter(|item| item.task_id == task_id) {
            if workspace_id.is_some_and(|space| record.workspace_id.as_deref() != Some(space)) {
                continue;
            }
            total += 1;
            // 未采集的占位没有路径，按记录自身分组（不合并）。
            let key = if record.path.is_empty() {
                format!("\u{0}{}", record.id)
            } else {
                record.path.clone()
            };
            match groups.iter_mut().find(|(item, _)| item == &key) {
                Some((_, group)) => group.push(record.clone()),
                None => groups.push((key, vec![record.clone()])),
            }
        }
        if total == 0 {
            // 内存里没有本轮记录（重启后看历史 / 还没跑过）：不能报告"无净变化"。
            return NetChangeSet::default();
        }
        let mut rows: Vec<FileChangeSummary> = Vec::new();
        let mut unchanged = 0usize;
        for (key, group) in &groups {
            let (record, verdict) = self.net_record(task_id, key, group);
            match verdict {
                NetVerdict::Unchanged => unchanged += 1,
                _ => rows.push(record.summary()),
            }
        }
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        NetChangeSet {
            available: true,
            rows,
            unchanged,
        }
    }

    /// 一条路径的净变化：**用存在状态、类型与可信指纹判定**，不看逐条记录的
    /// 增删行累加。
    fn net_record(
        &self,
        task_id: &str,
        key: &str,
        group: &[ChangeRecord],
    ) -> (ChangeRecord, NetVerdict) {
        let net_id = format!("{NET_PREFIX}{task_id}:{key}");

        // 未采集的占位（普通 shell / 读不到快照）：原样展示，不参与净变化判定。
        if group.iter().all(|record| record.uncollected) {
            let mut record = group[group.len() - 1].clone();
            record.id = net_id;
            record.reason = Some("未采集文件差异：这次操作没有可比对的前后快照".to_string());
            return (record, NetVerdict::Unconfirmed);
        }

        // 只有真正执行过的写操作会动服务器：拟修改 / 被拒 / 撤回 / 作废都不算。
        let executed: Vec<&ChangeRecord> = group
            .iter()
            .filter(|record| {
                matches!(
                    record.status.as_str(),
                    "written" | "unchanged" | "write_failed" | "readback_failed" | "unavailable"
                )
            })
            .collect();
        if executed.is_empty() {
            // 全是被拒或还在等确认的预览：本轮没有任何被应用的变化。
            let mut net = group[group.len() - 1].clone();
            net.id = net_id;
            return (net, NetVerdict::Unchanged);
        }

        let first = executed[0];
        let last = executed[executed.len() - 1];
        let baseline = first.before.clone();
        let final_state = last.actual.clone();
        let tries = executed.len();
        let tries_note =
            (tries > 1).then(|| format!("本轮共 {tries} 次修改：对比首次操作前与最后一次验证后"));

        let mut net = last.clone();
        net.id = net_id;
        net.task_id = task_id.to_string();
        net.before = baseline.clone();
        net.actual = None;
        net.reason = None;
        net.stage = "none".to_string();
        net.note = tries_note;

        let missing_baseline = baseline.is_none();
        let (before, after) = match (baseline, final_state) {
            (Some(before), Some(after)) => (before, after),
            _ => {
                /*
                 * 最后一次操作**自己没有可信回读**：更早的快照不能拿来当最终状态
                 * —— 那会把"中间那次成功"伪装成"这轮最终结果"。
                 */
                net.status = if last.status == "unavailable" {
                    "unavailable".to_string()
                } else {
                    "readback_failed".to_string()
                };
                net.additions = 0;
                net.deletions = 0;
                net.reason = Some(if missing_baseline {
                    "没有可用的写入前快照：无法判断净变化".to_string()
                } else {
                    "最终状态未确认：最后一次回读失败，未用更早的快照代替".to_string()
                });
                return (net, NetVerdict::Unconfirmed);
            }
        };

        let diff = net_diff(&before, &after);
        net.actual = Some(after.clone());
        net.stage = "actual".to_string();

        match diff {
            NetDiff::Same => {
                // 首末一致（原样保存 / A→B→A / 写失败但没有改动）：默认列表隐藏。
                net.status = "unchanged".to_string();
                net.additions = 0;
                net.deletions = 0;
                return (net, NetVerdict::Unchanged);
            }
            NetDiff::Unknown => {
                // 没有指纹（过大 / 只读到元信息）：存在不等于内容没变，别假装已确认。
                net.status = "unavailable".to_string();
                net.additions = 0;
                net.deletions = 0;
                net.reason =
                    Some("缺少可信指纹：只确认了文件存在，无法判断内容是否变化".to_string());
                return (net, NetVerdict::Unconfirmed);
            }
            _ => {}
        }

        net.status = if diff == NetDiff::Deleted {
            "deleted".to_string()
        } else {
            "written".to_string()
        };
        net.recount();
        // 二进制 / 过大 / 目录没有逐行差异：不画 +N/-N，改成一句原因。
        if !net.comparable() {
            net.additions = 0;
            net.deletions = 0;
        }
        net.reason = net_reason(&before, &after, diff, net.additions, net.deletions);
        (net, NetVerdict::Changed)
    }

    /// 把历史落库的记录放回可查询状态：id 不变，已有同 id 的内存记录时不覆盖。
    pub fn remember(&self, stored: Vec<StoredChange>) {
        let Ok(mut history) = self.history.lock() else {
            return;
        };
        for item in stored {
            history.entry(item.summary.id.clone()).or_insert(item);
        }
    }

    /// 取一条完整记录（执行器核对版本时要用 `before` 的指纹与内容）。
    pub fn record(&self, id: &str) -> Option<ChangeRecord> {
        self.records
            .lock()
            .ok()
            .and_then(|records| records.iter().find(|record| record.id == id).cloned())
    }

    pub fn detail(&self, id: &str) -> Option<FileChangeDetail> {
        // 净变化是即时算出来的：id 里带着任务与路径，取详情时按同样规则重算。
        if let Some(rest) = id.strip_prefix(NET_PREFIX) {
            let (task, key) = rest.split_once(':')?;
            let records = self.records.lock().ok()?;
            let group: Vec<ChangeRecord> = records
                .iter()
                .filter(|item| item.task_id == task)
                .filter(|item| {
                    if item.path.is_empty() {
                        format!("\u{0}{}", item.id) == key
                    } else {
                        item.path == key
                    }
                })
                .cloned()
                .collect();
            if group.is_empty() {
                return None;
            }
            return Some(self.net_record(task, key, &group).0.detail());
        }
        let live = self.records.lock().ok().and_then(|records| {
            records
                .iter()
                .find(|record| record.id == id)
                .map(|record| record.detail())
        });
        if live.is_some() {
            return live;
        }
        self.history
            .lock()
            .ok()
            .and_then(|history| history.get(id).map(|item| item.detail.clone()))
    }

    /// 按对话 / 任务列出：**新的在前**，同一任务内按步骤顺序。
    pub fn list(
        &self,
        workspace_id: Option<&str>,
        task_id: Option<&str>,
    ) -> Vec<FileChangeSummary> {
        let Ok(records) = self.records.lock() else {
            return Vec::new();
        };
        let mut out: Vec<FileChangeSummary> = records
            .iter()
            .filter(|record| {
                task_id.is_none_or(|task| record.task_id == task)
                    && workspace_id
                        .is_none_or(|space| record.workspace_id.as_deref() == Some(space))
            })
            .map(|record| record.summary())
            .collect();
        // 历史记录（应用重启后从任务历史恢复）也参与筛选；同 id 以内存为准。
        if let Ok(history) = self.history.lock() {
            for item in history.values() {
                let summary = &item.summary;
                if out.iter().any(|live| live.id == summary.id) {
                    continue;
                }
                if !task_id.is_none_or(|task| summary.task_id == task) {
                    continue;
                }
                if !workspace_id.is_none_or(|space| summary.workspace_id.as_deref() == Some(space))
                {
                    continue;
                }
                out.push(summary.clone());
            }
        }
        out.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.step_index.cmp(&a.step_index))
        });
        out
    }
}
