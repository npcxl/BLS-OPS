use super::*;

/// PostgreSQL 导出：按页 `simple_query`，逐行写 CSV，最后原子发布。
///
/// 与 SQLite 同一套"分页 + 逐行 + 原子发布"语义；差别只在执行层是文本协议，
/// 因此 `LIMIT/OFFSET` 与过滤值都是内联字面量（值来自用户输入，走
/// `dialect.string_literal` 转义）。
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_postgres_export(
    profile: Arc<ProfileRuntime>,
    request: ExportRequest,
    detail: Option<DbTableDetail>,
    task: Arc<ExportTask>,
    mut cancel_rx: watch::Receiver<bool>,
    part_path: std::path::PathBuf,
) {
    const BATCH_ROWS: u64 = 500;
    const MAX_ROWS: u64 = 10_000_000;

    let started = Instant::now();
    let target_path = std::path::PathBuf::from(&request.target_path);

    // 独立连接：导出不占用会话连接，也不受用户已打开事务的影响。
    let endpoint = super::super::driver::postgres::PostgresEndpoint {
        host: profile.endpoint.connect_host.clone(),
        port: profile.endpoint.connect_port,
        user: profile.endpoint.profile.username.clone(),
        password: profile.endpoint.password.clone(),
        database: profile
            .endpoint
            .profile
            .default_database
            .clone()
            .unwrap_or_default(),
    };
    let connect_timeout =
        std::time::Duration::from_millis(profile.endpoint.profile.connect_timeout_ms);
    let conn = match super::super::driver::PostgresConn::connect(&endpoint, connect_timeout).await {
        Ok(conn) => conn,
        Err(error) => {
            fail(&task, error, &part_path).await;
            return;
        }
    };
    // 一致性快照：跨页读取必须看到同一个 MVCC 快照，否则翻页会重复或漏行。
    if let Err(error) = conn
        .simple_query("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY", 0)
        .await
    {
        fail(&task, error, &part_path).await;
        return;
    }
    let adapter = match profile.adapter() {
        Ok(adapter) => adapter,
        Err(error) => {
            fail(&task, error, &part_path).await;
            return;
        }
    };
    let detail = match detail.as_ref() {
        Some(detail) => detail,
        None => {
            // 能力矩阵里 `export` 标的就是这条边界：只支持按表导出。
            // 说"自定义 SQL 未接入"，而不是让用户看到"表结构缺失"这种内部说法。
            fail(
                &task,
                DbErrorInfo::new(
                    "unsupported",
                    "PostgreSQL 的自定义 SQL 导出尚未接入：请按表导出",
                ),
                &part_path,
            )
            .await;
            return;
        }
    };
    let base = match literal_export_base(&adapter, &request, detail) {
        Ok(sql) => sql,
        Err(error) => {
            fail(&task, error, &part_path).await;
            return;
        }
    };
    let dialect = adapter.dialect();

    let file = match tokio::fs::File::create(&part_path).await {
        Ok(file) => file,
        Err(error) => {
            fail(
                &task,
                DbErrorInfo::new("config", format!("无法创建导出文件：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    };
    let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, file);
    let mut written: u64 = 0;

    let names = detail
        .columns
        .iter()
        .map(|column| column.name.clone())
        .collect();
    let mut encoder = match ExportEncoder::new(&request, names, adapter.dialect().clone()) {
        Ok(encoder) => encoder,
        Err(error) => {
            fail(&task, error, &part_path).await;
            return;
        }
    };
    match write_text(&mut writer, &encoder.header()).await {
        Ok(bytes) => written += bytes,
        Err(error) => {
            fail(
                &task,
                DbErrorInfo::new("config", format!("写导出文件失败：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    }

    let mut rows: u64 = 0;
    let mut offset: u64 = 0;
    let mut cancelled = false;
    let mut error_seen: Option<DbErrorInfo> = None;
    let mut limit_message: Option<String> = None;

    'outer: loop {
        if *cancel_rx.borrow() {
            cancelled = true;
            break;
        }
        let Some(limit_sql) = dialect.limit_offset(BATCH_ROWS, (offset > 0).then_some(offset))
        else {
            error_seen = Some(DbErrorInfo::new("query", "该引擎不支持 LIMIT 分页导出"));
            break;
        };
        let sql = format!("{base} {limit_sql}");
        // 查询执行期间也能取消：取消时向服务端发 CancelRequest，而不是等这一页读完。
        let sets = tokio::select! {
            changed = cancel_rx.changed() => {
                if changed.is_err() || *cancel_rx.borrow() {
                    cancelled = true;
                    let _ = conn.cancel().await;
                    break;
                }
                continue;
            }
            result = conn.simple_query(&sql, BATCH_ROWS + 1) => result,
        };
        let sets = match sets {
            Ok(sets) => sets,
            Err(error) => {
                error_seen = Some(error);
                break;
            }
        };
        let page = sets
            .into_iter()
            .next()
            .map(|set| set.rows)
            .unwrap_or_default();
        if page.is_empty() {
            break;
        }
        for row in &page {
            if *cancel_rx.borrow() {
                cancelled = true;
                break 'outer;
            }
            let line = match encoder.row(row) {
                Ok(line) => line,
                Err(error) => {
                    error_seen = Some(error);
                    break 'outer;
                }
            };
            match write_text(&mut writer, &line).await {
                Ok(bytes) => written += bytes,
                Err(error) => {
                    error_seen = Some(DbErrorInfo::new(
                        "config",
                        format!("写导出文件失败：{error}"),
                    ));
                    break 'outer;
                }
            }
            rows += 1;
            task.rows.store(rows, Ordering::Release);
            task.bytes.store(written, Ordering::Release);
            if let Some(limit) = request.max_rows.filter(|limit| *limit > 0) {
                if rows >= limit {
                    limit_message = Some(format!("已达行数上限 {limit}，导出提前结束"));
                    break 'outer;
                }
            }
        }
        if (page.len() as u64) < BATCH_ROWS {
            break;
        }
        offset += BATCH_ROWS;
        if offset >= MAX_ROWS {
            limit_message = Some(format!("导出超过 {MAX_ROWS} 行上限，已停止"));
            break;
        }
        let _ = writer.flush().await;
        tokio::task::yield_now().await;
    }

    if let Some(message) = limit_message {
        *task.message.write().await = Some(message);
    }
    if cancelled {
        let _ = writer.flush().await;
        let _ = tokio::fs::remove_file(&part_path).await;
        *task.state.write().await = "cancelled".to_string();
        *task.message.write().await = Some("导出已取消，临时文件已删除".to_string());
        return;
    }
    if let Some(error) = error_seen {
        let _ = writer.flush().await;
        fail(&task, error, &part_path).await;
        return;
    }

    match write_text(&mut writer, encoder.footer()).await {
        Ok(bytes) => written += bytes,
        Err(error) => {
            fail(
                &task,
                DbErrorInfo::new("config", format!("写导出文件失败：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    }
    if let Err(error) = writer.flush().await {
        fail(
            &task,
            DbErrorInfo::new("config", format!("刷新导出文件失败：{error}")),
            &part_path,
        )
        .await;
        return;
    }
    let file = writer.into_inner();
    if let Err(error) = file.sync_all().await {
        fail(
            &task,
            DbErrorInfo::new("config", format!("同步导出文件到磁盘失败：{error}")),
            &part_path,
        )
        .await;
        return;
    }
    drop(file);

    let backup = target_path.with_extension("bak-ops");
    let had_old = tokio::fs::try_exists(&target_path).await.unwrap_or(false);
    if had_old {
        if let Err(error) = tokio::fs::rename(&target_path, &backup).await {
            fail(
                &task,
                DbErrorInfo::new("config", format!("无法替换已有导出文件：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    }
    if let Err(error) = tokio::fs::rename(&part_path, &target_path).await {
        if had_old {
            let _ = tokio::fs::rename(&backup, &target_path).await;
        }
        fail(
            &task,
            DbErrorInfo::new("config", format!("发布导出文件失败：{error}")),
            &part_path,
        )
        .await;
        return;
    }
    if had_old {
        let _ = tokio::fs::remove_file(&backup).await;
    }

    task.bytes.store(written, Ordering::Release);
    *task.path.write().await = Some(target_path.to_string_lossy().to_string());
    *task.state.write().await = "completed".to_string();
    *task.message.write().await = Some(format!(
        "导出完成：{rows} 行，{written} 字节，耗时 {} ms（重新查询导出，数据可能与页面显示不同）",
        started.elapsed().as_millis()
    ));
}

/// SQLite 导出：按批分页读，逐行写 CSV，最后原子发布。
///
/// 不复用 MySQL 的流式循环（那是协议流），但**发布语义完全一致**：
/// 先写 `.part-`，`flush + sync_all` 成功后 rename；失败/取消都删临时文件。
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_sqlite_export(
    worker: Arc<SqliteWorker>,
    profile: Arc<ProfileRuntime>,
    request: ExportRequest,
    detail: Option<DbTableDetail>,
    task: Arc<ExportTask>,
    mut cancel_rx: watch::Receiver<bool>,
    part_path: std::path::PathBuf,
) {
    const BATCH_ROWS: u64 = 500;
    const BATCH_BYTES: usize = 32 * 1024 * 1024;
    const MAX_ROWS: u64 = 10_000_000;

    let started = Instant::now();
    let target_path = std::path::PathBuf::from(&request.target_path);

    let adapter = match profile.adapter() {
        Ok(adapter) => adapter,
        Err(error) => {
            fail(&task, error, &part_path).await;
            return;
        }
    };
    let detail = match detail.as_ref() {
        Some(detail) => detail,
        None => {
            fail(&task, DbErrorInfo::new("config", "表结构缺失"), &part_path).await;
            return;
        }
    };
    let base = match literal_export_base(&adapter, &request, detail) {
        Ok(sql) => sql,
        Err(error) => {
            fail(&task, error, &part_path).await;
            return;
        }
    };

    let file = match tokio::fs::File::create(&part_path).await {
        Ok(file) => file,
        Err(error) => {
            fail(
                &task,
                DbErrorInfo::new("config", format!("无法创建导出文件：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    };
    let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, file);
    let mut written: u64 = 0;

    let names = detail
        .columns
        .iter()
        .map(|column| column.name.clone())
        .collect();
    let mut encoder = match ExportEncoder::new(&request, names, adapter.dialect().clone()) {
        Ok(encoder) => encoder,
        Err(error) => {
            fail(&task, error, &part_path).await;
            return;
        }
    };
    match write_text(&mut writer, &encoder.header()).await {
        Ok(bytes) => written += bytes,
        Err(error) => {
            fail(
                &task,
                DbErrorInfo::new("config", format!("写导出文件失败：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    }

    let mut rows: u64 = 0;
    let mut offset: u64 = 0;
    let mut cancelled = false;
    let mut error_seen: Option<DbErrorInfo> = None;
    let mut limit_message: Option<String> = None;

    'outer: loop {
        if *cancel_rx.borrow() {
            cancelled = true;
            break;
        }
        let sql = format!("{base} LIMIT {BATCH_ROWS} OFFSET {offset}");
        let answer = match worker.query(&sql, BATCH_ROWS, BATCH_BYTES).await {
            Ok(answer) => answer,
            Err(error) => {
                error_seen = Some(error);
                break;
            }
        };
        // 预算截断会丢行：宁可报错，也不发布一个缺行的 CSV。
        if answer.truncated {
            error_seen = Some(DbErrorInfo::new(
                "budget",
                "导出批次超出内存预算：请增加过滤条件后重试（不会写入不完整的批次）",
            ));
            break;
        }
        if answer.rows.is_empty() {
            break;
        }
        for row in &answer.rows {
            if *cancel_rx.borrow() {
                cancelled = true;
                break 'outer;
            }
            let line = match encoder.row(row) {
                Ok(line) => line,
                Err(error) => {
                    error_seen = Some(error);
                    break 'outer;
                }
            };
            match write_text(&mut writer, &line).await {
                Ok(bytes) => written += bytes,
                Err(error) => {
                    error_seen = Some(DbErrorInfo::new(
                        "config",
                        format!("写导出文件失败：{error}"),
                    ));
                    break 'outer;
                }
            }
            rows += 1;
            task.rows.store(rows, Ordering::Release);
            task.bytes.store(written, Ordering::Release);
            if let Some(limit) = request.max_rows.filter(|limit| *limit > 0) {
                if rows >= limit {
                    limit_message = Some(format!("已达行数上限 {limit}，导出提前结束"));
                    break 'outer;
                }
            }
        }
        if (answer.rows.len() as u64) < BATCH_ROWS {
            break;
        }
        offset += BATCH_ROWS;
        if offset >= MAX_ROWS {
            limit_message = Some(format!("导出超过 {MAX_ROWS} 行上限，已停止"));
            break;
        }
        let _ = writer.flush().await;
        tokio::task::yield_now().await;
    }

    if let Some(message) = limit_message {
        *task.message.write().await = Some(message);
    }
    if cancelled {
        let _ = writer.flush().await;
        let _ = tokio::fs::remove_file(&part_path).await;
        *task.state.write().await = "cancelled".to_string();
        *task.message.write().await = Some("导出已取消，临时文件已删除".to_string());
        return;
    }
    if let Some(error) = error_seen {
        let _ = writer.flush().await;
        fail(&task, error, &part_path).await;
        return;
    }

    match write_text(&mut writer, encoder.footer()).await {
        Ok(bytes) => written += bytes,
        Err(error) => {
            fail(
                &task,
                DbErrorInfo::new("config", format!("写导出文件失败：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    }
    if let Err(error) = writer.flush().await {
        fail(
            &task,
            DbErrorInfo::new("config", format!("刷新导出文件失败：{error}")),
            &part_path,
        )
        .await;
        return;
    }
    let file = writer.into_inner();
    if let Err(error) = file.sync_all().await {
        fail(
            &task,
            DbErrorInfo::new("config", format!("同步导出文件到磁盘失败：{error}")),
            &part_path,
        )
        .await;
        return;
    }
    drop(file);

    // 原子发布：先把旧文件挪到 .bak，再改名；失败则恢复旧文件。
    let backup = target_path.with_extension("bak-ops");
    let had_old = tokio::fs::try_exists(&target_path).await.unwrap_or(false);
    if had_old {
        if let Err(error) = tokio::fs::rename(&target_path, &backup).await {
            fail(
                &task,
                DbErrorInfo::new("config", format!("无法替换已有导出文件：{error}")),
                &part_path,
            )
            .await;
            return;
        }
    }
    if let Err(error) = tokio::fs::rename(&part_path, &target_path).await {
        if had_old {
            let _ = tokio::fs::rename(&backup, &target_path).await;
        }
        fail(
            &task,
            DbErrorInfo::new("config", format!("发布导出文件失败：{error}")),
            &part_path,
        )
        .await;
        return;
    }
    if had_old {
        let _ = tokio::fs::remove_file(&backup).await;
    }

    task.bytes.store(written, Ordering::Release);
    *task.path.write().await = Some(target_path.to_string_lossy().to_string());
    *task.state.write().await = "completed".to_string();
    *task.message.write().await = Some(format!(
        "导出完成：{rows} 行，{written} 字节，耗时 {} ms（重新查询导出，数据可能与页面显示不同）",
        started.elapsed().as_millis()
    ));
}

pub(super) async fn write_text(
    writer: &mut tokio::io::BufWriter<tokio::fs::File>,
    text: &str,
) -> std::io::Result<u64> {
    writer.write_all(text.as_bytes()).await?;
    Ok(text.len() as u64)
}

pub(super) async fn fail(task: &ExportTask, error: DbErrorInfo, part_path: &std::path::Path) {
    *task.state.write().await = "failed".to_string();
    *task.message.write().await = Some(error.message.clone());
    *task.error.write().await = Some(error);
    if !part_path.as_os_str().is_empty() {
        let _ = tokio::fs::remove_file(part_path).await;
    }
}
