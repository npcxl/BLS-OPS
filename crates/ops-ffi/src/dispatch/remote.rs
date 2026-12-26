use super::*;
pub(super) async fn run(
    method: &str,
    args: &Value,
    state: &AppState,
    host: &Host,
    _request: u64,
) -> Reply {
    match method {
        "docker_snapshot" => {
            encode(Box::pin(commands::docker_snapshot(state, arg(args, "sessionId")?)).await)
        }
        "docker_logs" => encode(
            Box::pin(commands::docker_logs(
                state,
                arg(args, "sessionId")?,
                arg(args, "container")?,
                arg(args, "lines")?,
            ))
            .await,
        ),
        "docker_container_action" => encode(
            Box::pin(commands::docker_container_action(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "action")?,
                arg(args, "container")?,
            ))
            .await,
        ),
        "docker_inspect_container" => encode(
            Box::pin(commands::docker_inspect_container(
                state,
                arg(args, "sessionId")?,
                arg(args, "container")?,
            ))
            .await,
        ),
        "docker_image_remove" => encode(
            Box::pin(commands::docker_image_remove(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "image")?,
            ))
            .await,
        ),
        "docker_prune" => encode(
            Box::pin(commands::docker_prune(
                host.clone(),
                state,
                arg(args, "sessionId")?,
            ))
            .await,
        ),
        "credential_list" => encode(commands::credential_list(state)),
        "credential_save" => encode(commands::credential_save(
            state,
            arg(args, "credential")?,
            arg(args, "secret")?,
            arg(args, "passphrase")?,
        )),
        "credential_delete" => encode(commands::credential_delete(
            state,
            arg(args, "id")?,
            arg(args, "force")?,
        )),
        "credential_read_private_key_file" => encode(
            Box::pin(commands::credential_read_private_key_file(arg(
                args, "path",
            )?))
            .await,
        ),
        "probe_nginx_environment" => encode(
            Box::pin(commands::probe_nginx_environment(
                state,
                arg(args, "sessionId")?,
            ))
            .await,
        ),
        "known_host_list" => encode(commands::known_host_list(state)),
        "known_host_get" => encode(commands::known_host_get(
            state,
            arg(args, "host")?,
            arg(args, "port")?,
        )),
        "known_host_delete" => encode(commands::known_host_delete(state, arg(args, "id")?)),
        "known_host_trust" => encode(commands::known_host_trust(
            state,
            arg(args, "host")?,
            arg(args, "port")?,
            arg(args, "fingerprint")?,
            arg(args, "fingerprintType")?,
            arg(args, "trust")?,
        )),
        "monitor_system_info" => encode(
            Box::pin(commands::monitor_system_info(
                state,
                arg(args, "sessionId")?,
            ))
            .await,
        ),
        "monitor_cpu" => {
            encode(Box::pin(commands::monitor_cpu(state, arg(args, "sessionId")?)).await)
        }
        "monitor_memory" => {
            encode(Box::pin(commands::monitor_memory(state, arg(args, "sessionId")?)).await)
        }
        "monitor_disks" => {
            encode(Box::pin(commands::monitor_disks(state, arg(args, "sessionId")?)).await)
        }
        "monitor_network" => {
            encode(Box::pin(commands::monitor_network(state, arg(args, "sessionId")?)).await)
        }
        "monitor_processes" => {
            encode(Box::pin(commands::monitor_processes(state, arg(args, "sessionId")?)).await)
        }
        "monitor_snapshot" => {
            encode(Box::pin(commands::monitor_snapshot(state, arg(args, "sessionId")?)).await)
        }
        "server_list" => encode(commands::server_list(state)),
        "server_get" => encode(commands::server_get(state, arg(args, "id")?)),
        "server_save" => encode(commands::server_save(state, arg(args, "server")?)),
        "server_delete" => encode(commands::server_delete(state, arg(args, "id")?)),
        "server_set_favorite" => encode(commands::server_set_favorite(
            state,
            arg(args, "id")?,
            arg(args, "favorite")?,
        )),
        "server_move_to_group" => encode(commands::server_move_to_group(
            state,
            arg(args, "id")?,
            arg(args, "groupId")?,
        )),
        "group_list" => encode(commands::group_list(state)),
        "group_save" => encode(commands::group_save(state, arg(args, "group")?)),
        "group_delete" => encode(commands::group_delete(state, arg(args, "id")?)),
        "service_list" => {
            encode(Box::pin(commands::service_list(state, arg(args, "sessionId")?)).await)
        }
        "service_action" => encode(
            Box::pin(commands::service_action(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "action")?,
                arg(args, "unit")?,
            ))
            .await,
        ),
        "service_status" => encode(
            Box::pin(commands::service_status(
                state,
                arg(args, "sessionId")?,
                arg(args, "unit")?,
            ))
            .await,
        ),
        "journal_query" => encode(
            Box::pin(commands::journal_query(
                state,
                arg(args, "sessionId")?,
                arg(args, "unit")?,
                arg(args, "lines")?,
                arg(args, "priority")?,
            ))
            .await,
        ),
        "journal_disk_usage" => {
            encode(Box::pin(commands::journal_disk_usage(state, arg(args, "sessionId")?)).await)
        }
        "session_list" => encode(commands::session_list(state, arg(args, "limit")?)),
        "session_stats" => encode(Box::pin(commands::session_stats(state)).await),
        "history_record" => encode(commands::history_record(
            state,
            arg(args, "sessionId")?,
            arg(args, "serverId")?,
            arg(args, "serverName")?,
            arg(args, "command")?,
        )),
        "history_list" => encode(commands::history_list(
            state,
            arg(args, "limit")?,
            arg(args, "filter")?,
        )),
        "audit_log_list" => encode(commands::audit_log_list(state, arg(args, "limit")?)),
        "sftp_open" => encode(Box::pin(commands::sftp_open(state, arg(args, "sessionId")?)).await),
        "sftp_list_dir" => encode(
            Box::pin(commands::sftp_list_dir(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "directory_size_start" => encode(
            Box::pin(commands::directory_size_start(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "timeoutMs")?,
                arg(args, "force")?,
            ))
            .await,
        ),
        "directory_size_cancel" => encode(
            Box::pin(commands::directory_size_cancel(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "directory_size_status" => encode(
            Box::pin(commands::directory_size_status(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "directory_size_status_many" => encode(
            Box::pin(commands::directory_size_status_many(
                state,
                arg(args, "sessionId")?,
                arg(args, "paths")?,
            ))
            .await,
        ),
        "sftp_realpath" => encode(
            Box::pin(commands::sftp_realpath(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "sftp_stat" => encode(
            Box::pin(commands::sftp_stat(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "sftp_close" => {
            encode(Box::pin(commands::sftp_close(state, arg(args, "sessionId")?)).await)
        }
        "sftp_read_binary" => encode(
            Box::pin(commands::sftp_read_binary(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "maxLen")?,
            ))
            .await,
        ),
        "sftp_download_file" => encode(
            Box::pin(commands::sftp_download_file(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "localPath")?,
            ))
            .await,
        ),
        "sftp_upload" => encode(
            Box::pin(commands::sftp_upload(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "localPaths")?,
                arg(args, "remoteDir")?,
            ))
            .await,
        ),
        "sftp_write_bytes" => encode(
            Box::pin(commands::sftp_write_bytes(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "contentBase64")?,
            ))
            .await,
        ),
        "sftp_write_chunk" => encode(
            Box::pin(commands::sftp_write_chunk(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "offset")?,
                arg(args, "contentBase64")?,
            ))
            .await,
        ),
        "sftp_stage_finish" => encode(
            Box::pin(commands::sftp_stage_finish(
                state,
                arg(args, "sessionId")?,
                arg(args, "partPath")?,
                arg(args, "target")?,
            ))
            .await,
        ),
        "sftp_remove" => encode(
            Box::pin(commands::sftp_remove(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "sftp_rename" => encode(
            Box::pin(commands::sftp_rename(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "newName")?,
            ))
            .await,
        ),
        "sftp_copy" => encode(
            Box::pin(commands::sftp_copy(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "newName")?,
            ))
            .await,
        ),
        "sftp_mkdir" => encode(
            Box::pin(commands::sftp_mkdir(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "sftp_touch" => encode(
            Box::pin(commands::sftp_touch(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "sftp_read_file" => encode(
            Box::pin(commands::sftp_read_file(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "sftp_write_file" => encode(
            Box::pin(commands::sftp_write_file(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "content")?,
            ))
            .await,
        ),
        "sftp_save_editor_file" => encode(
            Box::pin(commands::sftp_save_editor_file(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "content")?,
                arg(args, "expected")?,
                arg(args, "workspaceId")?,
                arg(args, "server")?,
                arg(args, "serverId")?,
            ))
            .await,
        ),
        "editor_history_list" => {
            encode(Box::pin(commands::editor_history_list(state, arg(args, "path")?)).await)
        }
        "editor_history_read" => encode(
            Box::pin(commands::editor_history_read(
                state,
                arg(args, "path")?,
                arg(args, "id")?,
            ))
            .await,
        ),
        "ssh_connect" => encode(
            Box::pin(commands::ssh_connect(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "serverId")?,
                arg(args, "target")?,
                arg(args, "credentialId")?,
                arg(args, "password")?,
                arg(args, "cols")?,
                arg(args, "rows")?,
            ))
            .await,
        ),
        "ssh_input" => encode(
            Box::pin(commands::ssh_input(
                state,
                arg(args, "sessionId")?,
                arg(args, "data")?,
            ))
            .await,
        ),
        "ssh_shell_open" => encode(
            Box::pin(commands::ssh_shell_open(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "shellId")?,
                arg(args, "cols")?,
                arg(args, "rows")?,
            ))
            .await,
        ),
        "ssh_shell_input" => encode(
            Box::pin(commands::ssh_shell_input(
                arg(args, "shellId")?,
                arg(args, "data")?,
            ))
            .await,
        ),
        "ssh_shell_resize" => encode(
            Box::pin(commands::ssh_shell_resize(
                arg(args, "shellId")?,
                arg(args, "cols")?,
                arg(args, "rows")?,
            ))
            .await,
        ),
        "ssh_shell_close" => {
            encode(Box::pin(commands::ssh_shell_close(arg(args, "shellId")?)).await)
        }
        "ssh_shell_tail" => encode(
            Box::pin(commands::ssh_shell_tail(
                arg(args, "shellId")?,
                arg(args, "lines")?,
            ))
            .await,
        ),
        "ssh_exec" => encode(
            Box::pin(commands::ssh_exec(
                state,
                arg(args, "sessionId")?,
                arg(args, "command")?,
                arg(args, "timeoutMs")?,
            ))
            .await,
        ),
        "ssh_cd" => encode(
            Box::pin(commands::ssh_cd(
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "ssh_set_encoding" => encode(
            Box::pin(commands::ssh_set_encoding(
                state,
                arg(args, "sessionId")?,
                arg(args, "encoding")?,
            ))
            .await,
        ),
        "ssh_get_encoding" => {
            encode(Box::pin(commands::ssh_get_encoding(state, arg(args, "sessionId")?)).await)
        }
        "ssh_resize" => encode(
            Box::pin(commands::ssh_resize(
                state,
                arg(args, "sessionId")?,
                arg(args, "cols")?,
                arg(args, "rows")?,
            ))
            .await,
        ),
        "ssh_keepalive" => {
            encode(Box::pin(commands::ssh_keepalive(state, arg(args, "sessionId")?)).await)
        }
        "ssh_status" => {
            encode(Box::pin(commands::ssh_status(state, arg(args, "sessionId")?)).await)
        }
        "ssh_disconnect" => encode(
            Box::pin(commands::ssh_disconnect(
                host.clone(),
                state,
                arg(args, "sessionId")?,
            ))
            .await,
        ),
        "ssh_connect_monitor" => encode(
            Box::pin(commands::ssh_connect_monitor(
                state,
                arg(args, "sessionId")?,
                arg(args, "serverId")?,
                arg(args, "target")?,
                arg(args, "credentialId")?,
                arg(args, "password")?,
                arg(args, "privateKey")?,
                arg(args, "passphrase")?,
            ))
            .await,
        ),
        "server_test_connection" => encode(
            Box::pin(commands::server_test_connection(
                state,
                arg(args, "serverId")?,
                arg(args, "draft")?,
            ))
            .await,
        ),
        "transfer_upload" => encode(
            Box::pin(commands::transfer_upload(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "localPaths")?,
                arg(args, "remoteDir")?,
                arg(args, "conflict")?,
            ))
            .await,
        ),
        "transfer_download" => encode(
            Box::pin(commands::transfer_download(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
                arg(args, "localPath")?,
                arg(args, "conflict")?,
            ))
            .await,
        ),
        "transfer_list" => encode(Box::pin(commands::transfer_list(state)).await),
        "transfer_cancel" => {
            encode(Box::pin(commands::transfer_cancel(state, arg(args, "id")?)).await)
        }
        "transfer_retry" => encode(
            Box::pin(commands::transfer_retry(
                host.clone(),
                state,
                arg(args, "id")?,
            ))
            .await,
        ),
        "transfer_clear_finished" => {
            encode(Box::pin(commands::transfer_clear_finished(state)).await)
        }
        "trash_move" => encode(
            Box::pin(commands::trash_move(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "path")?,
            ))
            .await,
        ),
        "trash_list" => {
            encode(Box::pin(commands::trash_list(state, arg(args, "sessionId")?)).await)
        }
        "trash_restore" => encode(
            Box::pin(commands::trash_restore(
                host.clone(),
                state,
                arg(args, "sessionId")?,
                arg(args, "id")?,
            ))
            .await,
        ),
        "trash_purge" => encode(
            Box::pin(commands::trash_purge(
                state,
                arg(args, "sessionId")?,
                arg(args, "id")?,
            ))
            .await,
        ),
        "trash_empty" => {
            encode(Box::pin(commands::trash_empty(state, arg(args, "sessionId")?)).await)
        }
        _ => Err(json!(format!("Unknown method: {method}"))),
    }
}
