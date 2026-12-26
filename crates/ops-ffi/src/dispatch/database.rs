use super::*;
pub(super) async fn run(
    method: &str,
    args: &Value,
    state: &AppState,
    host: &Host,
    request: u64,
) -> Reply {
    match method {
        "db_profile_list" => encode(commands::db_profile_list(state)),
        "db_profile_get" => encode(commands::db_profile_get(state, arg(args, "id")?)),
        "db_profile_save" => {
            encode(Box::pin(commands::db_profile_save(state, arg(args, "request")?)).await)
        }
        "db_profile_delete" => {
            encode(Box::pin(commands::db_profile_delete(state, arg(args, "id")?)).await)
        }
        "db_test_connection" => {
            encode(Box::pin(commands::db_test_connection(state, arg(args, "request")?)).await)
        }
        "db_connect" => encode(
            Box::pin(commands::db_connect(
                state,
                arg(args, "profileId")?,
                arg(args, "sessionId")?,
            ))
            .await,
        ),
        "db_session_info" => {
            encode(Box::pin(commands::db_session_info(state, arg(args, "sessionId")?)).await)
        }
        "db_disconnect" => {
            encode(Box::pin(commands::db_disconnect(state, arg(args, "sessionId")?)).await)
        }
        "db_profile_status" => {
            encode(Box::pin(commands::db_profile_status(state, arg(args, "profileId")?)).await)
        }
        "db_profile_close" => {
            encode(Box::pin(commands::db_profile_close(state, arg(args, "profileId")?)).await)
        }
        "db_use_database" => encode(
            Box::pin(commands::db_use_database(
                state,
                arg(args, "sessionId")?,
                arg(args, "database")?,
            ))
            .await,
        ),
        "db_metadata_databases" => encode(
            Box::pin(commands::db_metadata_databases(
                state,
                arg(args, "profileId")?,
            ))
            .await,
        ),
        "db_metadata_tables" => encode(
            Box::pin(commands::db_metadata_tables(
                state,
                arg(args, "profileId")?,
                arg(args, "database")?,
            ))
            .await,
        ),
        "db_metadata_table" => encode(
            Box::pin(commands::db_metadata_table(
                state,
                arg(args, "profileId")?,
                arg(args, "database")?,
                arg(args, "table")?,
            ))
            .await,
        ),
        "db_metadata_invalidate" => encode(
            Box::pin(commands::db_metadata_invalidate(
                state,
                arg(args, "profileId")?,
            ))
            .await,
        ),
        "db_table_browse" => {
            encode(Box::pin(commands::db_table_browse(state, arg(args, "request")?)).await)
        }
        "db_read_cell" => encode(
            Box::pin(commands::db_read_cell(
                state,
                arg(args, "profileId")?,
                arg(args, "database")?,
                arg(args, "table")?,
                arg(args, "keyValues")?,
                arg(args, "column")?,
                arg(args, "maxBytes")?,
            ))
            .await,
        ),
        "db_chat_connect" => {
            encode(Box::pin(commands::db_chat_connect(state, arg(args, "profileId")?)).await)
        }
        "db_chat_query_kind" => encode(commands::db_chat_query_kind(arg(args, "sql")?)),
        "db_chat_query_start" => encode(
            Box::pin(commands::db_chat_query_start(
                state,
                arg(args, "sessionId")?,
                arg(args, "sql")?,
                arg(args, "budget")?,
                arg(args, "access")?,
            ))
            .await,
        ),
        "db_query_start" => encode(
            Box::pin(commands::db_query_start(
                state,
                arg(args, "sessionId")?,
                arg(args, "sql")?,
                arg(args, "budget")?,
            ))
            .await,
        ),
        "db_query_next" => {
            encode(Box::pin(commands::db_query_next(state, arg(args, "queryId")?)).await)
        }
        "db_query_cancel" => {
            encode(Box::pin(commands::db_query_cancel(state, arg(args, "queryId")?)).await)
        }
        "db_query_release" => {
            encode(Box::pin(commands::db_query_release(state, arg(args, "queryId")?)).await)
        }
        "db_query_state" => {
            encode(Box::pin(commands::db_query_state(state, arg(args, "queryId")?)).await)
        }
        "db_pick_export_path" => encode(
            Box::pin(commands::db_pick_export_path(
                host.clone(),
                state,
                arg(args, "suggestedName")?,
                arg(args, "format")?,
            ))
            .await,
        ),
        "db_export_start" => encode(
            Box::pin(commands::db_export_start(
                state,
                arg(args, "profileId")?,
                arg(args, "request")?,
            ))
            .await,
        ),
        "db_export_status" => {
            encode(Box::pin(commands::db_export_status(state, arg(args, "exportId")?)).await)
        }
        "db_export_outcome" => {
            encode(Box::pin(commands::db_export_outcome(state, arg(args, "exportId")?)).await)
        }
        "db_export_cancel" => {
            encode(Box::pin(commands::db_export_cancel(state, arg(args, "exportId")?)).await)
        }
        "db_export_remove" => {
            encode(Box::pin(commands::db_export_remove(state, arg(args, "exportId")?)).await)
        }
        "db_history_list" => encode(commands::db_history_list(state, arg(args, "profileId")?)),
        "db_history_record" => encode(commands::db_history_record(state, arg(args, "request")?)),
        "db_history_clear" => encode(commands::db_history_clear(state, arg(args, "profileId")?)),
        "db_open_sql_file" => encode(Box::pin(commands::db_open_sql_file(host.clone())).await),
        "db_save_sql_file" => encode(
            Box::pin(commands::db_save_sql_file(
                host.clone(),
                arg(args, "sql")?,
                arg(args, "suggestedName")?,
            ))
            .await,
        ),
        "db_module_info" => Ok(json!(commands::db_module_info())),
        "db_engines_catalog" => Ok(json!(commands::db_engines_catalog())),
        "db_redis_connect" => {
            encode(Box::pin(commands::db_redis_connect(state, arg(args, "profileId")?)).await)
        }
        "db_redis_scan" => encode(
            Box::pin(commands::db_redis_scan(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "pattern")?,
                arg(args, "cursor")?,
                arg(args, "count")?,
            ))
            .await,
        ),
        "db_redis_key_info" => encode(
            Box::pin(commands::db_redis_key_info(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
            ))
            .await,
        ),
        "db_redis_read_value" => encode(
            Box::pin(commands::db_redis_read_value(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "full")?,
            ))
            .await,
        ),
        "db_redis_write_string" => encode(
            Box::pin(commands::db_redis_write_string(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "value")?,
                arg(args, "binary")?,
            ))
            .await,
        ),
        "db_redis_key_create" => encode(
            Box::pin(commands::db_redis_key_create(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "value")?,
            ))
            .await,
        ),
        "db_redis_set_scan" => encode(
            Box::pin(commands::db_redis_set_scan(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "cursor")?,
                arg(args, "count")?,
            ))
            .await,
        ),
        "db_redis_list_page" => encode(
            Box::pin(commands::db_redis_list_page(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "start")?,
                arg(args, "count")?,
            ))
            .await,
        ),
        "db_redis_zset_page" => encode(
            Box::pin(commands::db_redis_zset_page(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "start")?,
                arg(args, "count")?,
            ))
            .await,
        ),
        "db_redis_hash_scan" => encode(
            Box::pin(commands::db_redis_hash_scan(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "cursor")?,
                arg(args, "count")?,
            ))
            .await,
        ),
        "db_redis_write_hash_field" => encode(
            Box::pin(commands::db_redis_write_hash_field(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "field")?,
                arg(args, "value")?,
            ))
            .await,
        ),
        "db_redis_write_list" => encode(
            Box::pin(commands::db_redis_write_list(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "action")?,
            ))
            .await,
        ),
        "db_redis_write_set" => encode(
            Box::pin(commands::db_redis_write_set(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "member")?,
                arg(args, "add")?,
            ))
            .await,
        ),
        "db_redis_write_zset" => encode(
            Box::pin(commands::db_redis_write_zset(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "member")?,
                arg(args, "score")?,
            ))
            .await,
        ),
        "db_redis_key_delete" => encode(
            Box::pin(commands::db_redis_key_delete(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
            ))
            .await,
        ),
        "db_chat_redis_expire" => encode(
            Box::pin(commands::db_chat_redis_expire(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "ttlMs")?,
                arg(args, "access")?,
            ))
            .await,
        ),
        "db_redis_key_expire" => encode(
            Box::pin(commands::db_redis_key_expire(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "key")?,
                arg(args, "ttlMs")?,
            ))
            .await,
        ),
        "db_redis_key_rename" => encode(
            Box::pin(commands::db_redis_key_rename(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "oldKey")?,
                arg(args, "newKey")?,
                arg(args, "overwrite")?,
            ))
            .await,
        ),
        "db_redis_publish" => encode(
            Box::pin(commands::db_redis_publish(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "channel")?,
                arg(args, "message")?,
            ))
            .await,
        ),
        "db_chat_redis_subscribe" => encode(
            Box::pin(commands::db_chat_redis_subscribe(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "channel")?,
                bridge::channel(host, "redis-message", request),
                arg(args, "access")?,
            ))
            .await,
        ),
        "db_redis_subscribe" => encode(
            Box::pin(commands::db_redis_subscribe(
                state,
                arg(args, "profileId")?,
                arg(args, "dbIndex")?,
                arg(args, "channel")?,
                bridge::channel(host, "redis-message", request),
            ))
            .await,
        ),
        "db_redis_unsubscribe" => {
            encode(Box::pin(commands::db_redis_unsubscribe(state, arg(args, "subId")?)).await)
        }
        _ => Err(json!(format!("Unknown method: {method}"))),
    }
}
