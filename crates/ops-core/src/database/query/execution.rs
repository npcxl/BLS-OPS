use super::*;

/// 执行一段 SQLite 脚本：逐条语句执行，结果按预算分批发送。
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_sqlite_script(
    worker: Arc<SqliteWorker>,
    runtime: Arc<ProfileRuntime>,
    session: Arc<SessionEntry>,
    query_id: String,
    sql: String,
    budget: ResolvedBudget,
    tx: mpsc::Sender<DbBatch>,
    state: Arc<RwLock<String>>,
    cancel_rx: watch::Receiver<bool>,
    cancel_failed: Arc<AtomicBool>,
    in_flight: Arc<AtomicUsize>,
    in_flight_bytes: Arc<AtomicUsize>,
) {
    let started = std::time::Instant::now();
    *state.write().await = STATE_RUNNING.to_string();

    // SQLite 的 prepare 只编译第一条语句，静默忽略其余会误导用户：
    // 按方言拆开逐条执行，每条一个结果集。
    let statements = match runtime.adapter() {
        Ok(adapter) => adapter.dialect().split_statements(&sql),
        Err(_) => vec![sql.clone()],
    };
    let statements = if statements.is_empty() {
        vec![sql.clone()]
    } else {
        statements
    };

    let mut clean = true;
    let mut rows_total = 0u64;
    let mut bytes_total = 0usize;
    let mut truncated = false;
    let mut truncation_reason: Option<String> = None;
    let mut cancelled = false;
    let mut error_seen = false;
    let mut transaction = TransactionState::None;

    for (set_index, statement) in statements.iter().enumerate() {
        if *cancel_rx.borrow() {
            cancelled = true;
            clean = false;
            break;
        }

        let remaining_rows = budget.max_rows.saturating_sub(rows_total).max(1);
        let remaining_bytes = budget
            .max_bytes
            .saturating_sub(bytes_total as u64)
            .max(1024) as usize;
        let answer = match worker
            .query(statement, remaining_rows, remaining_bytes)
            .await
        {
            Ok(answer) => answer,
            Err(error) => {
                if error.stage == "cancelled" {
                    cancelled = true;
                } else {
                    let _ = tx.try_send(DbBatch::Error { error });
                    error_seen = true;
                }
                clean = false;
                break;
            }
        };
        transaction = if answer.in_transaction {
            TransactionState::InTransaction
        } else {
            TransactionState::None
        };

        let result_set_id = format!("{query_id}:{set_index}");
        if tx
            .send(DbBatch::ResultSet {
                result_set_id: result_set_id.clone(),
                index: set_index as u32,
                columns: answer.columns.clone(),
                statement: truncate_sql(statement),
            })
            .await
            .is_err()
        {
            cancelled = true;
            clean = false;
            break;
        }

        let set_rows = answer.rows.len() as u64;
        let mut set_bytes = 0usize;
        let batch_rows = budget.batch_rows.max(1);
        let mut aborted = false;
        for (sequence, chunk) in answer.rows.chunks(batch_rows).enumerate() {
            let bytes: usize = chunk.iter().flatten().map(approximate_bytes).sum();
            in_flight.fetch_add(1, Ordering::AcqRel);
            in_flight_bytes.fetch_add(bytes, Ordering::AcqRel);
            if tx
                .send(DbBatch::Rows {
                    result_set_id: result_set_id.clone(),
                    sequence: sequence as u64,
                    rows: chunk.to_vec(),
                    bytes,
                })
                .await
                .is_err()
            {
                cancelled = true;
                clean = false;
                aborted = true;
                break;
            }
            bytes_total += bytes;
            set_bytes += bytes;
        }
        if aborted {
            break;
        }
        rows_total += set_rows;

        if tx
            .send(DbBatch::ResultSetEnd {
                result_set_id,
                affected_rows: answer.affected_rows.max(0) as u64,
                last_insert_id: None,
                warnings: 0,
                info: String::new(),
                rows: set_rows,
                bytes: set_bytes,
                elapsed_ms: started.elapsed().as_millis() as u64,
            })
            .await
            .is_err()
        {
            cancelled = true;
            clean = false;
            break;
        }

        if answer.truncated {
            truncated = true;
            truncation_reason = Some(if remaining_rows <= set_rows {
                format!("已达展示行数上限（{} 行）", budget.max_rows)
            } else {
                format!(
                    "已达展示字节预算（{} MiB）",
                    budget.max_bytes / (1024 * 1024)
                )
            });
            break;
        }
    }

    // SQLite has materialized every completed statement. Interrupting delivery
    // cannot undo it. The loop above still stops before a subsequent statement.
    let final_state = if cancel_failed.load(Ordering::Acquire) {
        STATE_OUTCOME_UNKNOWN
    } else if cancelled {
        STATE_CANCELLED
    } else if error_seen {
        STATE_FAILED
    } else {
        STATE_COMPLETED
    };
    *state.write().await = final_state.to_string();

    finalize(
        &tx,
        final_state,
        started,
        rows_total,
        bytes_total,
        truncated,
        truncation_reason,
    )
    .await;

    // 被中断的语句可能在事务里，连接状态不再可信：丢弃会话（与 MySQL 同策略）。
    let keep = clean && !cancelled && transaction == TransactionState::None;
    session.release_sqlite(worker, keep, transaction).await;
}

pub(super) fn is_terminal(state: &str) -> bool {
    matches!(
        state,
        STATE_COMPLETED | STATE_CANCELLED | STATE_FAILED | STATE_OUTCOME_UNKNOWN
    )
}

pub(super) fn approximate_bytes(cell: &DbValue) -> usize {
    match cell {
        DbValue::Null => 8,
        DbValue::Int { value, .. } | DbValue::Decimal { value } => value.len() + 24,
        DbValue::Float { .. } => 32,
        DbValue::Text { value, .. } | DbValue::Json { value, .. } => value.len() + 24,
        DbValue::Date { value } => value.len() + 24,
        DbValue::DateTime { value, .. } => value.len() + 40,
        DbValue::Time { value } => value.len() + 24,
        DbValue::Binary { base64, .. } => base64.len() + 40,
        DbValue::Bit { bits, .. } => bits.len() + 24,
        DbValue::Unsupported { preview, .. } => preview.len() + 48,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_script(
    mut conn: Conn,
    runtime: Arc<ProfileRuntime>,
    session: Arc<SessionEntry>,
    query_id: String,
    sql: String,
    budget: ResolvedBudget,
    tx: mpsc::Sender<DbBatch>,
    state: Arc<RwLock<String>>,
    mut cancel_rx: watch::Receiver<bool>,
    cancel_failed: Arc<AtomicBool>,
    in_flight: Arc<AtomicUsize>,
    in_flight_bytes: Arc<AtomicUsize>,
) {
    let started = std::time::Instant::now();
    let timeout = Duration::from_millis(runtime.endpoint.profile.query_timeout_ms);
    let deadline = tokio::time::Instant::now() + timeout;
    let cancel_handle = session.cancel.clone();

    *state.write().await = STATE_RUNNING.to_string();

    let mut clean = true;
    let mut rows_total = 0u64;
    let mut bytes_total = 0usize;
    let mut truncated = false;
    let mut truncation_reason: Option<String> = None;
    let mut cancelled = false;
    let mut timed_out = false;
    let mut outcome_unknown = false;
    let mut kill_deadline: Option<tokio::time::Instant> = None;
    let mut cancel_handled = false;
    let mut error_seen = false;

    // `query_iter` 走文本协议：不依赖编译期元数据，也不改写用户 SQL。
    //
    // **总超时必须包住"首个响应"**：服务器执行慢时 `query_iter` 自己会一直
    // 等着，之前只在后面的流循环里检查 deadline，用户会看到"查询永不超时"。
    let mut result = match tokio::time::timeout(timeout, conn.query_iter(&sql)).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => {
            let terminal = if *cancel_rx.borrow() && driver::is_interrupted(&error) {
                STATE_CANCELLED
            } else {
                STATE_FAILED
            };
            *state.write().await = terminal.to_string();
            send_batch(
                &tx,
                DbBatch::Error {
                    error: driver::map_error(&error, "query"),
                },
            )
            .await;
            finalize(
                &tx,
                terminal,
                started,
                rows_total,
                bytes_total,
                truncated,
                truncation_reason,
            )
            .await;
            let reusable = !error.is_fatal() && !*cancel_rx.borrow();
            session.release_conn(conn, reusable).await;
            return;
        }
        Err(_) => {
            // 首个响应前超时：连接上的协议状态不可信 → 丢弃，绝不归还池。
            *state.write().await = STATE_CANCELLING.to_string();
            let killed = runtime.cancel(&cancel_handle).await.is_ok();
            *state.write().await = STATE_OUTCOME_UNKNOWN.to_string();
            let reason = if killed {
                "首个响应超时：已发送 KILL QUERY，连接已丢弃（事务/临时表状态未知）".to_string()
            } else {
                "首个响应超时：取消请求失败，服务器可能仍在执行".to_string()
            };
            send_batch(
                &tx,
                DbBatch::Error {
                    error: DbErrorInfo::new(
                        "timeout",
                        format!(
                            "查询在 {} ms 内没有收到首个响应；{}",
                            timeout.as_millis(),
                            reason
                        ),
                    )
                    .retryable(true),
                },
            )
            .await;
            finalize(
                &tx,
                STATE_OUTCOME_UNKNOWN,
                started,
                0,
                0,
                false,
                Some(reason),
            )
            .await;
            session.release_conn(conn, false).await;
            return;
        }
    };

    let mut set_index: u32 = 0;
    'outer: loop {
        if result.is_empty() {
            break;
        }

        let columns: Vec<super::super::model::DbColumn> = result
            .columns_ref()
            .iter()
            .enumerate()
            .map(|(index, column)| codec::to_column(index, column, false))
            .collect();

        let result_set_id = format!("{query_id}:{set_index}");
        if tx
            .send(DbBatch::ResultSet {
                result_set_id: result_set_id.clone(),
                index: set_index,
                columns: columns.clone(),
                statement: truncate_sql(&sql),
            })
            .await
            .is_err()
        {
            cancelled = true;
            clean = false;
            break;
        }

        let mut set_rows = 0u64;
        let mut set_bytes = 0usize;
        let mut batch_rows: Vec<Vec<DbValue>> = Vec::with_capacity(budget.batch_rows);
        let mut batch_bytes = 0usize;
        let mut sequence = 0u64;

        if columns.is_empty() {
            // 没有列的结果集（UPDATE/DDL）：调用一次 `stream` 让它推进到
            // 下一个结果集，否则下一轮还会看到同一个空结果集。
            if let Err(error) = result.stream::<Row>().await {
                send_batch(
                    &tx,
                    DbBatch::Error {
                        error: driver::map_error(&error, "query"),
                    },
                )
                .await;
                error_seen = true;
                if error.is_fatal() {
                    clean = false;
                }
            }
        } else {
            let mut stream = match result.stream::<Row>().await {
                Ok(Some(stream)) => stream,
                Ok(None) => break,
                Err(error) => {
                    *state.write().await = STATE_FAILED.to_string();
                    send_batch(
                        &tx,
                        DbBatch::Error {
                            error: driver::map_error(&error, "query"),
                        },
                    )
                    .await;
                    clean = !error.is_fatal();
                    error_seen = true;
                    break;
                }
            };
            loop {
                let now = tokio::time::Instant::now();
                if let Some(confirm_deadline) = kill_deadline {
                    if now >= confirm_deadline {
                        outcome_unknown = true;
                        clean = false;
                        break 'outer;
                    }
                } else if now >= deadline {
                    timed_out = true;
                    *state.write().await = STATE_CANCELLING.to_string();
                    if runtime.cancel(&cancel_handle).await.is_err() {
                        outcome_unknown = true;
                        clean = false;
                        break 'outer;
                    }
                    kill_deadline = Some(now + CANCEL_CONFIRM_TIMEOUT);
                    continue;
                }

                let next = tokio::select! {
                    changed = cancel_rx.changed(), if !cancel_handled => {
                        cancel_handled = true;
                        if changed.is_err() {
                            // 接收端已释放：停止展示，不要继续读。
                            cancelled = true;
                            clean = false;
                            break 'outer;
                        }
                        if *cancel_rx.borrow() {
                            // Await the driver's outcome before reporting cancellation.
                            kill_deadline = Some(tokio::time::Instant::now() + CANCEL_CONFIRM_TIMEOUT);
                        }
                        continue;
                    }
                    _ = tokio::time::sleep(TICK) => {
                        // 只用来周期性检查上面的取消/超时计时器。
                        continue;
                    }
                    row = stream.try_next() => row,
                };

                match next {
                    Ok(Some(row)) => {
                        // 超过展示预算后继续把结果集读干净：只丢弃、不解码、不保留。
                        // 这是"连接不断"的代价 —— 网络照读，内存不变。
                        // Reaching the exact row limit does not mean a row was skipped.
                        if rows_total >= budget.max_rows || bytes_total >= budget.max_bytes as usize
                        {
                            if !truncated {
                                truncated = true;
                                truncation_reason = Some(format!(
                                    "已显示前 {rows_total} 行，已跳过超出结果预算的行"
                                ));
                            }
                            continue;
                        }
                        let columns_ref = row.columns_ref();
                        let values: Vec<DbValue> = (0..columns_ref.len())
                            .map(|index| {
                                let value = row
                                    .as_ref(index)
                                    .cloned()
                                    .unwrap_or(mysql_async::Value::NULL);
                                codec::to_value(
                                    &columns_ref[index],
                                    value,
                                    budget.field_preview_bytes,
                                )
                            })
                            .collect();

                        if rows_total == 0 {
                            *state.write().await = STATE_STREAMING.to_string();
                        }
                        let row_bytes: usize = values.iter().map(approximate_bytes).sum();
                        rows_total += 1;
                        bytes_total += row_bytes;
                        set_rows += 1;
                        set_bytes += row_bytes;
                        batch_bytes += row_bytes;
                        batch_rows.push(values);

                        if batch_rows.len() >= budget.batch_rows
                            || batch_bytes >= budget.batch_bytes
                        {
                            if !flush_batch(
                                &tx,
                                &in_flight,
                                &in_flight_bytes,
                                &result_set_id,
                                sequence,
                                std::mem::take(&mut batch_rows),
                                batch_bytes,
                                &mut cancel_rx,
                            )
                            .await
                            {
                                cancelled = true;
                                clean = false;
                                break 'outer;
                            }
                            sequence += 1;
                            batch_bytes = 0;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        if driver::is_interrupted(&error) {
                            // Truncation only discards rows locally. An interrupt
                            // during the drain is a real cancellation.
                            if !timed_out {
                                cancelled = true;
                            }
                        } else {
                            send_batch(
                                &tx,
                                DbBatch::Error {
                                    error: driver::map_error(&error, "query"),
                                },
                            )
                            .await;
                            error_seen = true;
                            if error.is_fatal() {
                                clean = false;
                            }
                        }
                        break;
                    }
                }
            }

            if !batch_rows.is_empty() {
                if !flush_batch(
                    &tx,
                    &in_flight,
                    &in_flight_bytes,
                    &result_set_id,
                    sequence,
                    std::mem::take(&mut batch_rows),
                    batch_bytes,
                    &mut cancel_rx,
                )
                .await
                {
                    cancelled = true;
                    clean = false;
                    break;
                }
            }
            // 必须显式 drop：否则 `stream` 的借用会活到本轮作用域末尾，
            // 后面读 `result.affected_rows()` 会被借用检查器拒绝。
            drop(stream);
        }

        let end_sent = tokio::select! {
            changed = cancel_rx.changed() => {
                let _ = changed;
                false
            }
            result = tx.send(DbBatch::ResultSetEnd {
                result_set_id,
                affected_rows: result.affected_rows(),
                last_insert_id: result.last_insert_id().map(|value| value.to_string()),
                warnings: result.warnings(),
                info: result.info().to_string(),
                rows: set_rows,
                bytes: set_bytes,
                elapsed_ms: started.elapsed().as_millis() as u64,
            }) => result.is_ok(),
        };
        if !end_sent {
            cancelled = true;
            clean = false;
            break;
        }

        set_index += 1;
    }

    // UPDATE / INSERT / DELETE / DDL 等无列语句只返回 OK 包，`result.is_empty()` 在首轮
    // 即为 true；必须显式发出一条空列结果集与 `ResultSetEnd`，前端才能展示影响行数与成功反馈。
    if set_index == 0 && !cancelled && !timed_out && !error_seen && !outcome_unknown {
        let result_set_id = format!("{query_id}:0");
        if tx
            .send(DbBatch::ResultSet {
                result_set_id: result_set_id.clone(),
                index: 0,
                columns: Vec::new(),
                statement: truncate_sql(&sql),
            })
            .await
            .is_err()
        {
            cancelled = true;
            clean = false;
        } else {
            // Acknowledged writes already have an OK packet. Preserve affected
            // rows even if cancellation races delivery of that packet.
            if tx
                .send(DbBatch::ResultSetEnd {
                    result_set_id,
                    affected_rows: result.affected_rows(),
                    last_insert_id: result.last_insert_id().map(|value| value.to_string()),
                    warnings: result.warnings(),
                    info: result.info().to_string(),
                    rows: 0,
                    bytes: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                })
                .await
                .is_err()
            {
                clean = false;
            }
        }
    }

    let final_state = if outcome_unknown || cancel_failed.load(Ordering::Acquire) {
        STATE_OUTCOME_UNKNOWN
    } else if cancelled {
        STATE_CANCELLED
    } else if timed_out {
        STATE_FAILED
    } else if error_seen {
        STATE_FAILED
    } else {
        STATE_COMPLETED
    };
    *state.write().await = final_state.to_string();

    finalize(
        &tx,
        final_state,
        started,
        rows_total,
        bytes_total,
        truncated,
        truncation_reason,
    )
    .await;

    // Local display limits leave the wire protocol intact only after the
    // complete result stream has drained. Interruptions must still discard it.
    let keep = clean
        && !*cancel_rx.borrow()
        && !outcome_unknown
        && !timed_out
        && !cancelled
        && (!truncated || (!error_seen && result.is_empty()))
        && !cancel_failed.load(Ordering::Acquire);
    session.release_conn(conn, keep).await;
}

pub(super) async fn send_batch(tx: &mpsc::Sender<DbBatch>, batch: DbBatch) {
    // 错误与终态信息很小；用 `try_send` 避免"前端不拉取 → 任务永远挂住"。
    let _ = tx.try_send(batch);
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn flush_batch(
    tx: &mpsc::Sender<DbBatch>,
    in_flight: &AtomicUsize,
    in_flight_bytes: &AtomicUsize,
    result_set_id: &str,
    sequence: u64,
    rows: Vec<Vec<DbValue>>,
    bytes: usize,
    cancel_rx: &mut watch::Receiver<bool>,
) -> bool {
    if rows.is_empty() {
        return true;
    }
    // 前端停止拉取时第三批会阻塞在 send；取消信号必须能把它叫醒。
    if *cancel_rx.borrow() {
        return false;
    }
    in_flight.fetch_add(1, Ordering::AcqRel);
    in_flight_bytes.fetch_add(bytes, Ordering::AcqRel);
    let sent = tokio::select! {
        changed = cancel_rx.changed() => {
            let _ = changed;
            false
        }
        result = tx.send(DbBatch::Rows {
            result_set_id: result_set_id.to_string(),
            sequence,
            rows,
            bytes,
        }) => result.is_ok(),
    };
    if !sent {
        in_flight.fetch_sub(1, Ordering::AcqRel);
        in_flight_bytes.fetch_sub(bytes, Ordering::AcqRel);
    }
    sent
}

pub(super) async fn finalize(
    tx: &mpsc::Sender<DbBatch>,
    final_state: &str,
    started: std::time::Instant,
    rows: u64,
    bytes: usize,
    truncated: bool,
    reason: Option<String>,
) {
    let batch = DbBatch::Finished {
        state: final_state.to_string(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        rows,
        bytes,
        truncated,
        truncation_reason: reason,
    };
    // 缓冲区只有 2 格（见模块注释）。`try_send` 一旦遇到"缓冲满"就会把终态
    // **直接丢掉**：前端收到的最后一条是 Rows/Error，永远等不到 `Finished`，
    // 界面上表现为一直停在"取消中"。MariaDB 上取消一条正在执行的语句就能稳定
    // 复现（ResultSet + Error 占满两格，Finished 是第三条）。
    //
    // 所以这里退化成**有上限**的 `send`：前端还在读就等它排空；消费者已经离开
    //（`release` 掉接收端）就立刻放弃，绝不让任务卡在这里。
    if let Err(mpsc::error::TrySendError::Full(batch)) = tx.try_send(batch) {
        const FINAL_BATCH_WAIT: Duration = Duration::from_secs(2);
        let _ = tokio::time::timeout(FINAL_BATCH_WAIT, tx.send(batch)).await;
    }
}

pub(super) fn truncate_sql(sql: &str) -> String {
    let mut text = sql.trim().to_string();
    if text.chars().count() > 240 {
        text = text.chars().take(240).collect::<String>() + "…";
    }
    text
}
