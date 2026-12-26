//! Additional task-scoped checks for Work. Database account privileges still apply.
use super::model::DbErrorInfo;

#[derive(Clone, Copy, PartialEq, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    Create,
    Change,
    Delete,
    Maintain,
    Listen,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAccess {
    pub profile_id: String,
    pub revision: i64,
    pub database: Option<String>,
    pub timeout_ms: u64,
    pub grants: Vec<Access>,
    pub expected: Access,
    pub delete_confirmation: Option<String>,
    pub monitoring: bool,
}

impl ChatAccess {
    pub fn check(&self, id: &str, read_only: bool, kind: Access) -> Result<(), DbErrorInfo> {
        if self.profile_id != id
            || self.expected != kind
            || !self.grants.contains(&kind)
            || (read_only && kind != Access::Read && kind != Access::Listen)
            || (self.monitoring && (kind != Access::Read || !self.grants.contains(&Access::Listen)))
        {
            return Err(DbErrorInfo::new(
                "permission",
                "数据库任务未授权此操作，请检查连接和权限",
            ));
        }
        Ok(())
    }
}

fn denied() -> DbErrorInfo {
    DbErrorInfo::new(
        "permission",
        "无法安全判定 SQL 权限。请使用单条明确的语句，复杂脚本请在数据库工作台审查。",
    )
}

// Restrict the chat surface to an unambiguous subset. Reject comments, escaped
// quotes and multiple statements rather than guessing server SQL modes.
pub fn classify(sql: &str) -> Result<Access, DbErrorInfo> {
    use Access::*;
    let sql = sql.trim().strip_suffix(';').unwrap_or(sql.trim());
    if sql.is_empty()
        || sql.contains([';', '\\', '\0', '$', '#'])
        || sql.contains("--")
        || sql.contains("/*")
        || sql.contains("*/")
    {
        return Err(denied());
    }
    let mut tokens = Vec::new();
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        if matches!(c, '\'' | '"' | '`') {
            if !chars.by_ref().any(|ch| ch == c) {
                return Err(denied());
            }
            tokens.push("?".to_owned());
        } else if c.is_alphanumeric() || c == '_' {
            let mut word = c.to_string();
            while chars
                .peek()
                .is_some_and(|ch| ch.is_alphanumeric() || *ch == '_')
            {
                word.push(chars.next().unwrap());
            }
            tokens.push(word.to_ascii_uppercase());
        } else {
            tokens.push(c.to_string());
        }
    }
    let words: Vec<_> = tokens.iter().map(String::as_str).collect();
    let first = *words.first().ok_or_else(denied)?;
    let kind = match first {
        "SELECT" | "SHOW" | "DESC" | "DESCRIBE" | "VALUES" | "EXPLAIN" | "WITH" => Read,
        "CREATE" => Create,
        "ALTER" if words.get(1) == Some(&"TABLE") && words.contains(&"ADD") => Create,
        "ALTER" if words.get(1) == Some(&"TABLE") && words.contains(&"DROP") => Delete,
        "ALTER" if words.get(1) == Some(&"TABLE") => Change,
        "UPDATE" | "RENAME" => Change,
        "INSERT" => Create,
        "DROP" | "DELETE" | "TRUNCATE" => Delete,
        "VACUUM" | "ANALYZE" | "REINDEX" | "OPTIMIZE" => Maintain,
        _ => return Err(denied()),
    };
    // Work accepts ordinary object DDL only, never administrative statements,
    // database drops or multi-target mutations. Require explicit object names.
    let second = words.get(1).copied();
    if (first == "CREATE"
        && !matches!(
            second,
            Some("DATABASE" | "SCHEMA" | "TABLE" | "INDEX" | "VIEW" | "UNIQUE")
        ))
        || (first == "DROP" && !matches!(second, Some("TABLE" | "INDEX" | "VIEW")))
        || (first == "RENAME" && second != Some("TABLE"))
        || (first == "DELETE" && second != Some("FROM"))
        || (first == "INSERT" && second != Some("INTO"))
    {
        return Err(denied());
    }
    // Refuse whole-table mutations and a WHERE that only belongs to a subquery.
    let mut depth = 0i32;
    let mut filtered = false;
    for (i, &word) in words.iter().enumerate() {
        match word {
            "(" => depth += 1,
            ")" => depth -= 1,
            "WHERE" if depth == 0 => {
                let predicate = &words[i + 1..];
                if matches!(predicate, [] | ["TRUE", ..] | ["1"] | ["1", "=", "1", ..]) {
                    return Err(denied());
                }
                filtered = true;
            }
            _ => {}
        }
        if depth < 0 {
            return Err(denied());
        }
        let next = words.get(i + 1).copied();
        let prev = i.checked_sub(1).and_then(|j| words.get(j)).copied();
        if matches!(
            word,
            "CALL"
                | "LOAD"
                | "DISCARD"
                | "IMPORT"
                | "PARTITION"
                | "EXCHANGE"
                | "PUBLISH"
                | "SUBSCRIPTION"
                | "PUBLICATION"
                | "DEFINER"
                | "PROXY"
                | "MERGE"
                | "VIRTUAL"
                | "RESET"
                | "EXECUTE"
                | "EXEC"
                | "DO"
                | "COPY"
                | "PROGRAM"
                | "OUTFILE"
                | "DUMPFILE"
                | "ATTACH"
                | "DETACH"
                | "GRANT"
                | "REVOKE"
                | "FUNCTION"
                | "PROCEDURE"
                | "TRIGGER"
                | "EVENT"
                | "EXTENSION"
                | "ROLE"
                | "USER"
                | "TABLESPACE"
                | "DIRECTORY"
                | "SERVER"
                | "FOREIGN"
                | "REPLACE"
                | "CASCADE"
                | "LOCK"
                | "CONCURRENTLY"
                | "TEMP"
                | "TEMPORARY"
        ) || (word == "INTO" && first != "INSERT")
            || (i > 0
                && matches!(
                    word,
                    "INSERT"
                        | "UPDATE"
                        | "DELETE"
                        | "ALTER"
                        | "TRUNCATE"
                        | "CREATE"
                        | "ANALYZE"
                        | "VACUUM"
                        | "REINDEX"
                ))
            || (word == "DROP" && i != 0 && !(first == "ALTER" && kind == Delete))
            || (word == "RENAME" && i != 0 && !(first == "ALTER" && kind == Change))
            || (matches!(first, "DROP" | "ALTER" | "RENAME" | "TRUNCATE")
                && word == ","
                && depth == 0)
            || (kind != Read && word == "." && !prev.is_some_and(|p| p.parse::<u64>().is_ok()))
            || (kind != Read && word == "JOIN")
            || (word == "ADD" && first == "ALTER" && kind != Create)
            || (word == "SET" && first != "UPDATE" && first != "ALTER")
            || (word == ":" && next == Some("="))
        {
            return Err(denied());
        }
        if next == Some("(")
            && (word == "?"
                || word
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_'))
        {
            // A table or index column list is not a function call.
            let columns =
                matches!(prev, Some("TABLE" | "INTO" | "ON" | "EXISTS")) && kind == Create;
            if !columns
                && (prev == Some(".")
                    || !matches!(
                        word,
                        "SELECT"
                            | "IN"
                            | "EXISTS"
                            | "NOT"
                            | "AS"
                            | "WHERE"
                            | "AND"
                            | "OR"
                            | "FROM"
                            | "BY"
                            | "OVER"
                            | "VALUES"
                            | "LIMIT"
                            | "ON"
                            | "KEY"
                            | "UNIQUE"
                            | "CHECK"
                            | "VARCHAR"
                            | "CHAR"
                            | "DECIMAL"
                            | "NUMERIC"
                            | "INT"
                            | "TIMESTAMP"
                            | "COUNT"
                            | "SUM"
                            | "AVG"
                            | "MIN"
                            | "MAX"
                            | "ROUND"
                            | "ABS"
                            | "CAST"
                            | "COALESCE"
                            | "UPPER"
                            | "LOWER"
                            | "LENGTH"
                            | "SUBSTR"
                            | "CONCAT"
                            | "DATE"
                            | "NOW"
                            | "DATABASE"
                            | "CURRENT_DATABASE"
                            | "VERSION"
                            | "SQLITE_VERSION"
                            | "PG_DATABASE_SIZE"
                            | "PG_RELATION_SIZE"
                            | "PG_TOTAL_RELATION_SIZE"
                            | "PG_SIZE_PRETTY"
                    ))
            {
                return Err(denied());
            }
        }
    }
    if depth != 0 || (matches!(first, "UPDATE" | "DELETE") && !filtered) {
        return Err(DbErrorInfo::new(
            "permission",
            "禁止无外层 WHERE 的更新或删除，请先限定目标行",
        ));
    }
    Ok(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_operation_classes() {
        for (sql, expected) in [
            ("select count(*) from orders;", Access::Read),
            ("SELECT table_schema, COUNT(*) AS table_count FROM information_schema.tables WHERE table_schema NOT IN ('mysql','sys') GROUP BY table_schema ORDER BY table_schema", Access::Read),
            ("CREATE TABLE t(id INT)", Access::Create),
            ("INSERT INTO t(id) VALUES (1)", Access::Create),
            ("UPDATE t SET name='drop' WHERE id=1", Access::Change),
            ("delete from t where id = 1", Access::Delete),
            ("DROP TABLE t", Access::Delete),
            ("ALTER TABLE t DROP COLUMN x", Access::Delete),
            ("ALTER TABLE t ADD COLUMN y INT", Access::Create),
            ("VACUUM", Access::Maintain),
        ] {
            assert_eq!(classify(sql).unwrap(), expected);
        }
        for sql in [
            "SELECT 1; DROP TABLE t",
            "WITH x AS (DELETE FROM t RETURNING *) SELECT * FROM x",
            "SELECT unsafe_fn()",
            "SELECT * INTO foo FROM t",
            "SELECT 1 /*! INTO OUTFILE */",
            "EXPLAIN ANALYZE DELETE FROM t",
            "ALTER TABLE t DROP COLUMN x, ADD COLUMN y INT",
            "WITH x AS (SELECT 1) MERGE INTO t USING x",
            "INSERT INTO t VALUES (1) ON CONFLICT DO UPDATE SET id=1",
            "CALL p()",
            "DELETE FROM t WHERE 1=1",
            "DROP DATABASE other",
            "DROP TABLE other.t",
            "CREATE SUBSCRIPTION test",
            "RENAME TABLE t TO other.t",
            "DELETE FROM t",
            "UPDATE t SET a=(SELECT a FROM s WHERE id=1)",
            "DELETE FROM t WHERE id IN (SELECT id FROM x",
        ] {
            assert!(classify(sql).is_err(), "{sql}");
        }
    }
    #[test]
    fn checks_target_grants_read_only_and_monitoring() {
        use Access::*;
        let mut policy = ChatAccess {
            profile_id: "a".into(),
            revision: 1,
            database: None,
            timeout_ms: 30000,
            grants: vec![Read],
            expected: Read,
            delete_confirmation: None,
            monitoring: false,
        };
        assert!(policy.check("a", true, Read).is_ok());
        assert!(policy.check("b", false, Read).is_err());
        policy.monitoring = true;
        assert!(policy.check("a", false, Read).is_err());
        policy.grants.push(Listen);
        assert!(policy.check("a", true, Read).is_ok());
        policy.monitoring = false;
        policy.expected = Delete;
        assert!(policy.check("a", false, Delete).is_err());
        policy.grants.push(Delete);
        assert!(policy.check("a", true, Delete).is_err());
        assert!(policy.check("a", false, Delete).is_ok());
    }
}
