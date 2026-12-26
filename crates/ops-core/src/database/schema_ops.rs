//! 数据库/视图级 schema 变更。
//!
//! 所有标识符由后端引用；视图查询文本必须是单条只读 SELECT/WITH，
//! 不能让前端把第二条 DDL 拼进视图定义。

use std::time::Duration;

use mysql_async::prelude::Queryable;
use serde::{Deserialize, Serialize};

use super::adapter::AdapterSet;
use super::capability::DriverFamily;
use super::driver::map_error;
use super::model::DbErrorInfo;
use super::protocol::TransactionState;
use super::session::{SessionEntry, SessionKind};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewColumn {
    pub name: String,
    pub column_type: String,
    pub nullable: bool,
    pub auto_increment: bool,
    pub default_value: Option<String>,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SchemaChange {
    CreateDatabase {
        name: String,
        charset: Option<String>,
        collation: Option<String>,
    },
    CreateTable {
        database: String,
        table: String,
        columns: Vec<NewColumn>,
        primary_key: Vec<String>,
        engine: Option<String>,
        charset: Option<String>,
        collation: Option<String>,
    },
    DropDatabase {
        name: String,
    },
    SaveView {
        database: String,
        view: String,
        select_sql: String,
        or_replace: bool,
    },
    DropView {
        database: String,
        view: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnEdit {
    /// 已存在字段的原名；新字段为 None。
    pub original_name: Option<String>,
    pub name: String,
    pub column_type: String,
    pub nullable: bool,
    pub auto_increment: bool,
    pub default_value: Option<String>,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexEdit {
    /// 已存在索引的原名；新索引为 None。PRIMARY 不参与编辑。
    pub original_name: Option<String>,
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlterTableRequest {
    pub database: String,
    pub table: String,
    pub columns: Vec<ColumnEdit>,
    pub indexes: Vec<IndexEdit>,
    /// 目标主键（按顺序、用**新**字段名）。`None` 表示不动主键；空数组表示删掉主键。
    ///
    /// `columns` 的数组顺序同时就是目标字段顺序（前端上移/下移直接改数组）。
    #[serde(default)]
    pub primary_key: Option<Vec<String>>,
}

fn column_from_edit(edit: &ColumnEdit) -> NewColumn {
    NewColumn {
        name: edit.name.clone(),
        column_type: edit.column_type.clone(),
        nullable: edit.nullable,
        auto_increment: edit.auto_increment,
        default_value: edit.default_value.clone(),
        comment: edit.comment.clone(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaPreview {
    pub sql: String,
    pub warning: Option<String>,
    pub destructive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaOutcome {
    pub sql: String,
}

/// 只允许常见的 MySQL 类型语法；ENUM/SET 等含引号的类型需要通过后续专门编辑器。
fn valid_column_type(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return false;
    }
    let mut depth = 0usize;
    let mut has_alpha = false;
    for ch in trimmed.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' => has_alpha = true,
            '0'..='9' | '_' | ' ' => {}
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            ',' => {
                if depth == 0 {
                    return false;
                }
            }
            _ => return false,
        }
    }
    has_alpha && depth == 0
}

/// DDL 生成的方言入口。
///
/// MySQL 与 SQLite 已有实现；两者差异是结构性的（`AUTO_INCREMENT` vs
/// `INTEGER PRIMARY KEY AUTOINCREMENT`、内联 `COMMENT`、`CHANGE COLUMN`、
/// 建库字符集、`USE db`、`CREATE OR REPLACE VIEW`）。PostgreSQL 仍未接入，
/// 会明确拒绝而不是生成"看起来能跑"的错语句。
struct Ddl<'a> {
    adapter: &'a AdapterSet,
}

impl<'a> Ddl<'a> {
    fn new(adapter: &'a AdapterSet) -> Self {
        Self { adapter }
    }

    fn quote(&self, name: &str) -> Result<String, DbErrorInfo> {
        self.adapter.dialect().quote(name)
    }

    fn literal(&self, value: &str) -> String {
        self.adapter.dialect().string_literal(value)
    }

    fn qualified(&self, schema: &str, name: &str) -> Result<String, DbErrorInfo> {
        self.adapter.dialect().qualified(Some(schema), name)
    }

    fn is_sqlite(&self) -> bool {
        self.adapter.family() == DriverFamily::Sqlite
    }

    fn is_postgres(&self) -> bool {
        self.adapter.family() == DriverFamily::Postgres
    }

    fn require_mysql(&self, feature: &str) -> Result<(), DbErrorInfo> {
        if self.adapter.family() == DriverFamily::MySql {
            return Ok(());
        }
        Err(DbErrorInfo::new(
            "unsupported",
            format!("{feature} 目前只支持 MySQL/MariaDB"),
        )
        .with_detail(
            "SQLite 没有这个对象（库/改表），PostgreSQL 的 DDL 生成会在驱动接入后提供；当前请用 SQL 编辑器直接执行。",
        ))
    }
}

fn create_table_sql(
    ddl: &Ddl<'_>,
    database: &str,
    table: &str,
    columns: &[NewColumn],
    primary_key: &[String],
    engine: Option<&str>,
    charset: Option<&str>,
    collation: Option<&str>,
) -> Result<String, DbErrorInfo> {
    if columns.is_empty() {
        return Err(DbErrorInfo::new("config", "至少需要一个字段"));
    }
    let mut seen = std::collections::HashSet::new();
    for column in columns {
        if !seen.insert(column.name.to_ascii_lowercase()) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段名重复：{}", column.name),
            ));
        }
        if !valid_column_type(&column.column_type) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段 {} 的类型不合法或过于复杂", column.name),
            ));
        }
    }
    for key in primary_key {
        if !columns.iter().any(|column| column.name == *key) {
            return Err(DbErrorInfo::new("config", format!("主键字段不存在：{key}")));
        }
    }

    if ddl.is_sqlite() {
        return sqlite_create_table_sql(ddl, database, table, columns, primary_key);
    }

    if ddl.is_postgres() {
        return postgres_create_table_sql(ddl, database, table, columns, primary_key);
    }

    let defs = columns
        .iter()
        .map(|column| {
            let mut sql = format!("{} {}", ddl.quote(&column.name)?, column.column_type.trim());
            if !column.nullable {
                sql.push_str(" NOT NULL");
            } else {
                sql.push_str(" NULL");
            }
            if let Some(default) = column
                .default_value
                .as_deref()
                .filter(|value| !value.is_empty())
            {
                if default.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
                    sql.push_str(" DEFAULT CURRENT_TIMESTAMP");
                } else {
                    sql.push_str(&format!(" DEFAULT {}", ddl.literal(default)));
                }
            }
            if column.auto_increment {
                sql.push_str(" AUTO_INCREMENT");
            }
            if !column.comment.trim().is_empty() {
                sql.push_str(&format!(" COMMENT {}", ddl.literal(&column.comment)));
            }
            Ok(sql)
        })
        .collect::<Result<Vec<_>, DbErrorInfo>>()?;
    let mut defs = defs;
    if !primary_key.is_empty() {
        let keys = primary_key
            .iter()
            .map(|name| ddl.quote(name))
            .collect::<Result<Vec<_>, _>>()?;
        defs.push(format!("PRIMARY KEY ({})", keys.join(", ")));
    }
    let mut sql = format!(
        "CREATE TABLE {}.{} (\n  {}\n)",
        ddl.quote(database)?,
        ddl.quote(table)?,
        defs.join(",\n  ")
    );
    if let Some(engine) = engine.filter(|value| !value.trim().is_empty()) {
        sql.push_str(&format!(" ENGINE={}", ddl.quote(engine)?));
    }
    if let Some(charset) = charset.filter(|value| !value.trim().is_empty()) {
        sql.push_str(&format!(" DEFAULT CHARSET={}", ddl.quote(charset)?));
    }
    if let Some(collation) = collation.filter(|value| !value.trim().is_empty()) {
        sql.push_str(&format!(" COLLATE={}", ddl.quote(collation)?));
    }
    Ok(sql)
}

/// PostgreSQL 建表：没有 ENGINE / CHARSET / COLLATE / 内联 COMMENT。
///
/// 自增用 `GENERATED BY DEFAULT AS IDENTITY`（PG 10+），只接受整数列且必须是
/// 单列主键：`bigserial` 是语法糖，这里显式写 IDENTITY，语义更清楚。
fn postgres_create_table_sql(
    ddl: &Ddl<'_>,
    database: &str,
    table: &str,
    columns: &[NewColumn],
    primary_key: &[String],
) -> Result<String, DbErrorInfo> {
    let mut defs: Vec<String> = Vec::new();
    for column in columns {
        let type_name = column.column_type.trim().to_ascii_lowercase();
        let mut sql = format!("{} {}", ddl.quote(&column.name)?, column.column_type.trim());
        if column.auto_increment {
            let integer = matches!(
                type_name.as_str(),
                "smallint" | "int" | "integer" | "bigint" | "int2" | "int4" | "int8"
            );
            if !integer {
                return Err(DbErrorInfo::new(
                    "config",
                    "PostgreSQL 的自增只支持整数列（smallint / int / bigint）",
                )
                .with_detail("把该列类型改成 bigint 或 int，或取消自增。"));
            }
            if primary_key.len() != 1 || primary_key[0] != column.name {
                return Err(DbErrorInfo::new(
                    "config",
                    "PostgreSQL 的 IDENTITY 自增只支持单列主键",
                )
                .with_detail("把自增列设为唯一主键，或取消自增。"));
            }
            sql.push_str(" GENERATED BY DEFAULT AS IDENTITY");
        }
        if !column.nullable {
            sql.push_str(" NOT NULL");
        }
        if let Some(default) = column
            .default_value
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            if default.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
                sql.push_str(" DEFAULT CURRENT_TIMESTAMP");
            } else {
                sql.push_str(&format!(" DEFAULT {}", ddl.literal(default)));
            }
        }
        defs.push(sql);
    }
    if !primary_key.is_empty() {
        let keys = primary_key
            .iter()
            .map(|name| ddl.quote(name))
            .collect::<Result<Vec<_>, _>>()?;
        defs.push(format!("PRIMARY KEY ({})", keys.join(", ")));
    }
    Ok(format!(
        "CREATE TABLE {} (\n  {}\n)",
        ddl.qualified(database, table)?,
        defs.join(",\n  ")
    ))
}

/// SQLite 建表：没有 ENGINE / CHARSET / COLLATE / 内联 COMMENT；
/// 自增只能是 `INTEGER PRIMARY KEY AUTOINCREMENT`（单列）。
fn sqlite_create_table_sql(
    ddl: &Ddl<'_>,
    database: &str,
    table: &str,
    columns: &[NewColumn],
    primary_key: &[String],
) -> Result<String, DbErrorInfo> {
    let mut defs: Vec<String> = Vec::new();
    for column in columns {
        let mut sql = format!("{} {}", ddl.quote(&column.name)?, column.column_type.trim());
        // 自增列必须是 `INTEGER PRIMARY KEY AUTOINCREMENT` 的连续形式，
        // 中间插 `NOT NULL` 会让后续匹配不到，也没有必要（主键本就非空）。
        if !column.nullable && !column.auto_increment {
            sql.push_str(" NOT NULL");
        }
        if let Some(default) = column
            .default_value
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            if default.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
                sql.push_str(" DEFAULT CURRENT_TIMESTAMP");
            } else {
                sql.push_str(&format!(" DEFAULT {}", ddl.literal(default)));
            }
        }
        defs.push(sql);
    }

    let auto_columns: Vec<&NewColumn> = columns.iter().filter(|item| item.auto_increment).collect();
    if auto_columns.len() > 1 {
        return Err(DbErrorInfo::new("config", "SQLite 只允许一个自增主键列"));
    }
    if let Some(column) = auto_columns.first() {
        // SQLite 的自增只存在于"单列 INTEGER 主键"上，别的位置直接拒绝。
        if primary_key.len() != 1 || primary_key[0] != column.name {
            return Err(
                DbErrorInfo::new("config", "SQLite 的自增只支持单列 INTEGER 主键")
                    .with_detail("请把自增列设为唯一主键，或取消自增。"),
            );
        }
        let type_name = column.column_type.trim().to_ascii_uppercase();
        if type_name != "INTEGER" && type_name != "INT" {
            return Err(
                DbErrorInfo::new("config", "SQLite 的 AUTOINCREMENT 要求列类型是 INTEGER")
                    .with_detail(
                        "把该列类型改成 INTEGER（SQLite 的 INTEGER PRIMARY KEY 即 rowid）。",
                    ),
            );
        }
        let index = columns
            .iter()
            .position(|item| item.name == column.name)
            .unwrap_or(0);
        defs[index].push_str(" PRIMARY KEY AUTOINCREMENT");
    } else if !primary_key.is_empty() {
        let keys = primary_key
            .iter()
            .map(|name| ddl.quote(name))
            .collect::<Result<Vec<_>, _>>()?;
        defs.push(format!("PRIMARY KEY ({})", keys.join(", ")));
    }

    Ok(format!(
        "CREATE TABLE {} (\n  {}\n)",
        ddl.qualified(database, table)?,
        defs.join(",\n  ")
    ))
}

fn column_sql(ddl: &Ddl<'_>, column: &NewColumn) -> Result<String, DbErrorInfo> {
    if !valid_column_type(&column.column_type) {
        return Err(DbErrorInfo::new(
            "config",
            format!("字段 {} 的类型不合法或过于复杂", column.name),
        ));
    }
    let mut sql = format!("{} {}", ddl.quote(&column.name)?, column.column_type.trim());
    sql.push_str(if column.nullable {
        " NULL"
    } else {
        " NOT NULL"
    });
    if let Some(default) = column
        .default_value
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        if default.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
            sql.push_str(" DEFAULT CURRENT_TIMESTAMP");
        } else {
            sql.push_str(&format!(" DEFAULT {}", ddl.literal(default)));
        }
    }
    if column.auto_increment {
        sql.push_str(" AUTO_INCREMENT");
    }
    if !column.comment.trim().is_empty() {
        sql.push_str(&format!(" COMMENT {}", ddl.literal(&column.comment)));
    }
    Ok(sql)
}

fn same_default(left: Option<&str>, right: Option<&str>) -> bool {
    let left = left.unwrap_or("").trim();
    let right = right.unwrap_or("").trim();
    left.eq_ignore_ascii_case(right)
}

/// SQLite 的类型校验比 MySQL 宽松（任意类型亲和性都可），
/// 但绝不能把分号/注释塞进 DDL：这里的类型串会被直接拼接。
fn safe_column_type(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && !trimmed.contains([';', '\'', '"', '`', '\\'])
        && !trimmed.contains("--")
        && !trimmed.contains("/*")
}

/// SQLite 改表：只做 SQLite 原生支持的三种列操作与索引增删。
///
/// 不支持原地改类型/可空/默认/注释（SQLite 需要重建表），遇到直接拒绝并说明，
/// 而不是生成一条会被服务器拒绝的 ALTER。
fn sqlite_alter_table_sql(
    ddl: &Ddl<'_>,
    detail: &super::model::DbTableDetail,
    request: &AlterTableRequest,
) -> Result<(Vec<String>, Option<String>, bool), DbErrorInfo> {
    if request.columns.is_empty() {
        return Err(DbErrorInfo::new("config", "表至少需要一个字段"));
    }
    let qualified = ddl.qualified(&request.database, &request.table)?;
    let mut statements = Vec::new();
    let mut destructive = false;

    // 1) 已存在字段：只允许重命名或原样保留。
    let mut kept: Vec<String> = Vec::new();
    for edit in &request.columns {
        let Some(original_name) = &edit.original_name else {
            continue;
        };
        let original = detail
            .columns
            .iter()
            .find(|column| column.name.eq_ignore_ascii_case(original_name))
            .ok_or_else(|| DbErrorInfo::new("config", format!("原字段不存在：{original_name}")))?;
        kept.push(original.name.clone());
        if !safe_column_type(&edit.column_type) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段 {} 的类型不合法", edit.name),
            ));
        }
        let changed = !edit
            .column_type
            .trim()
            .eq_ignore_ascii_case(original.column_type.trim())
            || edit.nullable != original.nullable
            || edit.auto_increment != original.auto_increment
            || edit.default_value.as_deref() != original.default_value.as_deref()
            || edit.comment != original.comment;
        if changed {
            return Err(DbErrorInfo::new(
                "unsupported",
                format!("SQLite 不能原地修改字段 {} 的类型/约束/默认值", original.name),
            )
            .with_detail(
                "SQLite 只支持 ADD COLUMN / RENAME COLUMN / DROP COLUMN；改类型需要重建表，请在 SQL 编辑器手工处理。",
            ));
        }
        if !edit.name.eq_ignore_ascii_case(&original.name) {
            statements.push(format!(
                "ALTER TABLE {qualified} RENAME COLUMN {} TO {}",
                ddl.quote(&original.name)?,
                ddl.quote(&edit.name)?
            ));
        }
    }

    // 2) 被删除的字段：主键拒绝，其余 DROP COLUMN。
    for original in &detail.columns {
        if kept
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&original.name))
        {
            continue;
        }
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
        statements.push(format!(
            "ALTER TABLE {qualified} DROP COLUMN {}",
            ddl.quote(&original.name)?
        ));
        destructive = true;
    }

    // 3) 新字段：ADD COLUMN。NOT NULL 无默认值在 SQLite 上必然失败，提前拒绝。
    for edit in &request.columns {
        if edit.original_name.is_some() {
            continue;
        }
        if !safe_column_type(&edit.column_type) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段 {} 的类型不合法", edit.name),
            ));
        }
        let has_default = edit
            .default_value
            .as_deref()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        if !edit.nullable && !has_default {
            return Err(DbErrorInfo::new(
                "config",
                format!("SQLite 新增 NOT NULL 字段 {} 必须给默认值", edit.name),
            )
            .with_detail("否则已有行无法满足约束，ALTER TABLE 会直接失败。"));
        }
        if edit.auto_increment {
            return Err(
                DbErrorInfo::new("unsupported", "SQLite 不能给已有表新增自增列")
                    .with_detail("自增只支持建表时声明 INTEGER PRIMARY KEY AUTOINCREMENT。"),
            );
        }
        let mut definition = format!("{} {}", ddl.quote(&edit.name)?, edit.column_type.trim());
        if !edit.nullable {
            definition.push_str(" NOT NULL");
        }
        if let Some(default) = edit
            .default_value
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            if default.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
                definition.push_str(" DEFAULT CURRENT_TIMESTAMP");
            } else {
                definition.push_str(&format!(" DEFAULT {}", ddl.literal(default)));
            }
        }
        statements.push(format!("ALTER TABLE {qualified} ADD COLUMN {definition}"));
    }

    // 4) 索引：只支持新增与删除；改已有索引必须先删后建（不猜用户意图）。
    for index in &request.indexes {
        let original = index
            .original_name
            .as_deref()
            .and_then(|name| detail.indexes.iter().find(|item| item.name == name));
        match original {
            Some(existing) => {
                let same_columns = existing
                    .columns
                    .iter()
                    .map(|column| column.name.to_ascii_lowercase())
                    .eq(index.columns.iter().map(|name| name.to_ascii_lowercase()));
                if existing.name != index.name || existing.unique != index.unique || !same_columns {
                    return Err(DbErrorInfo::new(
                        "unsupported",
                        format!("SQLite 不支持原地修改索引 {}", existing.name),
                    )
                    .with_detail("请先删除该索引，再新建一个。"));
                }
            }
            None => {
                if index.name.trim().is_empty() || index.columns.is_empty() {
                    return Err(DbErrorInfo::new("config", "新索引必须有名字和列"));
                }
                let columns = index
                    .columns
                    .iter()
                    .map(|name| ddl.quote(name))
                    .collect::<Result<Vec<_>, _>>()?;
                statements.push(format!(
                    "CREATE {}INDEX {} ON {qualified} ({})",
                    if index.unique { "UNIQUE " } else { "" },
                    ddl.quote(&index.name)?,
                    columns.join(", ")
                ));
            }
        }
    }
    // 索引被整段删掉：`indexes` 里不再出现，按名字 DROP。
    let keep_indexes: Vec<&str> = request
        .indexes
        .iter()
        .filter_map(|index| index.original_name.as_deref())
        .collect();
    for existing in &detail.indexes {
        if existing.primary || keep_indexes.contains(&existing.name.as_str()) {
            continue;
        }
        statements.push(format!("DROP INDEX {}", ddl.quote(&existing.name)?));
        destructive = true;
    }

    Ok((
        statements,
        Some(
            "SQLite 的 ALTER TABLE 只支持增删列、重命名列与索引增删；改类型/约束需要重建表"
                .to_string(),
        ),
        destructive,
    ))
}

/// PostgreSQL 改表：`ALTER TABLE` 按动作拆成多条，整批在事务里执行。
///
/// 与 SQLite 的差别：PG 支持原地改类型、改可空、改默认值、改注释，
/// 所以这些不再拒绝；自增（序列/IDENTITY）仍拒绝原地切换。
fn pg_alter_table_sql(
    ddl: &Ddl<'_>,
    detail: &super::model::DbTableDetail,
    request: &AlterTableRequest,
) -> Result<(Vec<String>, Option<String>, bool), DbErrorInfo> {
    if request.columns.is_empty() {
        return Err(DbErrorInfo::new("config", "表至少需要一个字段"));
    }
    let qualified = ddl.qualified(&request.database, &request.table)?;
    let mut statements = Vec::new();
    let mut destructive = false;
    let mut kept: Vec<String> = Vec::new();

    for edit in &request.columns {
        let Some(original_name) = &edit.original_name else {
            continue;
        };
        let original = detail
            .columns
            .iter()
            .find(|column| column.name.eq_ignore_ascii_case(original_name))
            .ok_or_else(|| DbErrorInfo::new("config", format!("原字段不存在：{original_name}")))?;
        kept.push(original.name.clone());
        if !safe_column_type(&edit.column_type) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段 {} 的类型不合法", edit.name),
            ));
        }
        let quoted = ddl.quote(&original.name)?;
        if !edit.name.eq_ignore_ascii_case(&original.name) {
            statements.push(format!(
                "ALTER TABLE {qualified} RENAME COLUMN {quoted} TO {}",
                ddl.quote(&edit.name)?
            ));
        }
        if !edit
            .column_type
            .trim()
            .eq_ignore_ascii_case(original.column_type.trim())
        {
            statements.push(format!(
                "ALTER TABLE {qualified} ALTER COLUMN {quoted} TYPE {}",
                edit.column_type.trim()
            ));
        }
        if edit.nullable != original.nullable {
            statements.push(if edit.nullable {
                format!("ALTER TABLE {qualified} ALTER COLUMN {quoted} DROP NOT NULL")
            } else {
                format!("ALTER TABLE {qualified} ALTER COLUMN {quoted} SET NOT NULL")
            });
        }
        if edit.auto_increment != original.auto_increment {
            return Err(DbErrorInfo::new(
                "unsupported",
                format!("PostgreSQL 不能原地切换字段 {} 的自增", original.name),
            )
            .with_detail("自增与序列/IDENTITY 绑定，需要手工改写列定义；请在 SQL 编辑器里处理。"));
        }
        let edited_default = edit.default_value.as_deref().map(str::trim);
        let original_default = original.default_value.as_deref().map(str::trim);
        if edited_default != original_default {
            match edited_default.filter(|value| !value.is_empty()) {
                Some(default) => {
                    statements.push(if default.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
                        format!(
                            "ALTER TABLE {qualified} ALTER COLUMN {quoted} SET DEFAULT CURRENT_TIMESTAMP"
                        )
                    } else {
                        format!(
                            "ALTER TABLE {qualified} ALTER COLUMN {quoted} SET DEFAULT {}",
                            ddl.literal(default)
                        )
                    });
                }
                None => statements.push(format!(
                    "ALTER TABLE {qualified} ALTER COLUMN {quoted} DROP DEFAULT"
                )),
            }
        }
        if edit.comment != original.comment {
            statements.push(format!(
                "COMMENT ON COLUMN {qualified}.{} IS {}",
                ddl.quote(&edit.name)?,
                ddl.literal(&edit.comment)
            ));
        }
    }

    // 被删除的字段：主键拒绝，其余 DROP COLUMN。
    for original in &detail.columns {
        if kept
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&original.name))
        {
            continue;
        }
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
        statements.push(format!(
            "ALTER TABLE {qualified} DROP COLUMN {}",
            ddl.quote(&original.name)?
        ));
        destructive = true;
    }

    // 新字段：ADD COLUMN。NOT NULL 无默认值在已有数据上必然失败，提前拒绝。
    for edit in &request.columns {
        if edit.original_name.is_some() {
            continue;
        }
        if !safe_column_type(&edit.column_type) {
            return Err(DbErrorInfo::new(
                "config",
                format!("字段 {} 的类型不合法", edit.name),
            ));
        }
        let has_default = edit
            .default_value
            .as_deref()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        if !edit.nullable && !has_default {
            return Err(DbErrorInfo::new(
                "config",
                format!("PostgreSQL 新增 NOT NULL 字段 {} 必须给默认值", edit.name),
            )
            .with_detail("否则已有行无法满足约束，ALTER TABLE 会直接失败。"));
        }
        if edit.auto_increment {
            return Err(
                DbErrorInfo::new("unsupported", "PostgreSQL 不能给已有表新增 IDENTITY 列")
                    .with_detail(
                        "请在 SQL 编辑器里手工 `ADD COLUMN ... GENERATED BY DEFAULT AS IDENTITY`。",
                    ),
            );
        }
        let mut definition = format!(
            "ADD COLUMN {} {}",
            ddl.quote(&edit.name)?,
            edit.column_type.trim()
        );
        if !edit.nullable {
            definition.push_str(" NOT NULL");
        }
        if let Some(default) = edit
            .default_value
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            if default.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
                definition.push_str(" DEFAULT CURRENT_TIMESTAMP");
            } else {
                definition.push_str(&format!(" DEFAULT {}", ddl.literal(default)));
            }
        }
        statements.push(format!("ALTER TABLE {qualified} {definition}"));
        if !edit.comment.is_empty() {
            statements.push(format!(
                "COMMENT ON COLUMN {qualified}.{} IS {}",
                ddl.quote(&edit.name)?,
                ddl.literal(&edit.comment)
            ));
        }
    }

    // 索引：新增 / 改名 / 删除；改列或改唯一性需要先删后建。
    for index in &request.indexes {
        let existing = index
            .original_name
            .as_deref()
            .and_then(|name| detail.indexes.iter().find(|item| item.name == name));
        match existing {
            Some(existing) => {
                let same_columns = existing
                    .columns
                    .iter()
                    .map(|column| column.name.to_ascii_lowercase())
                    .eq(index.columns.iter().map(|name| name.to_ascii_lowercase()));
                if existing.unique != index.unique || !same_columns {
                    return Err(DbErrorInfo::new(
                        "unsupported",
                        format!(
                            "PostgreSQL 不支持原地修改索引 {} 的列或唯一性",
                            existing.name
                        ),
                    )
                    .with_detail("请先删除该索引，再新建一个。"));
                }
                if existing.name != index.name {
                    statements.push(format!(
                        "ALTER INDEX {} RENAME TO {}",
                        ddl.qualified(&request.database, &existing.name)?,
                        ddl.quote(&index.name)?
                    ));
                }
            }
            None => {
                if index.name.trim().is_empty() || index.columns.is_empty() {
                    return Err(DbErrorInfo::new("config", "新索引必须有名字和列"));
                }
                let columns = index
                    .columns
                    .iter()
                    .map(|name| ddl.quote(name))
                    .collect::<Result<Vec<_>, _>>()?;
                statements.push(format!(
                    "CREATE {}INDEX {} ON {qualified} ({})",
                    if index.unique { "UNIQUE " } else { "" },
                    ddl.qualified(&request.database, &index.name)?,
                    columns.join(", ")
                ));
            }
        }
    }
    let keep_indexes: Vec<&str> = request
        .indexes
        .iter()
        .filter_map(|index| index.original_name.as_deref())
        .collect();
    for existing in &detail.indexes {
        if existing.primary || keep_indexes.contains(&existing.name.as_str()) {
            continue;
        }
        statements.push(format!(
            "DROP INDEX {}",
            ddl.qualified(&request.database, &existing.name)?
        ));
        destructive = true;
    }

    Ok((
        statements,
        Some(
            "PostgreSQL 的 ALTER TABLE 会按列动作拆成多条语句并整体回滚；改类型在数据不兼容时会失败"
                .to_string(),
        ),
        destructive,
    ))
}

include!("schema_ops/alter.rs");

include!("schema_ops/schema_tests.rs");
