#[cfg(test)]
mod tests {
    use super::{preview as preview_with_adapter, NewColumn, SchemaChange};
    use crate::database::adapter::AdapterSet;

    /// 这些测试锁的是 MySQL 生成的 DDL 文本。
    fn preview(change: &SchemaChange) -> Result<super::SchemaPreview, super::DbErrorInfo> {
        preview_with_adapter(&AdapterSet::mysql(), change)
    }

    #[test]
    fn sqlite_ddl_uses_native_syntax() {
        let sqlite = AdapterSet::of("sqlite").expect("sqlite registered");
        let create = preview_with_adapter(
            &sqlite,
            &SchemaChange::CreateTable {
                database: "main".to_string(),
                table: "notes".to_string(),
                columns: vec![
                    NewColumn {
                        name: "id".to_string(),
                        column_type: "INTEGER".to_string(),
                        nullable: false,
                        auto_increment: true,
                        default_value: None,
                        comment: String::new(),
                    },
                    NewColumn {
                        name: "body".to_string(),
                        column_type: "TEXT".to_string(),
                        nullable: true,
                        auto_increment: false,
                        default_value: None,
                        comment: String::new(),
                    },
                ],
                primary_key: vec!["id".to_string()],
                engine: Some("InnoDB".to_string()),
                charset: None,
                collation: None,
            },
        )
        .expect("preview");
        assert!(
            create.sql.contains("INTEGER PRIMARY KEY AUTOINCREMENT"),
            "自增必须落成 SQLite 原生语法：{}",
            create.sql
        );
        assert!(
            !create.sql.to_uppercase().contains("ENGINE"),
            "SQLite 不能出现 ENGINE：{}",
            create.sql
        );
        assert!(create.warning.is_some(), "忽略表选项必须提示");

        // SQLite 没有 CREATE OR REPLACE VIEW：OR REPLACE 必须先删。
        let view = preview_with_adapter(
            &sqlite,
            &SchemaChange::SaveView {
                database: "main".to_string(),
                view: "notes_v".to_string(),
                select_sql: "SELECT id FROM notes".to_string(),
                or_replace: true,
            },
        )
        .expect("view");
        assert!(view.sql.starts_with("DROP VIEW IF EXISTS"), "{}", view.sql);
        assert!(view.sql.contains("CREATE VIEW"));
    }

    #[test]
    fn non_mysql_engines_are_rejected_with_a_reason() {
        let pg = AdapterSet::of("postgres").expect("pg registered");
        // `DROP VIEW` 是标准 SQL，PostgreSQL 也能用；用"建库"验证拒绝路径。
        let error = preview_with_adapter(
            &pg,
            &SchemaChange::CreateDatabase {
                name: "x".to_string(),
                charset: None,
                collation: None,
            },
        )
        .unwrap_err();
        assert_eq!(error.stage, "unsupported");
        assert!(
            error.detail.is_some(),
            "拒绝必须带后续动作说明，不能只给一句话"
        );
    }

    #[test]
    fn view_definition_rejects_second_statement() {
        let error = preview(&SchemaChange::SaveView {
            database: "db".to_string(),
            view: "v".to_string(),
            select_sql: "SELECT 1; DROP TABLE users".to_string(),
            or_replace: true,
        })
        .unwrap_err();
        assert_eq!(error.stage, "permission");
    }

    #[test]
    fn view_definition_must_be_select() {
        let error = preview(&SchemaChange::SaveView {
            database: "db".to_string(),
            view: "v".to_string(),
            select_sql: "DELETE FROM users".to_string(),
            or_replace: false,
        })
        .unwrap_err();
        assert_eq!(error.stage, "permission");
    }

    #[test]
    fn create_table_rejects_unsafe_column_type() {
        let error = preview(&SchemaChange::CreateTable {
            database: "db".to_string(),
            table: "t".to_string(),
            columns: vec![NewColumn {
                name: "id".to_string(),
                column_type: "INT); DROP TABLE users; --".to_string(),
                nullable: false,
                auto_increment: false,
                default_value: None,
                comment: String::new(),
            }],
            primary_key: vec![],
            engine: None,
            charset: None,
            collation: None,
        })
        .unwrap_err();
        assert_eq!(error.stage, "config");
    }

    #[test]
    fn create_table_builds_quoted_ddl() {
        let preview = preview(&SchemaChange::CreateTable {
            database: "ops".to_string(),
            table: "orders".to_string(),
            columns: vec![
                NewColumn {
                    name: "id".to_string(),
                    column_type: "BIGINT".to_string(),
                    nullable: false,
                    auto_increment: true,
                    default_value: None,
                    comment: "主键".to_string(),
                },
                NewColumn {
                    name: "note".to_string(),
                    column_type: "VARCHAR(255)".to_string(),
                    nullable: true,
                    auto_increment: false,
                    default_value: Some("it's".to_string()),
                    comment: String::new(),
                },
            ],
            primary_key: vec!["id".to_string()],
            engine: Some("InnoDB".to_string()),
            charset: Some("utf8mb4".to_string()),
            collation: None,
        })
        .unwrap();
        assert!(preview.sql.contains("`id` BIGINT NOT NULL AUTO_INCREMENT"));
        assert!(preview.sql.contains("DEFAULT 'it''s'"));
        assert!(preview.sql.contains("PRIMARY KEY (`id`)"));
        assert!(preview.sql.contains("ENGINE=`InnoDB`"));
    }

    #[test]
    fn database_names_are_quoted() {
        let result = preview(&SchemaChange::CreateDatabase {
            name: "ops`test".to_string(),
            charset: Some("utf8mb4".to_string()),
            collation: None,
        })
        .unwrap();
        assert_eq!(
            result.sql,
            "CREATE DATABASE `ops``test` CHARACTER SET `utf8mb4`;"
        );
    }
}

#[cfg(test)]
mod alter_tests {
    use super::{
        alter_table_preview as alter_table_preview_with_adapter, AlterTableRequest, ColumnEdit,
        IndexEdit,
    };
    use crate::database::adapter::AdapterSet;
    use crate::database::model::{DbIndex, DbIndexColumn, DbTableColumn, DbTableDetail};

    fn alter_table_preview(
        detail: &DbTableDetail,
        request: &AlterTableRequest,
    ) -> Result<super::SchemaPreview, super::DbErrorInfo> {
        alter_table_preview_with_adapter(&AdapterSet::mysql(), detail, request)
    }

    fn detail() -> DbTableDetail {
        DbTableDetail {
            database: "db".to_string(),
            table: "users".to_string(),
            kind: "table".to_string(),
            engine: Some("InnoDB".to_string()),
            collation: None,
            estimated_rows: Some(1),
            comment: String::new(),
            create_sql: None,
            columns: vec![
                DbTableColumn {
                    name: "id".to_string(),
                    ordinal: 1,
                    data_type: "bigint".to_string(),
                    column_type: "bigint".to_string(),
                    nullable: false,
                    default_value: None,
                    default_expression: None,
                    primary_key: true,
                    auto_increment: true,
                    unsigned: false,
                    charset: None,
                    collation: None,
                    comment: String::new(),
                },
                DbTableColumn {
                    name: "name".to_string(),
                    ordinal: 2,
                    data_type: "varchar".to_string(),
                    column_type: "varchar(64)".to_string(),
                    nullable: false,
                    default_value: None,
                    default_expression: None,
                    primary_key: false,
                    auto_increment: false,
                    unsigned: false,
                    charset: None,
                    collation: None,
                    comment: String::new(),
                },
            ],
            indexes: vec![
                DbIndex {
                    name: "PRIMARY".to_string(),
                    unique: true,
                    primary: true,
                    kind: "BTREE".to_string(),
                    columns: vec![DbIndexColumn {
                        name: "id".to_string(),
                        seq: 1,
                        sub_part: None,
                        direction: None,
                    }],
                },
                DbIndex {
                    name: "idx_name".to_string(),
                    unique: false,
                    primary: false,
                    kind: "BTREE".to_string(),
                    columns: vec![DbIndexColumn {
                        name: "name".to_string(),
                        seq: 1,
                        sub_part: None,
                        direction: None,
                    }],
                },
            ],
            primary_key: vec!["id".to_string()],
            reliable_key: None,
        }
    }

    #[test]
    fn alter_generates_change_index_and_add_column() {
        let result = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns: vec![
                    ColumnEdit {
                        original_name: Some("id".to_string()),
                        name: "user_id".to_string(),
                        column_type: "bigint".to_string(),
                        nullable: false,
                        auto_increment: true,
                        default_value: None,
                        comment: String::new(),
                    },
                    ColumnEdit {
                        original_name: Some("name".to_string()),
                        name: "name".to_string(),
                        column_type: "varchar(128)".to_string(),
                        nullable: true,
                        auto_increment: false,
                        default_value: None,
                        comment: "display".to_string(),
                    },
                    ColumnEdit {
                        original_name: None,
                        name: "created_at".to_string(),
                        column_type: "DATETIME".to_string(),
                        nullable: true,
                        auto_increment: false,
                        default_value: None,
                        comment: String::new(),
                    },
                ],
                indexes: vec![IndexEdit {
                    original_name: Some("idx_name".to_string()),
                    name: "idx_name".to_string(),
                    columns: vec!["name".to_string()],
                    unique: true,
                }],
                primary_key: None,
            },
        )
        .unwrap();
        assert!(result.sql.contains("CHANGE COLUMN `id` `user_id`"));
        assert!(result.sql.contains("CHANGE COLUMN `name`"));
        assert!(result.sql.contains("ADD COLUMN `created_at`"));
        assert!(result.sql.contains("ADD UNIQUE INDEX `idx_name`"));
        assert!(result.destructive);
    }

    #[test]
    fn primary_column_cannot_be_dropped() {
        let error = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns: vec![ColumnEdit {
                    original_name: Some("name".to_string()),
                    name: "name".to_string(),
                    column_type: "varchar(64)".to_string(),
                    nullable: false,
                    auto_increment: false,
                    default_value: None,
                    comment: String::new(),
                }],
                indexes: vec![],
                primary_key: None,
            },
        )
        .unwrap_err();
        assert_eq!(error.stage, "permission");
    }

    fn base_columns() -> Vec<ColumnEdit> {
        vec![
            ColumnEdit {
                original_name: Some("id".to_string()),
                name: "id".to_string(),
                column_type: "bigint".to_string(),
                nullable: false,
                auto_increment: true,
                default_value: None,
                comment: String::new(),
            },
            ColumnEdit {
                original_name: Some("name".to_string()),
                name: "name".to_string(),
                column_type: "varchar(64)".to_string(),
                nullable: false,
                auto_increment: false,
                default_value: None,
                comment: String::new(),
            },
        ]
    }

    fn index_edits() -> Vec<IndexEdit> {
        vec![IndexEdit {
            original_name: Some("idx_name".to_string()),
            name: "idx_name".to_string(),
            columns: vec!["name".to_string()],
            unique: false,
        }]
    }

    #[test]
    fn reordering_columns_emits_modify_with_position() {
        let mut columns = base_columns();
        columns.swap(0, 1);
        let result = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns,
                indexes: index_edits(),
                primary_key: None,
            },
        )
        .unwrap();
        assert!(result.sql.contains("MODIFY COLUMN `name`"));
        assert!(result.sql.contains("FIRST"));
        assert!(!result.sql.contains("MODIFY COLUMN `id`"));
    }

    #[test]
    fn adding_column_in_the_middle_uses_after() {
        let mut columns = base_columns();
        columns.insert(
            1,
            ColumnEdit {
                original_name: None,
                name: "created_at".to_string(),
                column_type: "datetime".to_string(),
                nullable: true,
                auto_increment: false,
                default_value: None,
                comment: String::new(),
            },
        );
        let result = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns,
                indexes: index_edits(),
                primary_key: None,
            },
        )
        .unwrap();
        assert!(result
            .sql
            .contains("ADD COLUMN `created_at` datetime NULL AFTER `id`"));
    }

    #[test]
    fn dropping_primary_key_is_destructive() {
        let mut columns = base_columns();
        // 自增列必须留在主键里，这里先去掉自增再删主键。
        columns[0].auto_increment = false;
        let result = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns,
                indexes: index_edits(),
                primary_key: Some(vec![]),
            },
        )
        .unwrap();
        assert!(result.sql.contains("DROP PRIMARY KEY"));
        assert!(result.destructive);
    }

    #[test]
    fn changing_primary_key_replaces_it() {
        let mut columns = base_columns();
        // 自增列必须留在主键里，这里先去掉自增，模拟"把主键换成 name"。
        columns[0].auto_increment = false;
        let result = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns,
                indexes: index_edits(),
                primary_key: Some(vec!["name".to_string()]),
            },
        )
        .unwrap();
        assert!(result.sql.contains("DROP PRIMARY KEY"));
        assert!(result.sql.contains("ADD PRIMARY KEY (`name`)"));
    }

    #[test]
    fn auto_increment_column_must_stay_in_primary_key() {
        let error = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns: base_columns(),
                indexes: index_edits(),
                primary_key: Some(vec!["name".to_string()]),
            },
        )
        .unwrap_err();
        assert_eq!(error.stage, "config");
    }

    #[test]
    fn nullable_primary_key_column_is_rejected() {
        let mut columns = base_columns();
        columns[1].nullable = true;
        let error = alter_table_preview(
            &detail(),
            &AlterTableRequest {
                database: "db".to_string(),
                table: "users".to_string(),
                columns,
                indexes: index_edits(),
                primary_key: Some(vec!["name".to_string()]),
            },
        )
        .unwrap_err();
        assert_eq!(error.stage, "config");
    }
}

#[cfg(test)]
mod ddl_error_tests {
    use super::ddl_error;
    use crate::database::model::DbErrorInfo;

    #[test]
    fn fatal_error_is_outcome_unknown_and_not_retryable() {
        let mapped = ddl_error(
            0,
            true,
            DbErrorInfo::new("tcp", "connection reset").retryable(true),
        );
        assert_eq!(mapped.stage, "outcome_unknown");
        assert!(!mapped.retryable);
        assert!(mapped
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("是否生效未知")));
    }

    #[test]
    fn partial_failure_keeps_executed_count() {
        let mapped = ddl_error(1, false, DbErrorInfo::new("query", "bad view"));
        assert_eq!(mapped.stage, "query");
        assert!(mapped
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("前 1 条")));
    }

    #[test]
    fn first_non_fatal_failure_has_no_partial_detail() {
        let mapped = ddl_error(0, false, DbErrorInfo::new("query", "bad ddl"));
        assert!(mapped.detail.is_none());
    }
}
