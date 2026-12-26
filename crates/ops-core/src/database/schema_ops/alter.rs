fn alter_table_sql(
    ddl: &Ddl<'_>,
    detail: &super::model::DbTableDetail,
    request: &AlterTableRequest,
) -> Result<(Vec<String>, Option<String>, bool), DbErrorInfo> {
    if ddl.is_sqlite() {
        return sqlite_alter_table_sql(ddl, detail, request);
    }
    if ddl.is_postgres() {
        return pg_alter_table_sql(ddl, detail, request);
    }
    ddl.require_mysql("修改表结构")?;
    if request.columns.is_empty() {
        return Err(DbErrorInfo::new("config", "表至少需要一个字段"));
    }
    let mut desired_names = std::collections::HashSet::new();
    for column in &request.columns {
        if !desired_names.insert(column.name.to_ascii_lowercase()) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段名重复：{}", column.name),
            ));
        }
        if !valid_column_type(&column.column_type) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段 {} 的类型不合法", column.name),
            ));
        }
    }

    let detail_by_name = detail
        .columns
        .iter()
        .map(|column| (column.name.to_ascii_lowercase(), column))
        .collect::<std::collections::HashMap<_, _>>();
    for column in &request.columns {
        if let Some(original) = column.original_name.as_deref() {
            if !detail_by_name.contains_key(&original.to_ascii_lowercase()) {
                return Err(DbErrorInfo::new(
                    "config",
                    format!("原字段不存在：{original}"),
                ));
            }
        }
    }
    for key in &detail.primary_key {
        if !request.columns.iter().any(|column| {
            column.name.eq_ignore_ascii_case(key)
                || column
                    .original_name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(key))
        }) {
            return Err(DbErrorInfo::new(
                "permission",
                format!("主键字段 {key} 不能删除；请先处理主键"),
            ));
        }
    }

    let mut clauses = Vec::new();
    let mut destructive = false;
    let mut reordered = false;
    let mut renames = std::collections::HashMap::new();
    for original in &detail.columns {
        let edit = request.columns.iter().find(|column| {
            column
                .original_name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&original.name))
        });
        let Some(edit) = edit else {
            if detail
                .primary_key
                .iter()
                .any(|key| key.eq_ignore_ascii_case(&original.name))
            {
                return Err(DbErrorInfo::new(
                    "permission",
                    format!("主键字段 {} 不能删除", original.name),
                ));
            }
            clauses.push(format!("DROP COLUMN {}", ddl.quote(&original.name)?));
            destructive = true;
            continue;
        };
        if !edit.name.eq_ignore_ascii_case(&original.name) {
            renames.insert(original.name.to_ascii_lowercase(), edit.name.clone());
        }
        let renamed = !edit.name.eq_ignore_ascii_case(&original.name);
        let changed = renamed
            || !edit
                .column_type
                .trim()
                .eq_ignore_ascii_case(original.column_type.trim())
            || edit.nullable != original.nullable
            || edit.auto_increment != original.auto_increment
            || !same_default(
                edit.default_value.as_deref(),
                original.default_value.as_deref(),
            )
            || edit.comment != original.comment;
        if changed {
            let definition = NewColumn {
                name: edit.name.clone(),
                column_type: edit.column_type.clone(),
                nullable: edit.nullable,
                auto_increment: edit.auto_increment,
                default_value: edit.default_value.clone(),
                comment: edit.comment.clone(),
            };
            clauses.push(format!(
                "CHANGE COLUMN {} {}",
                ddl.quote(&original.name)?,
                column_sql(ddl, &definition)?
            ));
        }
    }
    // 字段顺序：MySQL 只能用 `MODIFY COLUMN ... AFTER` / `ADD COLUMN ... AFTER`
    // 表达位置，所以按请求数组顺序重放一遍，只对"位置不对"的列发语句。
    // 用户没上移/下移时不产生任何额外语句。
    let mut simulated = detail
        .columns
        .iter()
        .filter_map(|original| {
            request
                .columns
                .iter()
                .find(|column| {
                    column
                        .original_name
                        .as_deref()
                        .is_some_and(|name| name.eq_ignore_ascii_case(&original.name))
                })
                .map(|column| column.name.to_ascii_lowercase())
        })
        .collect::<Vec<String>>();
    let mut previous: Option<String> = None;
    for column in &request.columns {
        let lower = column.name.to_ascii_lowercase();
        let tail = match previous.as_deref() {
            Some(name) => format!(" AFTER {}", ddl.quote(name)?),
            None => " FIRST".to_string(),
        };
        if column.original_name.is_some() {
            let Some(position) = simulated.iter().position(|name| *name == lower) else {
                previous = Some(column.name.clone());
                continue;
            };
            let current_previous = if position == 0 {
                None
            } else {
                Some(simulated[position - 1].clone())
            };
            let expected_previous = previous.as_ref().map(|name| name.to_ascii_lowercase());
            let in_place = match (current_previous.as_deref(), expected_previous.as_deref()) {
                (None, None) => true,
                (Some(left), Some(right)) => left == right,
                _ => false,
            };
            if !in_place {
                clauses.push(format!(
                    "MODIFY COLUMN {}{}",
                    column_sql(ddl, &column_from_edit(column))?,
                    tail
                ));
                reordered = true;
                simulated.remove(position);
                let insert_at = expected_previous
                    .as_deref()
                    .and_then(|name| simulated.iter().position(|candidate| candidate == name))
                    .map(|index| index + 1)
                    .unwrap_or(0);
                simulated.insert(insert_at, lower);
            }
        } else {
            clauses.push(format!(
                "ADD COLUMN {}{}",
                column_sql(ddl, &column_from_edit(column))?,
                tail
            ));
            let insert_at = previous
                .as_deref()
                .and_then(|name| {
                    simulated
                        .iter()
                        .position(|candidate| candidate.eq_ignore_ascii_case(name))
                })
                .map(|index| index + 1)
                .unwrap_or(0);
            simulated.insert(insert_at, lower);
        }
        previous = Some(column.name.clone());
    }

    let desired_columns = request
        .columns
        .iter()
        .map(|column| column.name.to_ascii_lowercase())
        .collect::<std::collections::HashSet<_>>();
    for index in detail.indexes.iter().filter(|index| !index.primary) {
        let mapped_columns = index
            .columns
            .iter()
            .map(|column| {
                renames
                    .get(&column.name.to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_else(|| column.name.clone())
            })
            .collect::<Vec<_>>();
        let edit = request.indexes.iter().find(|candidate| {
            candidate
                .original_name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&index.name))
        });
        let Some(edit) = edit else {
            clauses.push(format!("DROP INDEX {}", ddl.quote(&index.name)?));
            destructive = true;
            continue;
        };
        if edit.columns.is_empty()
            || edit
                .columns
                .iter()
                .any(|column| !desired_columns.contains(&column.to_ascii_lowercase()))
        {
            return Err(DbErrorInfo::new(
                "config",
                format!("索引 {} 引用了不存在的字段", edit.name),
            ));
        }
        let same_shape = edit.unique == index.unique && edit.columns == mapped_columns;
        if same_shape && !edit.name.eq_ignore_ascii_case(&index.name) {
            clauses.push(format!(
                "RENAME INDEX {} TO {}",
                ddl.quote(&index.name)?,
                ddl.quote(&edit.name)?
            ));
        } else if !same_shape || !edit.name.eq_ignore_ascii_case(&index.name) {
            clauses.push(format!("DROP INDEX {}", ddl.quote(&index.name)?));
            let unique = if edit.unique { "UNIQUE " } else { "" };
            let columns = edit
                .columns
                .iter()
                .map(|column| ddl.quote(column))
                .collect::<Result<Vec<_>, _>>()?;
            clauses.push(format!(
                "ADD {unique}INDEX {} ({})",
                ddl.quote(&edit.name)?,
                columns.join(", ")
            ));
            destructive = true;
        }
    }
    for index in request
        .indexes
        .iter()
        .filter(|index| index.original_name.is_none())
    {
        if index.columns.is_empty()
            || index
                .columns
                .iter()
                .any(|column| !desired_columns.contains(&column.to_ascii_lowercase()))
        {
            return Err(DbErrorInfo::new(
                "config",
                format!("索引 {} 引用了不存在的字段", index.name),
            ));
        }
        let unique = if index.unique { "UNIQUE " } else { "" };
        let columns = index
            .columns
            .iter()
            .map(|column| ddl.quote(column))
            .collect::<Result<Vec<_>, _>>()?;
        clauses.push(format!(
            "ADD {unique}INDEX {} ({})",
            ddl.quote(&index.name)?,
            columns.join(", ")
        ));
    }

    if let Some(primary_key) = request.primary_key.as_ref() {
        for key in primary_key {
            let Some(column) = request
                .columns
                .iter()
                .find(|column| column.name.eq_ignore_ascii_case(key))
            else {
                return Err(DbErrorInfo::new("config", format!("主键字段不存在：{key}")));
            };
            if column.nullable {
                return Err(DbErrorInfo::new(
                    "config",
                    format!("主键字段 {} 不能允许 NULL", column.name),
                ));
            }
        }
        // 自增列必须是键：从主键里摘掉自增列时 MySQL 会直接报错，先挡住。
        for column in request
            .columns
            .iter()
            .filter(|column| column.auto_increment)
        {
            if !primary_key
                .iter()
                .any(|key| key.eq_ignore_ascii_case(&column.name))
            {
                return Err(DbErrorInfo::new(
                    "config",
                    format!("自增字段 {} 必须保留在主键中，或先取消自增", column.name),
                ));
            }
        }
        let unchanged = detail.primary_key.len() == primary_key.len()
            && detail
                .primary_key
                .iter()
                .zip(primary_key.iter())
                .all(|(left, right)| left.eq_ignore_ascii_case(right));
        if !unchanged {
            if !detail.primary_key.is_empty() {
                clauses.push("DROP PRIMARY KEY".to_string());
                destructive = true;
            }
            if !primary_key.is_empty() {
                let names = primary_key
                    .iter()
                    .map(|name| ddl.quote(name))
                    .collect::<Result<Vec<_>, _>>()?;
                clauses.push(format!("ADD PRIMARY KEY ({})", names.join(", ")));
            }
        }
    }

    if clauses.is_empty() {
        return Err(DbErrorInfo::new("config", "表结构没有变化"));
    }
    let sql = format!(
        "ALTER TABLE {}.{} {}",
        ddl.quote(&request.database)?,
        ddl.quote(&request.table)?,
        clauses.join(",\n  ")
    );
    // MySQL 没有"移动列"的轻量语法，只能 MODIFY 重写整列定义，字符集/排序
    // 规则这类不在 COLUMN_TYPE 里的属性会回落到表默认值，先提醒一句。
    let warning = reordered.then(|| {
        "字段顺序调整会用 MODIFY COLUMN 重写列定义，列的字符集/排序规则会回到表默认值；请确认预览 SQL。"
            .to_string()
    });
    Ok((vec![sql], warning, destructive))
}

pub fn alter_table_preview(
    adapter: &AdapterSet,
    detail: &super::model::DbTableDetail,
    request: &AlterTableRequest,
) -> Result<SchemaPreview, DbErrorInfo> {
    let ddl = Ddl::new(adapter);
    let (sql, warning, destructive) = alter_table_sql(&ddl, detail, request)?;
    Ok(SchemaPreview {
        sql: sql
            .iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n"),
        warning,
        destructive,
    })
}

fn validate_select(sql: &str) -> Result<String, DbErrorInfo> {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Err(DbErrorInfo::new("config", "视图定义不能为空"));
    }
    if trimmed.contains(';') {
        return Err(DbErrorInfo::new(
            "permission",
            "视图定义只允许一条 SELECT/WITH 语句，不能包含分号或第二条语句",
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("select") || lower.starts_with("with")) {
        return Err(DbErrorInfo::new(
            "permission",
            "视图定义必须是只读 SELECT 或 WITH 查询",
        ));
    }
    Ok(trimmed.to_string())
}

fn build(
    ddl: &Ddl<'_>,
    change: &SchemaChange,
) -> Result<(Vec<String>, Option<String>, bool), DbErrorInfo> {
    match change {
        SchemaChange::CreateDatabase {
            name,
            charset,
            collation,
        } => {
            // SQLite 没有"库"：`main` 就是文件本身。
            ddl.require_mysql("建库")?;
            let db = ddl.quote(name)?;
            let mut sql = format!("CREATE DATABASE {db}");
            if let Some(charset) = charset.as_deref().filter(|value| !value.trim().is_empty()) {
                let charset = ddl.quote(charset)?;
                sql.push_str(&format!(" CHARACTER SET {charset}"));
            }
            if let Some(collation) = collation
                .as_deref()
                .filter(|value| !value.trim().is_empty())
            {
                let collation = ddl.quote(collation)?;
                sql.push_str(&format!(" COLLATE {collation}"));
            }
            Ok((vec![sql], None, false))
        }
        SchemaChange::CreateTable {
            database,
            table,
            columns,
            primary_key,
            engine,
            charset,
            collation,
        } => {
            let sql = create_table_sql(
                ddl,
                database,
                table,
                columns,
                primary_key,
                engine.as_deref(),
                charset.as_deref(),
                collation.as_deref(),
            )?;
            // SQLite 忽略表选项时必须说出来，不能静默丢掉用户填的值。
            let has_table_options = [engine.as_deref(), charset.as_deref(), collation.as_deref()]
                .iter()
                .any(|value| value.map(|text| !text.trim().is_empty()).unwrap_or(false));
            let warning =
                ((ddl.is_sqlite() || ddl.is_postgres()) && has_table_options).then(|| {
                    format!(
                        "{} 没有 ENGINE / CHARSET / COLLATE：这些表选项已被忽略",
                        if ddl.is_sqlite() {
                            "SQLite"
                        } else {
                            "PostgreSQL"
                        }
                    )
                });
            Ok((vec![sql], warning, false))
        }
        SchemaChange::DropDatabase { name } => {
            ddl.require_mysql("删库")?;
            Ok((
                vec![format!("DROP DATABASE {}", ddl.quote(name)?)],
                Some("删除数据库会永久删除其中的全部表和数据，无法撤销".to_string()),
                true,
            ))
        }
        SchemaChange::SaveView {
            database,
            view,
            select_sql,
            or_replace,
        } => {
            let select = validate_select(select_sql)?;
            if ddl.is_sqlite() {
                // SQLite 没有 CREATE OR REPLACE VIEW，也没有 USE。
                let qualified = ddl.qualified(database, view)?;
                let mut sql = Vec::new();
                if *or_replace {
                    sql.push(format!("DROP VIEW IF EXISTS {qualified}"));
                }
                sql.push(format!("CREATE VIEW {qualified} AS {select}"));
                return Ok((sql, None, false));
            }
            if ddl.is_postgres() {
                // PostgreSQL 支持 CREATE OR REPLACE VIEW，也不需要 USE；
                // schema 由限定名给出。
                let qualified = ddl.qualified(database, view)?;
                let verb = if *or_replace {
                    "CREATE OR REPLACE VIEW"
                } else {
                    "CREATE VIEW"
                };
                return Ok((vec![format!("{verb} {qualified} AS {select}")], None, false));
            }
            let verb = if *or_replace {
                "CREATE OR REPLACE VIEW"
            } else {
                "CREATE VIEW"
            };
            let database = ddl.quote(database)?;
            Ok((
                vec![
                    // 视图定义里的表往往不写库名；先切到目标库，
                    // 否则共享会话没有 current database 时会报 1046。
                    format!("USE {database}"),
                    format!("{verb} {database}.{} AS {select}", ddl.quote(view)?),
                ],
                None,
                false,
            ))
        }
        SchemaChange::DropView { database, view } => Ok((
            vec![format!("DROP VIEW {}", ddl.qualified(database, view)?)],
            Some("删除视图会永久移除视图定义，但不会删除基表数据".to_string()),
            true,
        )),
    }
}

pub fn preview(adapter: &AdapterSet, change: &SchemaChange) -> Result<SchemaPreview, DbErrorInfo> {
    let ddl = Ddl::new(adapter);
    let (sql, warning, destructive) = build(&ddl, change)?;
    Ok(SchemaPreview {
        sql: sql
            .iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n"),
        warning,
        destructive,
    })
}

fn ddl_error(index: usize, fatal: bool, mut mapped: DbErrorInfo) -> DbErrorInfo {
    if fatal {
        mapped.stage = "outcome_unknown".to_string();
        mapped.retryable = false;
    }
    let partial = if index > 0 {
        format!("前 {index} 条 DDL 已执行；MySQL DDL 可能隐式提交，对象可能部分完成")
    } else if fatal {
        "连接在 DDL 执行中断开；该语句是否生效未知".to_string()
    } else {
        String::new()
    };
    if !partial.is_empty() {
        mapped.detail = Some(match mapped.detail {
            Some(existing) => format!("{existing}；{partial}"),
            None => partial,
        });
    }
    mapped
}

async fn execute_statements(
    session: &SessionEntry,
    statements: &[String],
) -> Result<SchemaOutcome, DbErrorInfo> {
    if session.kind == SessionKind::Sqlite {
        return execute_sqlite_statements(session, statements).await;
    }

    if session.kind == SessionKind::Postgres {
        return execute_postgres_statements(session, statements).await;
    }
    if session.read_only {
        return Err(DbErrorInfo::new(
            "permission",
            "该会话是只读连接：不能执行 schema 修改",
        ));
    }
    let transaction = session.transaction().await;
    // 事务状态未知时同样不能执行：DDL 不能赌进一个未知事务。
    if matches!(transaction, TransactionState::Unknown) && session.kind == SessionKind::Postgres {
        return Err(
            DbErrorInfo::new("query", "事务状态未知，已拒绝执行 schema 修改")
                .with_detail("无法确认会话是否处于事务中；请重新连接后再试。"),
        );
    }
    if matches!(
        transaction.as_str(),
        "in_transaction" | "in_transaction_read_only"
    ) {
        return Err(DbErrorInfo::new(
            "query",
            "当前会话有未提交事务：请先 COMMIT/ROLLBACK，schema 修改不会替你隐式提交",
        ));
    }
    let mut conn = session.acquire_conn().await?;
    for (index, statement) in statements.iter().enumerate() {
        match tokio::time::timeout(Duration::from_secs(30), conn.query_drop(statement.as_str()))
            .await
        {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                let fatal = error.is_fatal();
                // 断连后协议状态不可信，绝不能把连接放回会话复用。
                session.release_conn(conn, !fatal).await;
                return Err(ddl_error(index, fatal, map_error(&error, "query")));
            }
            Err(_) => {
                session.release_conn(conn, false).await;
                return Err(DbErrorInfo::new(
                    "timeout",
                    "schema 操作超时：连接已丢弃，语句结果未知，请重新检查对象状态",
                )
                .with_detail(format!(
                    "第 {} 条语句执行中超时；前 {} 条可能已完成",
                    index + 1,
                    index
                )));
            }
        }
    }
    session.release_conn(conn, true).await;
    Ok(SchemaOutcome {
        sql: statements
            .iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

/// SQLite 的 DDL 在事务里可以回滚（这一点比 MySQL 强），所以整批用
/// `BEGIN`/`COMMIT` 包住：失败就 `ROLLBACK`，不会留下"执行了一半"的结构。
async fn execute_sqlite_statements(
    session: &SessionEntry,
    statements: &[String],
) -> Result<SchemaOutcome, DbErrorInfo> {
    if session.read_only {
        return Err(DbErrorInfo::new(
            "permission",
            "该会话是只读连接：不能执行 schema 修改",
        ));
    }
    let transaction = session.transaction().await;
    // 事务状态未知时同样不能执行：DDL 不能赌进一个未知事务。
    if matches!(transaction, TransactionState::Unknown) && session.kind == SessionKind::Postgres {
        return Err(
            DbErrorInfo::new("query", "事务状态未知，已拒绝执行 schema 修改")
                .with_detail("无法确认会话是否处于事务中；请重新连接后再试。"),
        );
    }
    if matches!(
        transaction.as_str(),
        "in_transaction" | "in_transaction_read_only"
    ) {
        return Err(DbErrorInfo::new(
            "query",
            "当前会话有未提交事务：请先 COMMIT/ROLLBACK，schema 修改不会替你隐式提交",
        ));
    }

    let worker = session.acquire_sqlite().await?;
    if let Err(error) = worker.execute("BEGIN").await {
        session
            .release_sqlite(worker, true, TransactionState::None)
            .await;
        return Err(error);
    }
    for (index, statement) in statements.iter().enumerate() {
        if let Err(error) = worker.execute(statement).await {
            let _ = worker.execute("ROLLBACK").await;
            session
                .release_sqlite(worker, true, TransactionState::None)
                .await;
            return Err(ddl_error(index, false, error));
        }
    }
    if let Err(error) = worker.execute("COMMIT").await {
        session
            .release_sqlite(worker, false, TransactionState::Unknown)
            .await;
        return Err(
            DbErrorInfo::new("outcome_unknown", format!("DDL 提交结果未知：{error}"))
                .with_detail("不要自动重试；请重新打开结构浏览器确认对象状态。"),
        );
    }
    session
        .release_sqlite(worker, true, TransactionState::None)
        .await;
    Ok(SchemaOutcome {
        sql: statements
            .iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

/// PostgreSQL 的 DDL 也能回滚，所以整批用 `BEGIN`/`COMMIT` 包住。
async fn execute_postgres_statements(
    session: &SessionEntry,
    statements: &[String],
) -> Result<SchemaOutcome, DbErrorInfo> {
    if session.read_only {
        return Err(DbErrorInfo::new(
            "permission",
            "该会话是只读连接：不能执行 schema 修改",
        ));
    }
    let transaction = session.transaction().await;
    // 事务状态未知时同样不能执行：DDL 不能赌进一个未知事务。
    if matches!(transaction, TransactionState::Unknown) && session.kind == SessionKind::Postgres {
        return Err(
            DbErrorInfo::new("query", "事务状态未知，已拒绝执行 schema 修改")
                .with_detail("无法确认会话是否处于事务中；请重新连接后再试。"),
        );
    }
    if matches!(
        transaction.as_str(),
        "in_transaction" | "in_transaction_read_only"
    ) {
        return Err(DbErrorInfo::new(
            "query",
            "当前会话有未提交事务：请先 COMMIT/ROLLBACK，schema 修改不会替你隐式提交",
        ));
    }

    let conn = session.acquire_postgres().await?;
    if let Err(error) = conn.simple_query("BEGIN", 0).await {
        session
            .release_postgres(conn, true, TransactionState::None)
            .await;
        return Err(error);
    }
    for (index, statement) in statements.iter().enumerate() {
        if let Err(error) = conn.simple_query(statement, 0).await {
            let _ = conn.simple_query("ROLLBACK", 0).await;
            session
                .release_postgres(conn, true, TransactionState::None)
                .await;
            return Err(ddl_error(index, false, error));
        }
    }
    if let Err(error) = conn.simple_query("COMMIT", 0).await {
        session
            .release_postgres(conn, false, TransactionState::Unknown)
            .await;
        return Err(
            DbErrorInfo::new("outcome_unknown", format!("DDL 提交结果未知：{error}"))
                .with_detail("不要自动重试；请重新打开结构浏览器确认对象状态。"),
        );
    }
    session
        .release_postgres(conn, true, TransactionState::None)
        .await;
    Ok(SchemaOutcome {
        sql: statements
            .iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

pub async fn apply(
    adapter: &AdapterSet,
    session: &SessionEntry,
    change: &SchemaChange,
) -> Result<SchemaOutcome, DbErrorInfo> {
    let ddl = Ddl::new(adapter);
    let (statements, _, _) = build(&ddl, change)?;
    execute_statements(session, &statements).await
}

pub async fn apply_alter_table(
    adapter: &AdapterSet,
    session: &SessionEntry,
    detail: &super::model::DbTableDetail,
    request: &AlterTableRequest,
) -> Result<SchemaOutcome, DbErrorInfo> {
    let ddl = Ddl::new(adapter);
    let (statements, _, _) = alter_table_sql(&ddl, detail, request)?;
    execute_statements(session, &statements).await
}
