use super::*;

pub(super) type ConnectAttempt = (SshConnectResult, Option<russh::ChannelReadHalf>);

/// Shared by `ssh_connect` (starts an output pump) and `server_test_connection`
/// (closes immediately). Returns the channel reader so the caller can pump it.
///
/// 返回 `OpsResult`：内层若已经知道更细的阶段（auth / 主机密钥），调用方用
/// `ensure_stage("ssh")` 补默认阶段即可，不会把它盖掉。
pub(super) async fn ssh_connect_internal(
    state: &AppState,
    session_id: String,
    server_id: Option<String>,
    target: Option<String>,
    credential_id: Option<String>,
    // 临时认证：只用于这一次连接，绝不落库。
    transient: TransientAuth,
    // 表单草稿：优先于 server_id，保证"测试的就是用户刚填的"。
    draft: Option<ConnectionDraft>,
    cols: u32,
    rows: u32,
    // `pty: false` opens the session without a PTY or shell (monitoring).
    pty: bool,
    // 测试探针：不写会话表、不更新最后连接时间、不记审计。
    probe: bool,
) -> OpsResult<ConnectAttempt> {
    let (resolved_server_id, server_name, target) = {
        let conn = open_db(state)?;
        if let Some(draft) = draft {
            let resolved = build_draft_target(&conn, &draft)
                .map_err(|error| OpsError::new("config", error))?;
            let label = format!("{}@{}:{}", resolved.username, resolved.host, resolved.port);
            (String::new(), label, resolved)
        } else {
            match server_id {
                Some(id) => {
                    let server = db::get_server(&conn, &id)
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| "服务器不存在".to_string())?;
                    let resolved = build_target(
                        &conn,
                        server.host.clone(),
                        server.port,
                        server.username.clone(),
                        server.credential_id.clone().or(credential_id),
                        transient,
                        server.proxy_jump_id.clone(),
                    )?;
                    (server.id.clone(), server.name.clone(), resolved)
                }
                None => {
                    let raw = target.ok_or_else(|| "缺少连接目标".to_string())?;
                    let (username, host, port) =
                        crate::ssh::parse_ssh_target(&raw, DEFAULT_SSH_PORT)
                            .map_err(|error| error.to_string())?;
                    let resolved = build_target(
                        &conn,
                        host.clone(),
                        i64::from(port),
                        username.clone(),
                        credential_id,
                        transient,
                        None,
                    )?;
                    (String::new(), format!("{username}@{host}:{port}"), resolved)
                }
            }
        }
    };

    let host = target.host.clone();
    let port = i64::from(target.port);
    let username = target.username.clone();

    // A session row exists before the handshake so the UI can show progress and
    // a failed attempt stays traceable. 探针不写：测试不是一次正式会话。
    if !probe {
        if let Ok(conn) = state.db.open() {
            let _ = db::insert_session(
                &conn,
                &session_record(
                    &session_id,
                    &resolved_server_id,
                    &server_name,
                    &host,
                    port,
                    &username,
                    "connecting",
                    None,
                    cols,
                    rows,
                    pty,
                ),
            );
        }
    }

    let outcome = state
        .ssh
        .connect(session_id.clone(), target, cols, rows)
        .await;
    let conn = open_db(state)?;

    // The endpoint the user still has to trust. With ProxyJump this is a jump
    // host, so it is deliberately *not* just `host:port`.
    let hop = match &outcome {
        Ok((connect_outcome, _)) => connect_outcome
            .challenge_label()
            .unwrap_or_else(|| format!("{host}:{port}")),
        Err(_) => format!("{host}:{port}"),
    };

    match outcome {
        Ok((crate::ssh::ConnectOutcome::Connected { host_key }, reader)) => {
            if !probe {
                let _ = db::insert_session(
                    &conn,
                    &session_record(
                        &session_id,
                        &resolved_server_id,
                        &server_name,
                        &host,
                        port,
                        &username,
                        "connected",
                        None,
                        cols,
                        rows,
                        pty,
                    ),
                );
                if !resolved_server_id.is_empty() {
                    let _ = db::touch_server_connection(&conn, &resolved_server_id);
                }
            }
            drop(conn);
            if !probe {
                record_audit(
                    state,
                    "ssh_connect",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &format!("{host}:{port}"),
                );
            }
            Ok((
                SshConnectResult::Connected {
                    session_id,
                    host,
                    port,
                    fingerprint: host_key.fingerprint,
                    fingerprint_type: host_key.key_type,
                },
                reader,
            ))
        }
        Ok((
            crate::ssh::ConnectOutcome::HostKeyUnknown {
                host_key,
                challenge_host,
                challenge_port,
            },
            _,
        )) => {
            if !probe {
                let _ =
                    db::update_session_status(&conn, &session_id, "error", Some("主机指纹未确认"));
                record_audit(
                    state,
                    "ssh_host_key_unknown",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &hop,
                );
            }
            Ok((
                SshConnectResult::HostKeyUnknown {
                    session_id,
                    challenge_host,
                    challenge_port: i64::from(challenge_port),
                    host,
                    port,
                    fingerprint: host_key.fingerprint,
                    fingerprint_type: host_key.key_type,
                },
                None,
            ))
        }
        Ok((
            crate::ssh::ConnectOutcome::HostKeyChanged {
                host_key,
                known_fingerprint,
                challenge_host,
                challenge_port,
            },
            _,
        )) => {
            if !probe {
                let _ = db::update_session_status(
                    &conn,
                    &session_id,
                    "error",
                    Some("主机指纹发生变化"),
                );
                record_audit(
                    state,
                    "ssh_host_key_changed",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &hop,
                );
            }
            Ok((
                SshConnectResult::HostKeyChanged {
                    session_id,
                    challenge_host,
                    challenge_port: i64::from(challenge_port),
                    host,
                    port,
                    fingerprint: host_key.fingerprint,
                    fingerprint_type: host_key.key_type,
                    known_fingerprint,
                },
                None,
            ))
        }
        Err(error) => {
            let message = error.to_string();
            if !probe {
                let _ = db::update_session_status(&conn, &session_id, "error", Some(&message));
                record_audit(
                    state,
                    "ssh_connect_error",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &message,
                );
            }
            // 握手/认证失败：连接类错误原样重试有意义（网络抖动、临时拒连）。
            Err(OpsError::from_stage("ssh", error).retryable())
        }
    }
}

#[cfg(test)]
mod draft_tests {
    use super::super::*;

    fn auth(
        password: Option<&str>,
        private_key: Option<&str>,
        passphrase: Option<&str>,
    ) -> TransientAuth {
        TransientAuth {
            password: password.map(str::to_string),
            private_key: private_key.map(str::to_string),
            passphrase: passphrase.map(str::to_string),
        }
    }

    #[test]
    fn temp_password_is_used_without_saved_credential() {
        let conn = crate::commands::test_support::db();
        let secrets = resolve_secrets(&conn, None, auth(Some("p@ss word"), None, None)).unwrap();
        assert_eq!(secrets.credential_type, "password");
        assert_eq!(secrets.secret, "p@ss word");
        assert!(secrets.passphrase.is_none());
    }

    #[test]
    fn temp_private_key_keeps_its_passphrase() {
        let conn = crate::commands::test_support::db();
        let secrets = resolve_secrets(
            &conn,
            None,
            auth(None, Some("-----BEGIN KEY-----"), Some("key pass")),
        )
        .unwrap();
        assert_eq!(secrets.credential_type, "private_key");
        assert_eq!(secrets.secret, "-----BEGIN KEY-----");
        assert_eq!(secrets.passphrase.as_deref(), Some("key pass"));
    }

    #[test]
    fn password_and_key_together_is_rejected_without_echoing_secrets() {
        let conn = crate::commands::test_support::db();
        let error = resolve_secrets(
            &conn,
            None,
            auth(Some("secret-password"), Some("secret-key"), None),
        )
        .unwrap_err();
        assert!(!error.contains("secret-password"));
        assert!(!error.contains("secret-key"));
    }

    #[test]
    fn missing_auth_names_the_fix_instead_of_guessing() {
        let conn = crate::commands::test_support::db();
        let error = resolve_secrets(&conn, None, TransientAuth::default()).unwrap_err();
        assert!(error.contains("凭据"));
        assert!(error.contains("临时认证"));
    }

    #[test]
    fn empty_transient_values_mean_not_provided() {
        let conn = crate::commands::test_support::db();
        // 空串不能被当成"空密码"拿去认证。
        let error = resolve_secrets(&conn, None, auth(Some(""), Some(""), Some(""))).unwrap_err();
        assert!(error.contains("凭据"));
    }

    #[test]
    fn draft_target_uses_the_values_typed_in_the_form() {
        let conn = crate::commands::test_support::db();
        let draft = ConnectionDraft {
            host: " 10.0.0.9 ".to_string(),
            port: 2222,
            username: " deploy ".to_string(),
            credential_id: None,
            password: Some("pw".to_string()),
            private_key: None,
            passphrase: None,
            proxy_jump_id: None,
        };
        let target = build_draft_target(&conn, &draft).unwrap();
        assert_eq!(target.host, "10.0.0.9");
        assert_eq!(target.port, 2222);
        assert_eq!(target.username, "deploy");
        assert!(target.proxy_jump.is_none());
        assert!(target.known_fingerprint.is_none());
    }

    #[test]
    fn draft_rejects_invalid_endpoints_before_touching_the_network() {
        let conn = crate::commands::test_support::db();
        for (host, port, username) in [
            ("", 22, "root"),
            ("h", 0, "root"),
            ("h", 65536, "root"),
            ("h", 22, "  "),
        ] {
            let draft = ConnectionDraft {
                host: host.to_string(),
                port,
                username: username.to_string(),
                credential_id: None,
                password: Some("pw".to_string()),
                private_key: None,
                passphrase: None,
                proxy_jump_id: None,
            };
            assert!(
                build_draft_target(&conn, &draft).is_err(),
                "{host}:{port} {username}"
            );
        }
    }

    #[test]
    fn draft_with_unknown_jump_host_is_rejected() {
        let conn = crate::commands::test_support::db();
        let draft = ConnectionDraft {
            host: "10.0.0.9".to_string(),
            port: 22,
            username: "root".to_string(),
            credential_id: None,
            password: Some("pw".to_string()),
            private_key: None,
            passphrase: None,
            proxy_jump_id: Some("missing-jump".to_string()),
        };
        assert!(build_draft_target(&conn, &draft)
            .unwrap_err()
            .contains("跳板机"));
    }

    #[test]
    fn debug_output_never_contains_the_secret() {
        let draft = ConnectionDraft {
            host: "h".to_string(),
            port: 22,
            username: "root".to_string(),
            credential_id: None,
            password: Some("super-secret-pw".to_string()),
            private_key: Some("super-secret-key".to_string()),
            passphrase: Some("super-secret-pass".to_string()),
            proxy_jump_id: None,
        };
        let rendered = format!("{draft:?}");
        assert!(!rendered.contains("super-secret"));
        assert!(rendered.contains("redacted"));
    }
}
