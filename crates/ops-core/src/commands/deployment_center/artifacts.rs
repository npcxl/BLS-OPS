use super::*;

// ===========================================================================
// P5.1 制品导入与多服务识别
// ===========================================================================
//
// 边界与 P5.0 完全一致：**只读写自己的 SQLite 与本地文件**。
// 唯一的远程动作是"读取服务器已有目录的清单"与"上传制品"，两者都走既有的
// SFTP 设施，且都不执行任何上传内容（见 `deployment::artifact` 的模块文档）。

/// 导入任务进度事件名。前端按 task id 订阅。
pub fn artifact_import_event(task_id: &str) -> String {
    format!("deployment-artifact-import-{task_id}")
}

/// 发起一次导入。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ArtifactImportStartRequest {
    pub application_id: String,
    /// 目标服务（可空 = 由识别结果决定，多服务时通常为空）。
    pub service_unit_id: Option<String>,
    pub source: ImportSource,
    /// 服务器目录来源必填：已连接的 SSH 会话 id。
    pub session_id: Option<String>,
}

pub(super) fn persist_task(db: &db::AppDb, task: &ArtifactImportTask) {
    if let Ok(conn) = db.open() {
        let _ = db::upsert_import_task(&conn, task);
    }
}

pub async fn deployment_artifact_import_start(
    app: crate::host::Host,
    state: &AppState,
    request: ArtifactImportStartRequest,
) -> OpsResult<ArtifactImportTask> {
    {
        // 连接不能跨 await 持有（rusqlite 的 Connection 不是 Send）。
        let conn = open_db(&state)?;
        require_application(&conn, &request.application_id)?;
        if let Some(unit_id) = request.service_unit_id.as_deref() {
            if !unit_id.trim().is_empty() {
                db::get_service_unit(&conn, unit_id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| OpsError::from("所选服务不存在"))?;
            }
        }
    }
    if let ImportSource::DockerImageRef { reference } = &request.source {
        crate::safe::validate_image(reference.trim()).map_err(|error| error.to_string())?;
    }

    // 来源准备：远程目录的清单必须先用 SFTP 读（异步），然后再进同步流水线。
    let prepared = match &request.source {
        ImportSource::RemoteDirectory { path, .. } => {
            let session_id = request
                .session_id
                .clone()
                .filter(|id| !id.trim().is_empty())
                .ok_or_else(|| OpsError::from("读取服务器目录需要已连接的 SSH 会话"))?;
            if !state.ssh.is_connected(&session_id).await {
                return Err(OpsError::from("SSH 会话不存在或已断开，请先连接服务器"));
            }
            let entries = remote::list_remote_tree(
                &state.ssh,
                &session_id,
                path,
                crate::deployment::artifact::limits::MAX_ENTRIES,
                crate::deployment::artifact::limits::MAX_DEPTH,
            )
            .await?;
            tasks::prepare_remote(entries)
        }
        other => tasks::prepare_local(other)?,
    };

    let mut task = ArtifactImportTask::new(
        uuid::Uuid::new_v4().to_string(),
        request.source.clone(),
        Some(request.application_id.clone()),
        tasks::now_ms(),
    );
    task.service_unit_id = request
        .service_unit_id
        .clone()
        .filter(|id| !id.trim().is_empty());
    task.status = ImportStatus::Running;

    let cancel = state.artifact_imports.insert(task.clone());
    let registry = state.artifact_imports.clone();
    let db = state.db.clone();
    let task_id = task.id.clone();
    let event = artifact_import_event(&task_id);
    let listener: tasks::TaskListener = {
        let app = app.clone();
        Arc::new(move |task: &ArtifactImportTask| {
            let _ = app.emit(&event, task);
            // 只在终态落库：中间进度没有持久化价值。
            if task.status != ImportStatus::Running {
                persist_task(&db, task);
            }
        })
    };
    let running = task.clone();
    tokio::task::spawn_blocking(move || {
        tasks::run(running, prepared, registry, cancel, Some(listener));
    });
    Ok(task)
}

pub async fn deployment_artifact_import_status(
    state: &AppState,
    task_id: String,
) -> OpsResult<Option<ArtifactImportTask>> {
    if let Some(task) = state.artifact_imports.snapshot(&task_id) {
        return Ok(Some(task));
    }
    let conn = open_db(&state)?;
    db::get_import_task(&conn, &task_id).map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_artifact_import_list(
    state: &AppState,
    application_id: Option<String>,
) -> OpsResult<Vec<ArtifactImportTask>> {
    // 内存里的任务比库里新（正在跑的还没落库），合并时以内存为准。
    let mut merged = match application_id.as_deref() {
        Some(application) => state.artifact_imports.list_for_application(application),
        None => Vec::new(),
    };
    let known: HashSet<String> = merged.iter().map(|task| task.id.clone()).collect();
    {
        let conn = open_db(&state)?;
        let stored = db::list_import_tasks(&conn, application_id.as_deref(), 100)
            .map_err(|error| error.to_string())?;
        for task in stored {
            if !known.contains(&task.id) {
                merged.push(task);
            }
        }
    }
    merged.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    Ok(merged)
}

pub async fn deployment_artifact_import_cancel(
    state: &AppState,
    task_id: String,
) -> OpsResult<bool> {
    Ok(state.artifact_imports.cancel(&task_id))
}

pub async fn deployment_artifact_import_retry(
    app: crate::host::Host,
    state: &AppState,
    task_id: String,
) -> OpsResult<ArtifactImportTask> {
    let previous = state
        .artifact_imports
        .snapshot(&task_id)
        .ok_or_else(|| OpsError::from("导入任务不存在（应用可能已重启）"))?;
    if matches!(previous.source, ImportSource::RemoteDirectory { .. }) {
        return Err(OpsError::from(
            "服务器目录来源需要重新发起导入（重试需要已连接的 SSH 会话）",
        ));
    }
    // 先准备来源，再改状态 —— 准备失败时任务不该被留在"运行中"。
    let prepared = tasks::prepare_local(&previous.source)?;
    let (task, cancel) = state.artifact_imports.prepare_retry(&task_id)?;

    let registry = state.artifact_imports.clone();
    let db = state.db.clone();
    let event = artifact_import_event(&task_id);
    let listener: tasks::TaskListener = {
        let app = app.clone();
        Arc::new(move |task: &ArtifactImportTask| {
            let _ = app.emit(&event, task);
            if task.status != ImportStatus::Running {
                persist_task(&db, task);
            }
        })
    };
    let running = task.clone();
    tokio::task::spawn_blocking(move || {
        tasks::run(running, prepared, registry, cancel, Some(listener));
    });
    Ok(task)
}

/// 把候选里的**相对**路径补成绝对路径（`deploy_root` 来自环境）。
pub(super) fn absolute_under(root: &str, relative: &str) -> String {
    let root = root.trim_end_matches('/');
    let relative = relative.trim().trim_start_matches('/');
    if relative.is_empty() {
        root.to_string()
    } else {
        format!("{root}/{relative}")
    }
}

/// 识别阶段产出的运行方式里，路径是相对占位（`/dist`）。
/// 确认时按环境的部署根目录补全；`node` / `python3` 这类"命令名"保持原样。
pub(super) fn absolute_runtime(
    runtime: ServiceRuntime,
    deploy_root: &str,
    sub_path: &str,
) -> ServiceRuntime {
    match runtime {
        ServiceRuntime::StaticNginx { site_name, .. } => ServiceRuntime::StaticNginx {
            site_name,
            root: absolute_under(deploy_root, sub_path),
        },
        ServiceRuntime::NativeProcess { entry, args } => {
            let entry = if entry.starts_with('/') {
                absolute_under(deploy_root, &entry)
            } else {
                entry
            };
            ServiceRuntime::NativeProcess { entry, args }
        }
        ServiceRuntime::DockerCompose {
            compose_path,
            project_name,
            service,
        } => ServiceRuntime::DockerCompose {
            compose_path: absolute_under(deploy_root, &compose_path),
            project_name,
            service,
        },
        other => other,
    }
}

pub(super) fn artifact_source_ref(source: &ImportSource) -> String {
    // 规则只有一处：`ImportSource::source_ref()`。这里只负责转成 owned 值，
    // 因为同一个值会被写入多条制品记录。
    source.source_ref().to_string()
}

pub(super) fn artifact_file_name(source: &ImportSource) -> Option<String> {
    match source {
        ImportSource::LocalArchive { path } | ImportSource::LocalFile { path, .. } => {
            Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
        }
        _ => None,
    }
}

/// 确认导入：把识别结果落成**一个应用下的多个服务 + 各自独立的制品**。
pub async fn deployment_artifact_import_confirm(
    state: &AppState,
    confirmation: ArtifactImportConfirmation,
) -> OpsResult<ArtifactConfirmOutcome> {
    let task = match state.artifact_imports.snapshot(&confirmation.task_id) {
        Some(task) => task,
        None => {
            let conn = open_db(&state)?;
            db::get_import_task(&conn, &confirmation.task_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| OpsError::from("导入任务不存在（应用可能已重启，请重新导入）"))?
        }
    };
    if task.application_id.as_deref() != Some(confirmation.application_id.as_str()) {
        return Err(OpsError::from("导入任务与目标应用不一致"));
    }
    if !task.is_confirmable() {
        return Err(OpsError::from("本次导入存在阻断项或尚未分析完成，不能确认"));
    }
    let inspection = task
        .inspection
        .clone()
        .ok_or_else(|| OpsError::from("识别结果还没生成，请等待分析完成"))?;
    let fingerprint = task
        .fingerprint
        .clone()
        .ok_or_else(|| OpsError::from("制品指纹还没算出来，请等待分析完成"))?;

    // 复核内容指纹：确认之前用户可能又改了本地文件，那样分析就失效了。
    if let Some(fresh) = tasks::revalidate(&task)? {
        if fingerprint.differs_from(&fresh) {
            return Err(OpsError::from(
                "制品内容已变化，识别结果已失效，请重新发起导入",
            ));
        }
    }

    let mut conn = open_db(&state)?;
    let environment = require_environment(&conn, &confirmation.environment_id)?;
    if environment.application_id != confirmation.application_id {
        return Err(OpsError::from("环境不属于该应用"));
    }
    let deploy_root = environment.deploy_root.clone();

    let selected: Vec<ServiceCandidate> = inspection
        .services
        .iter()
        .filter(|candidate| {
            confirmation
                .selected_service_ids
                .iter()
                .any(|id| id == &candidate.id)
        })
        .cloned()
        .collect();
    if !confirmation.selected_service_ids.is_empty()
        && selected.len() != confirmation.selected_service_ids.len()
    {
        return Err(OpsError::from(
            "有选中的服务候选在识别结果里找不到（请重新分析）",
        ));
    }

    let version_label = confirmation
        .version_label
        .clone()
        .filter(|label| !label.trim().is_empty())
        .unwrap_or_else(|| fingerprint.sha256.chars().take(12).collect::<String>());
    let source_kind = tasks::source_kind_of(&task.source);
    let base_source_ref = artifact_source_ref(&task.source);
    let file_name = artifact_file_name(&task.source);
    let now = db::AppDb::now();

    let transaction = conn.transaction().map_err(|error| error.to_string())?;
    let mut artifacts: Vec<ArtifactRecord> = Vec::new();
    let mut services: Vec<ServiceUnit> = Vec::new();

    let mut build_artifact =
        |unit_id: Option<String>, kind: ArtifactKind, sub_path: &str| -> ArtifactRecord {
            let mut notes = task.display_name.clone();
            if !sub_path.trim().is_empty() {
                notes = format!("{notes} · sub-path: {sub_path}");
            }
            ArtifactRecord {
                id: uuid::Uuid::new_v4().to_string(),
                application_id: confirmation.application_id.clone(),
                service_unit_id: unit_id,
                kind,
                source_kind,
                source_ref: base_source_ref.clone(),
                file_name: file_name.clone(),
                size_bytes: Some(fingerprint.size_bytes.min(i64::MAX as u64) as i64),
                sha256: Some(fingerprint.sha256.clone()),
                docker_digest: None,
                version_label: Some(version_label.clone()),
                built_at: fingerprint.newest_mtime_ms,
                checksum_verified: false,
                status: ArtifactStatus::Ready,
                notes,
                created_at: now,
                updated_at: now,
            }
        };

    if selected.is_empty() {
        // 只登记制品、不建服务。
        let artifact = build_artifact(None, inspection.artifact_kind, "");
        validate::validate_artifact(&artifact).map_err(|error| error.to_string())?;
        db::upsert_artifact(&transaction, &artifact).map_err(|error| error.to_string())?;
        artifacts.push(artifact);
    } else {
        for candidate in &selected {
            let unit_id = uuid::Uuid::new_v4().to_string();
            let mut artifact = build_artifact(
                Some(unit_id.clone()),
                candidate.artifact_kind,
                &candidate.source_path,
            );
            validate::validate_artifact(&artifact).map_err(|error| error.to_string())?;

            let unit = ServiceUnit {
                id: unit_id,
                application_id: confirmation.application_id.clone(),
                environment_id: confirmation.environment_id.clone(),
                name: candidate.name.clone(),
                role: candidate.role,
                service_kind: candidate.service_kind,
                runtime: absolute_runtime(
                    candidate.runtime.clone(),
                    &deploy_root,
                    &candidate.source_path,
                ),
                deploy_path: Some(absolute_under(&deploy_root, &candidate.source_path)),
                confirmed_project_id: None,
                confirmed_project_path: None,
                artifact_id: Some(artifact.id.clone()),
                status: "configured".to_string(),
                notes: format!(
                    "Imported from {} (confidence {})",
                    task.display_name, candidate.confidence
                ),
                created_at: now,
                updated_at: now,
            };
            validate::validate_service_unit(&unit, Some(&deploy_root))
                .map_err(|error| error.to_string())?;

            db::upsert_artifact(&transaction, &artifact).map_err(|error| error.to_string())?;
            db::upsert_service_unit(&transaction, &unit).map_err(|error| error.to_string())?;
            artifacts.push(artifact);
            services.push(unit);
        }
    }
    transaction.commit().map_err(|error| error.to_string())?;

    if let Some(first) = artifacts.first() {
        let conn = open_db(&state)?;
        db::mark_import_task_confirmed(&conn, &confirmation.task_id, &first.id, now)
            .map_err(|error| error.to_string())?;
    }
    // 内存里的任务同步标记成已完成，避免用户再次确认时重复建服务。
    state
        .artifact_imports
        .update(&confirmation.task_id, |task| {
            task.stage = ImportStage::Done;
            task.artifact_id = artifacts.first().map(|artifact| artifact.id.clone());
            task.updated_at = now;
        });

    let server_id = environment.server_id.clone();
    record_audit(
        &state,
        "deployment_artifact_import_confirm",
        Some(&server_id),
        None,
        &format!(
            "{{\"task\":\"{}\",\"artifacts\":{},\"services\":{}}}",
            confirmation.task_id,
            artifacts.len(),
            services.len()
        ),
    );
    Ok(ArtifactConfirmOutcome {
        artifacts,
        services,
    })
}

/// 删除一条导入任务记录（不删制品）。
pub async fn deployment_artifact_import_delete(state: &AppState, task_id: String) -> OpsResult<()> {
    {
        let conn = open_db(&state)?;
        db::delete_import_task(&conn, &task_id).map_err(|error| error.to_string())?;
    }
    state.artifact_imports.remove(&task_id);
    Ok(())
}

/// 上传一个制品到服务器：`.part` → 流式 → 哈希校验 → 原子改名。
///
/// 上传成功后制品就"在服务器上"了 —— `source_kind` 改成
/// `server_existing_dir`、`source_ref` 指向落地路径，后续阶段的编译器就能
/// 直接引用它，不需要再记一个平行字段。
pub async fn deployment_artifact_upload(
    state: &AppState,
    artifact_id: String,
    session_id: String,
    remote_dir: String,
) -> OpsResult<ArtifactRecord> {
    let mut artifact = {
        let conn = open_db(&state)?;
        db::get_artifact(&conn, &artifact_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| OpsError::from("制品不存在"))?
    };
    if !state.ssh.is_connected(&session_id).await {
        return Err(OpsError::from("SSH 会话不存在或已断开，请先连接服务器"));
    }
    if artifact.kind == ArtifactKind::DockerImage {
        return Err(OpsError::from("镜像制品不需要上传：服务器会从仓库拉取"));
    }
    let local = Path::new(&artifact.source_ref);
    if !local.exists() {
        return Err(OpsError::from("制品来源在本机已不存在，请重新导入"));
    }

    let progress = |_done: u64, _total: u64| {};
    let now = db::AppDb::now();

    if local.is_file() {
        let file_name = artifact
            .file_name
            .clone()
            .or_else(|| {
                local
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_string)
            })
            .ok_or_else(|| OpsError::from("无法确定上传文件名"))?;
        let outcome = remote::upload_artifact(
            &state.ssh,
            &session_id,
            local,
            &remote_dir,
            &file_name,
            artifact.sha256.as_deref(),
            &progress,
        )
        .await?;
        artifact.source_ref = outcome.remote_path;
        artifact.source_kind = ArtifactSourceKind::ServerExistingDir;
        artifact.size_bytes = Some(outcome.size_bytes.min(i64::MAX as u64) as i64);
        artifact.checksum_verified = true;
        artifact.notes = format!("{} · uploaded to {}", artifact.notes, artifact.source_ref);
    } else {
        // 目录：走既有的递归上传。逐个文件没有事务语义，因此**不谎称已校验**。
        let uploaded = state
            .ssh
            .sftp_upload(
                &session_id,
                &[artifact.source_ref.clone()],
                &remote_dir,
                &|_| {},
            )
            .await
            .map_err(|error| error.to_string())?;
        let name = local
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("artifact");
        artifact.source_ref = format!("{}/{}", remote_dir.trim_end_matches('/'), name);
        artifact.source_kind = ArtifactSourceKind::ServerExistingDir;
        artifact.checksum_verified = false;
        artifact.notes = format!(
            "{} · uploaded {} file(s); per-file checksums are not verified for folders",
            artifact.notes,
            uploaded.len()
        );
    }
    artifact.status = ArtifactStatus::Uploaded;
    artifact.updated_at = now;
    validate::validate_artifact(&artifact).map_err(|error| error.to_string())?;

    {
        let conn = open_db(&state)?;
        db::upsert_artifact(&conn, &artifact).map_err(|error| error.to_string())?;
    }
    record_audit(
        &state,
        "deployment_artifact_upload",
        None,
        None,
        &format!(
            "{{\"artifact\":\"{}\",\"verified\":{}}}",
            artifact.id, artifact.checksum_verified
        ),
    );
    Ok(artifact)
}
