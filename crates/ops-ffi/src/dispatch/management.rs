use super::*;
pub(super) async fn run(
    method: &str,
    args: &Value,
    state: &AppState,
    host: &Host,
    request: u64,
) -> Reply {
    match method {
        "backup_export" => encode(
            Box::pin(commands::backup_export(
                state,
                arg(args, "path")?,
                arg(args, "settings")?,
            ))
            .await,
        ),
        "backup_preview" => {
            encode(Box::pin(commands::backup_preview(state, arg(args, "path")?)).await)
        }
        "backup_import" => encode(
            Box::pin(commands::backup_import(
                state,
                arg(args, "path")?,
                arg(args, "overwrite")?,
            ))
            .await,
        ),
        "security_database_targets" => encode(commands::security_database_targets(state)),
        "security_database_watch" => encode(
            Box::pin(commands::security_database_watch(
                state,
                arg(args, "input")?,
                arg(args, "once")?,
                bridge::channel(host, "security-attempt", request),
            ))
            .await,
        ),
        "security_mail" => encode(
            Box::pin(commands::security_mail(
                state,
                arg(args, "action")?,
                arg(args, "settings")?,
                arg(args, "password")?,
            ))
            .await,
        ),
        "security_mail_preview" => encode(commands::security_mail_preview(
            state,
            arg(args, "incidentId")?,
        )),
        "security_export_node" => encode(commands::security_export_node(arg(args, "input")?)),
        "security_probe" => encode(
            Box::pin(commands::security_probe(
                state,
                arg(args, "serverId")?,
                arg(args, "site")?,
                arg(args, "logsOnly")?,
            ))
            .await,
        ),
        "security_log_access" => encode(
            Box::pin(commands::security_log_access(
                state,
                arg(args, "serverId")?,
                arg(args, "source")?,
                arg(args, "path")?,
                arg(args, "approval")?,
            ))
            .await,
        ),
        "security_apply" => {
            encode(Box::pin(commands::security_apply(state, arg(args, "approval")?)).await)
        }
        "security_watch" => encode(
            Box::pin(commands::security_watch(
                state,
                arg(args, "input")?,
                arg(args, "once")?,
            ))
            .await,
        ),
        "security_action" => encode(commands::security_action(
            state,
            arg(args, "id")?,
            arg(args, "action")?,
            arg(args, "revision")?,
        )),
        "security_snapshot" => encode(commands::security_snapshot(state)),
        "notification_channels" => encode(commands::notification_channels(state)),
        "notification_create" => encode(commands::notification_create(state, arg(args, "input")?)),
        "notification_action" => encode(
            Box::pin(commands::notification_action(
                state,
                arg(args, "id")?,
                arg(args, "action")?,
            ))
            .await,
        ),
        "open_external_url" => encode(commands::open_external_url(
            host.clone(),
            arg(args, "url")?,
            arg(args, "browser")?,
        )),
        "reveal_in_folder" => encode(commands::reveal_in_folder(host.clone(), arg(args, "path")?)),
        "reveal_attachment_data" => encode(commands::reveal_attachment_data(
            host.clone(),
            arg(args, "name")?,
            arg(args, "dataUrl")?,
        )),
        _ => Err(json!(format!("Unknown method: {method}"))),
    }
}
