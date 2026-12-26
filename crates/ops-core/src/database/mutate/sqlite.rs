use super::*;

/// SQLite 写入：`BEGIN` → 逐行执行 → `COMMIT`；影响行数不是 1 就回滚。
#[allow(clippy::too_many_arguments)]
pub(super) async fn apply_sqlite(
    profile: &ProfileRuntime,
    session: &SessionEntry,
    detail: &DbTableDetail,
    key_columns: &[String],
    request: &MutationRequest,
    started: std::time::Instant,
    transactional: bool,
) -> Result<(MutationResult, DbSessionInfo), DbErrorInfo> {
    let adapter = profile.adapter()?;
    let dialect = adapter.dialect();
    let qualified = dialect.qualified(Some(&detail.database), &detail.table)?;
    let worker = session.acquire_sqlite().await?;

    if transactional {
        if let Err(error) = worker.execute("BEGIN").await {
            session
                .release_sqlite(worker, true, TransactionState::None)
                .await;
            return Err(error);
        }
    }

    let mut outcomes: Vec<MutationRowOutcome> = Vec::new();
    let mut failure: Option<DbErrorInfo> = None;

    for (index, row) in request.rows.iter().enumerate() {
        let sql = match literal_row_sql(&adapter, &qualified, key_columns, row) {
            Ok(sql) => sql,
            Err(error) => {
                failure = Some(error);
                break;
            }
        };
        match worker.execute(&sql).await {
            Ok(answer) => {
                if answer.affected_rows != 1 {
                    outcomes.push(MutationRowOutcome {
                        index,
                        kind: row.kind.clone(),
                        affected_rows: answer.affected_rows.max(0) as u64,
                        status: "conflict".to_string(),
                        error: Some(DbErrorInfo::new(
                            "query",
                            if answer.affected_rows == 0 {
                                "没有匹配到这一行：可能已被其他会话修改/删除，或并发校验列的值已变化（可重试「跳过并发校验」）"
                            } else {
                                "影响行数超过 1：唯一键不再唯一，已停止"
                            },
                        )),
                    });
                    failure = Some(DbErrorInfo::new(
                        "query",
                        if answer.affected_rows == 0 {
                            "单行修改没有匹配到目标行：可能是并发修改/删除，或并发校验列已变化"
                        } else {
                            "单行修改影响多行：唯一键约束可能已损坏"
                        },
                    ));
                    break;
                }
                outcomes.push(MutationRowOutcome {
                    index,
                    kind: row.kind.clone(),
                    affected_rows: answer.affected_rows as u64,
                    status: "applied".to_string(),
                    error: None,
                });
            }
            Err(error) => {
                outcomes.push(MutationRowOutcome {
                    index,
                    kind: row.kind.clone(),
                    affected_rows: 0,
                    status: "failed".to_string(),
                    error: Some(error.clone()),
                });
                failure = Some(error);
                break;
            }
        }
    }

    let committed_rows = outcomes
        .iter()
        .filter(|outcome| outcome.status == "applied")
        .count() as u64;

    if failure.is_some() {
        let rollback_failed = if transactional {
            worker.execute("ROLLBACK").await.is_err()
        } else {
            false
        };
        if rollback_failed {
            // 回滚失败：事务可能还开着，绝不能报告"已回滚"。
            session
                .release_sqlite(worker, false, TransactionState::Unknown)
                .await;
            return Ok((
                MutationResult {
                    state: "outcome_unknown".to_string(),
                    outcomes,
                    committed_rows: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    transactional,
                    warning: Some(
                        "ROLLBACK 失败：事务可能仍未结束，结果未知；已丢弃会话，请重新连接后核对数据"
                            .to_string(),
                    ),
                    verify_hint: Some(verify_hint(dialect, detail, request)),
                },
                session.info().await,
            ));
        }
        for outcome in &mut outcomes {
            if outcome.status == "applied" {
                outcome.status = "rolled_back".to_string();
            }
        }
        session
            .release_sqlite(worker, true, TransactionState::None)
            .await;
        return Ok((
            MutationResult {
                state: "rolled_back".to_string(),
                outcomes,
                committed_rows: 0,
                elapsed_ms: started.elapsed().as_millis() as u64,
                transactional,
                warning: None,
                verify_hint: Some(verify_hint(dialect, detail, request)),
            },
            session.info().await,
        ));
    }

    if transactional {
        if let Err(error) = worker.execute("COMMIT").await {
            // COMMIT 失败时事务可能已提交，也可能没有：不能猜。
            session
                .release_sqlite(worker, false, TransactionState::Unknown)
                .await;
            return Ok((
                MutationResult {
                    state: "outcome_unknown".to_string(),
                    outcomes,
                    committed_rows: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    transactional,
                    warning: Some(format!(
                        "COMMIT 失败（{error}）：事务结果未知，不要自动重试"
                    )),
                    verify_hint: Some(verify_hint(dialect, detail, request)),
                },
                session.info().await,
            ));
        }
    }

    session
        .release_sqlite(worker, true, TransactionState::None)
        .await;
    Ok((
        MutationResult {
            state: "committed".to_string(),
            outcomes,
            committed_rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            transactional,
            warning: None,
            verify_hint: None,
        },
        session.info().await,
    ))
}

pub(super) async fn execute_row(
    adapter: &AdapterSet,
    conn: &mut Conn,
    detail: &DbTableDetail,
    key_columns: &[String],
    row: &RowMutation,
) -> Result<u64, DbErrorInfo> {
    let dialect = adapter.dialect();
    let qualified = dialect.qualified(Some(&detail.database), &detail.table)?;

    match row.kind.as_str() {
        "insert" => {
            let mut columns = Vec::new();
            let mut placeholders = Vec::new();
            let mut binder = Binder::new(dialect);
            for assignment in &row.values {
                columns.push(dialect.quote(&assignment.column)?);
                match &assignment.value {
                    AssignValue::Null => placeholders.push("NULL".to_string()),
                    AssignValue::Default => placeholders.push("DEFAULT".to_string()),
                    AssignValue::Value { value } => {
                        placeholders.push(bind_text(&mut binder, value));
                    }
                }
            }
            if columns.is_empty() {
                return Err(DbErrorInfo::new(
                    "query",
                    "新增行没有任何列值：请使用 DEFAULT VALUES 之外的显式列",
                ));
            }
            let sql = format!(
                "INSERT INTO {qualified} ({}) VALUES ({})",
                columns.join(", "),
                placeholders.join(", ")
            );
            conn.exec_drop(sql, Params::Positional(binder.params))
                .await
                .map_err(|error| map_error(&error, "query"))?;
            Ok(conn.affected_rows())
        }
        "update" => {
            let key = row
                .key
                .as_ref()
                .ok_or_else(|| DbErrorInfo::new("query", "更新缺少行定位键"))?;
            if row.values.is_empty() {
                return Err(DbErrorInfo::new("query", "更新没有任何列值"));
            }
            let mut binder = Binder::new(dialect);
            let mut set_parts = Vec::new();
            for assignment in &row.values {
                set_parts.push(assignment_sql(dialect, assignment, &mut binder)?);
            }
            let key_clause = key_sql(dialect, key, key_columns, &mut binder)?;

            let mut where_parts = vec![key_clause];
            if let Some(expected) = &row.expected {
                for assignment in expected {
                    where_parts.push(expected_sql(adapter, assignment, &mut binder)?);
                }
            }

            // 刻意不加 `LIMIT 1`：唯一键若已损坏，影响行数会 > 1，
            // 上层的“必须恰好 1 行”检查会回滚，而不是偷偷改一行。
            let sql = format!(
                "UPDATE {qualified} SET {} WHERE {}",
                set_parts.join(", "),
                where_parts.join(" AND ")
            );
            conn.exec_drop(sql, Params::Positional(binder.params))
                .await
                .map_err(|error| map_error(&error, "query"))?;
            Ok(conn.affected_rows())
        }
        "delete" => {
            let key = row
                .key
                .as_ref()
                .ok_or_else(|| DbErrorInfo::new("query", "删除缺少行定位键"))?;
            let mut binder = Binder::new(dialect);
            let key_clause = key_sql(dialect, key, key_columns, &mut binder)?;
            let mut where_parts = vec![key_clause];
            if let Some(expected) = &row.expected {
                for assignment in expected {
                    where_parts.push(expected_sql(adapter, assignment, &mut binder)?);
                }
            }
            let sql = format!(
                "DELETE FROM {qualified} WHERE {}",
                where_parts.join(" AND ")
            );
            conn.exec_drop(sql, Params::Positional(binder.params))
                .await
                .map_err(|error| map_error(&error, "query"))?;
            Ok(conn.affected_rows())
        }
        other => Err(DbErrorInfo::new(
            "query",
            format!("不支持的修改类型：{other}"),
        )),
    }
}

/// 结果未知时给用户的核对语句（**不自动执行**）。
pub(super) fn verify_hint(
    dialect: &SqlDialect,
    detail: &DbTableDetail,
    request: &MutationRequest,
) -> String {
    let keys = detail.reliable_key.clone().unwrap_or_default();
    let qualified = dialect
        .qualified(Some(&detail.database), &detail.table)
        .unwrap_or_else(|_| format!("{}.{}", detail.database, detail.table));
    let mut hints = Vec::new();
    for row in request.rows.iter().take(5) {
        if let Some(key) = &row.key {
            let mut parts = Vec::new();
            for (index, column) in keys.iter().enumerate() {
                let Some(AssignValue::Value { value }) = key.get(index) else {
                    continue;
                };
                let Ok(quoted) = dialect.quote(column) else {
                    continue;
                };
                // 字面量必须按方言转义：MySQL 下反斜杠是转义符。
                parts.push(format!("{quoted} = {}", dialect.string_literal(value)));
            }
            if !parts.is_empty() {
                hints.push(format!(
                    "SELECT * FROM {qualified} WHERE {};",
                    parts.join(" AND ")
                ));
            }
        }
    }
    if hints.is_empty() {
        format!(
            "请重新打开 {}.{} 并刷新，确认这次修改是否已经生效",
            detail.database, detail.table
        )
    } else {
        hints.join("\n")
    }
}

/// 每个连接配置的只读开关在连接时就落到服务器端；
/// 这个函数只是 UI 的文案依据，不参与安全判断。
pub fn read_only_notice(read_only: bool) -> Option<&'static str> {
    read_only.then_some("只读连接：服务器会拒绝一切写语句")
}
