use super::*;

pub fn upsert_config_definition(conn: &Connection, config: &ConfigDefinition) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO config_definitions (
            id, application_id, service_unit_id, key, data_type, required, secret, scope,
            source_kind, source_ref, default_value, description, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            service_unit_id=excluded.service_unit_id,
            key=excluded.key,
            data_type=excluded.data_type,
            required=excluded.required,
            secret=excluded.secret,
            scope=excluded.scope,
            source_kind=excluded.source_kind,
            source_ref=excluded.source_ref,
            default_value=excluded.default_value,
            description=excluded.description,
            updated_at=excluded.updated_at
        "#,
        params![
            &config.id,
            &config.application_id,
            config.service_unit_id.as_deref(),
            &config.key,
            enum_to_text(&config.data_type)?,
            config.required,
            config.secret,
            enum_to_text(&config.scope)?,
            enum_to_text(&config.source_kind)?,
            config.source_ref.as_deref(),
            config.default_value.as_deref(),
            &config.description,
            config.created_at,
            config.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_config_definition(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM config_definitions WHERE id = ?1", [id])?;
    Ok(())
}

// -- 密钥引用 ---------------------------------------------------------------

pub fn list_secret_refs(conn: &Connection, application_id: Option<&str>) -> Result<Vec<SecretRef>> {
    let mut statement = match application_id {
        Some(_) => {
            conn.prepare("SELECT * FROM secret_refs WHERE application_id = ?1 ORDER BY name ASC")?
        }
        None => conn.prepare("SELECT * FROM secret_refs ORDER BY name ASC")?,
    };
    let rows = match application_id {
        Some(application) => statement.query_map([application], secret_ref_from_row)?,
        None => statement.query_map([], secret_ref_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get_secret_ref(conn: &Connection, id: &str) -> Result<Option<SecretRef>> {
    let mut statement = conn.prepare("SELECT * FROM secret_refs WHERE id = ?1")?;
    let mut rows = statement.query_map([id], secret_ref_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub(super) fn secret_ref_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SecretRef> {
    Ok(SecretRef {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        name: row.get("name")?,
        store_kind: enum_from_text(&row.get::<_, String>("store_kind")?)?,
        keyring_service: row.get("keyring_service")?,
        keyring_account: row.get("keyring_account")?,
        runtime_path: row.get("runtime_path")?,
        description: row.get("description")?,
        last_used_at: row.get("last_used_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_secret_ref(conn: &Connection, reference: &SecretRef) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO secret_refs (
            id, application_id, name, store_kind, keyring_service, keyring_account,
            runtime_path, description, last_used_at, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            name=excluded.name,
            store_kind=excluded.store_kind,
            keyring_service=excluded.keyring_service,
            keyring_account=excluded.keyring_account,
            runtime_path=excluded.runtime_path,
            description=excluded.description,
            last_used_at=excluded.last_used_at,
            updated_at=excluded.updated_at
        "#,
        params![
            &reference.id,
            reference.application_id.as_deref(),
            &reference.name,
            enum_to_text(&reference.store_kind)?,
            reference.keyring_service.as_deref(),
            reference.keyring_account.as_deref(),
            reference.runtime_path.as_deref(),
            &reference.description,
            reference.last_used_at,
            reference.created_at,
            reference.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_secret_ref(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM secret_refs WHERE id = ?1", [id])?;
    Ok(())
}

// -- 制品 -------------------------------------------------------------------

pub fn list_artifacts(
    conn: &Connection,
    application_id: Option<&str>,
    service_unit_id: Option<&str>,
) -> Result<Vec<ArtifactRecord>> {
    let mut statement = match (application_id, service_unit_id) {
        (Some(_), Some(_)) => conn.prepare(
            "SELECT * FROM artifact_records WHERE application_id = ?1 AND service_unit_id = ?2
             ORDER BY created_at DESC",
        )?,
        (Some(_), None) => conn.prepare(
            "SELECT * FROM artifact_records WHERE application_id = ?1 ORDER BY created_at DESC",
        )?,
        (None, Some(_)) => conn.prepare(
            "SELECT * FROM artifact_records WHERE service_unit_id = ?1 ORDER BY created_at DESC",
        )?,
        (None, None) => conn.prepare("SELECT * FROM artifact_records ORDER BY created_at DESC")?,
    };
    let rows = match (application_id, service_unit_id) {
        (Some(application), Some(service)) => {
            statement.query_map(params![application, service], artifact_from_row)?
        }
        (Some(application), None) => statement.query_map([application], artifact_from_row)?,
        (None, Some(service)) => statement.query_map([service], artifact_from_row)?,
        (None, None) => statement.query_map([], artifact_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get_artifact(conn: &Connection, id: &str) -> Result<Option<ArtifactRecord>> {
    let mut statement = conn.prepare("SELECT * FROM artifact_records WHERE id = ?1")?;
    let mut rows = statement.query_map([id], artifact_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub(super) fn artifact_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ArtifactRecord> {
    Ok(ArtifactRecord {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        service_unit_id: row.get("service_unit_id")?,
        kind: enum_from_text(&row.get::<_, String>("kind")?)?,
        source_kind: enum_from_text(&row.get::<_, String>("source_kind")?)?,
        source_ref: row.get("source_ref")?,
        file_name: row.get("file_name")?,
        size_bytes: row.get("size_bytes")?,
        sha256: row.get("sha256")?,
        docker_digest: row.get("docker_digest")?,
        version_label: row.get("version_label")?,
        built_at: row.get("built_at")?,
        checksum_verified: row.get("checksum_verified")?,
        status: enum_from_text(&row.get::<_, String>("status")?)?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_artifact(conn: &Connection, artifact: &ArtifactRecord) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO artifact_records (
            id, application_id, service_unit_id, kind, source_kind, source_ref, file_name,
            size_bytes, sha256, docker_digest, version_label, built_at, checksum_verified,
            status, notes, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            service_unit_id=excluded.service_unit_id,
            kind=excluded.kind,
            source_kind=excluded.source_kind,
            source_ref=excluded.source_ref,
            file_name=excluded.file_name,
            size_bytes=excluded.size_bytes,
            sha256=excluded.sha256,
            docker_digest=excluded.docker_digest,
            version_label=excluded.version_label,
            built_at=excluded.built_at,
            checksum_verified=excluded.checksum_verified,
            status=excluded.status,
            notes=excluded.notes,
            updated_at=excluded.updated_at
        "#,
        params![
            &artifact.id,
            &artifact.application_id,
            artifact.service_unit_id.as_deref(),
            enum_to_text(&artifact.kind)?,
            enum_to_text(&artifact.source_kind)?,
            &artifact.source_ref,
            artifact.file_name.as_deref(),
            artifact.size_bytes,
            artifact.sha256.as_deref(),
            artifact.docker_digest.as_deref(),
            artifact.version_label.as_deref(),
            artifact.built_at,
            artifact.checksum_verified,
            enum_to_text(&artifact.status)?,
            &artifact.notes,
            artifact.created_at,
            artifact.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_artifact(conn: &Connection, id: &str) -> Result<()> {
    conn.execute(
        "UPDATE service_units SET artifact_id = NULL WHERE artifact_id = ?1",
        [id],
    )?;
    conn.execute("DELETE FROM artifact_records WHERE id = ?1", [id])?;
    Ok(())
}

// -- 方案（图） -------------------------------------------------------------

pub fn list_plans(
    conn: &Connection,
    application_id: Option<&str>,
    environment_id: Option<&str>,
) -> Result<Vec<DeploymentPlan>> {
    let mut statement = match (application_id, environment_id) {
        (Some(_), Some(_)) => conn.prepare(
            "SELECT * FROM deployment_plans WHERE application_id = ?1 AND environment_id = ?2
             ORDER BY created_at DESC",
        )?,
        (Some(_), None) => conn.prepare(
            "SELECT * FROM deployment_plans WHERE application_id = ?1 ORDER BY created_at DESC",
        )?,
        (None, Some(_)) => conn.prepare(
            "SELECT * FROM deployment_plans WHERE environment_id = ?1 ORDER BY created_at DESC",
        )?,
        (None, None) => conn.prepare("SELECT * FROM deployment_plans ORDER BY created_at DESC")?,
    };
    let rows = match (application_id, environment_id) {
        (Some(application), Some(environment)) => {
            statement.query_map(params![application, environment], plan_from_row)?
        }
        (Some(application), None) => statement.query_map([application], plan_from_row)?,
        (None, Some(environment)) => statement.query_map([environment], plan_from_row)?,
        (None, None) => statement.query_map([], plan_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn plan_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeploymentPlan> {
    Ok(DeploymentPlan {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        environment_id: row.get("environment_id")?,
        name: row.get("name")?,
        version: row.get("version")?,
        status: enum_from_text(&row.get::<_, String>("status")?)?,
        proposal_source: enum_from_text(&row.get::<_, String>("proposal_source")?)?,
        risk_level: enum_from_text(&row.get::<_, String>("risk_level")?)?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn get_plan(conn: &Connection, id: &str) -> Result<Option<DeploymentPlan>> {
    let mut statement = conn.prepare("SELECT * FROM deployment_plans WHERE id = ?1")?;
    let mut rows = statement.query_map([id], plan_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub(super) fn plan_node_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PlanNode> {
    Ok(PlanNode {
        id: row.get("id")?,
        plan_id: row.get("plan_id")?,
        node_key: row.get("node_key")?,
        title: row.get("title")?,
        action: enum_from_text(&row.get::<_, String>("action")?)?,
        service_unit_id: row.get("service_unit_id")?,
        risk_level: enum_from_text(&row.get::<_, String>("risk_level")?)?,
        approval_required: row.get("approval_required")?,
        skippable: row.get("skippable")?,
        params_json: row.get("params_json")?,
        position: row.get("position")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub(super) fn plan_edge_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PlanEdge> {
    Ok(PlanEdge {
        id: row.get("id")?,
        plan_id: row.get("plan_id")?,
        from_node_id: row.get("from_node_id")?,
        to_node_id: row.get("to_node_id")?,
        condition: enum_from_text(&row.get::<_, String>("condition")?)?,
        created_at: row.get("created_at")?,
    })
}

pub fn list_plan_nodes(conn: &Connection, plan_id: &str) -> Result<Vec<PlanNode>> {
    let mut statement = conn.prepare(
        "SELECT * FROM plan_nodes WHERE plan_id = ?1 ORDER BY position ASC, node_key ASC",
    )?;
    let rows = statement.query_map([plan_id], plan_node_from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn list_plan_edges(conn: &Connection, plan_id: &str) -> Result<Vec<PlanEdge>> {
    let mut statement =
        conn.prepare("SELECT * FROM plan_edges WHERE plan_id = ?1 ORDER BY created_at ASC")?;
    let rows = statement.query_map([plan_id], plan_edge_from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// 读一个方案连同它的图。
pub fn get_plan_graph(conn: &Connection, id: &str) -> Result<Option<DeploymentPlanGraph>> {
    let Some(plan) = get_plan(conn, id)? else {
        return Ok(None);
    };
    Ok(Some(DeploymentPlanGraph {
        nodes: list_plan_nodes(conn, id)?,
        edges: list_plan_edges(conn, id)?,
        plan,
    }))
}

/// 整体保存一个方案图（事务）。
///
/// 节点与边是**整体替换**：先删边再删节点（外键顺序），然后按传入的顺序写入。
/// 调用方必须先跑 `validate::validate_plan_graph`。
pub fn upsert_plan_graph(conn: &Connection, graph: &DeploymentPlanGraph) -> Result<()> {
    let transaction = conn.unchecked_transaction()?;
    let plan = &graph.plan;
    transaction.execute(
        r#"
        INSERT INTO deployment_plans (
            id, application_id, environment_id, name, version, status, proposal_source,
            risk_level, notes, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            environment_id=excluded.environment_id,
            name=excluded.name,
            version=excluded.version,
            status=excluded.status,
            proposal_source=excluded.proposal_source,
            risk_level=excluded.risk_level,
            notes=excluded.notes,
            updated_at=excluded.updated_at
        "#,
        params![
            &plan.id,
            &plan.application_id,
            &plan.environment_id,
            &plan.name,
            plan.version,
            enum_to_text(&plan.status)?,
            enum_to_text(&plan.proposal_source)?,
            enum_to_text(&plan.risk_level)?,
            &plan.notes,
            plan.created_at,
            plan.updated_at,
        ],
    )?;

    transaction.execute("DELETE FROM plan_edges WHERE plan_id = ?1", [&plan.id])?;
    transaction.execute("DELETE FROM plan_nodes WHERE plan_id = ?1", [&plan.id])?;

    for node in &graph.nodes {
        transaction.execute(
            r#"
            INSERT INTO plan_nodes (
                id, plan_id, node_key, title, action, service_unit_id, risk_level,
                approval_required, skippable, params_json, position, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
            "#,
            params![
                &node.id,
                &plan.id,
                &node.node_key,
                &node.title,
                enum_to_text(&node.action)?,
                node.service_unit_id.as_deref(),
                enum_to_text(&node.risk_level)?,
                node.approval_required,
                node.skippable,
                &node.params_json,
                node.position,
                node.created_at,
                node.updated_at,
            ],
        )?;
    }

    for edge in &graph.edges {
        transaction.execute(
            r#"
            INSERT INTO plan_edges (id, plan_id, from_node_id, to_node_id, condition, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            "#,
            params![
                &edge.id,
                &plan.id,
                &edge.from_node_id,
                &edge.to_node_id,
                enum_to_text(&edge.condition)?,
                edge.created_at,
            ],
        )?;
    }

    transaction.commit()?;
    Ok(())
}

pub fn delete_plan_cascade(conn: &Connection, id: &str) -> Result<i64> {
    let runs: i64 = conn.query_row(
        "SELECT COUNT(*) FROM deployment_runs WHERE plan_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    conn.execute(
        "DELETE FROM run_nodes WHERE run_id IN (SELECT id FROM deployment_runs WHERE plan_id = ?1)",
        [id],
    )?;
    conn.execute("DELETE FROM deployment_runs WHERE plan_id = ?1", [id])?;
    conn.execute("DELETE FROM plan_edges WHERE plan_id = ?1", [id])?;
    conn.execute("DELETE FROM plan_nodes WHERE plan_id = ?1", [id])?;
    conn.execute("DELETE FROM deployment_plans WHERE id = ?1", [id])?;
    Ok(runs)
}

// -- 运行 -------------------------------------------------------------------

pub fn list_runs(
    conn: &Connection,
    application_id: Option<&str>,
    plan_id: Option<&str>,
    limit: i64,
) -> Result<Vec<DeploymentRun>> {
    let mut statement = match (application_id, plan_id) {
        (Some(_), Some(_)) => conn.prepare(
            "SELECT * FROM deployment_runs WHERE application_id = ?1 AND plan_id = ?2
             ORDER BY created_at DESC LIMIT ?3",
        )?,
        (Some(_), None) => conn.prepare(
            "SELECT * FROM deployment_runs WHERE application_id = ?1
             ORDER BY created_at DESC LIMIT ?2",
        )?,
        (None, Some(_)) => conn.prepare(
            "SELECT * FROM deployment_runs WHERE plan_id = ?1
             ORDER BY created_at DESC LIMIT ?2",
        )?,
        (None, None) => {
            conn.prepare("SELECT * FROM deployment_runs ORDER BY created_at DESC LIMIT ?1")?
        }
    };
    let rows = match (application_id, plan_id) {
        (Some(application), Some(plan)) => {
            statement.query_map(params![application, plan, limit], run_from_row)?
        }
        (Some(application), None) => {
            statement.query_map(params![application, limit], run_from_row)?
        }
        (None, Some(plan)) => statement.query_map(params![plan, limit], run_from_row)?,
        (None, None) => statement.query_map(params![limit], run_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn run_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeploymentRun> {
    Ok(DeploymentRun {
        id: row.get("id")?,
        plan_id: row.get("plan_id")?,
        application_id: row.get("application_id")?,
        environment_id: row.get("environment_id")?,
        server_id: row.get("server_id")?,
        server_name: row.get("server_name")?,
        status: enum_from_text(&row.get::<_, String>("status")?)?,
        trigger_source: enum_from_text(&row.get::<_, String>("trigger_source")?)?,
        plan_version: row.get("plan_version")?,
        started_at: row.get("started_at")?,
        finished_at: row.get("finished_at")?,
        duration_ms: row.get("duration_ms")?,
        log: row.get("log")?,
        error_message: row.get("error_message")?,
        snapshot_json: row.get("snapshot_json")?,
        release_id: row.get("release_id")?,
        created_at: row.get("created_at")?,
    })
}

pub fn get_run(conn: &Connection, id: &str) -> Result<Option<DeploymentRun>> {
    let mut statement = conn.prepare("SELECT * FROM deployment_runs WHERE id = ?1")?;
    let mut rows = statement.query_map([id], run_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// 写入/更新一次运行 —— **只给后续阶段的 Workflow Engine 用**，P5.0 没有 IPC 入口。
pub fn upsert_run(conn: &Connection, run: &DeploymentRun) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO deployment_runs (
            id, plan_id, application_id, environment_id, server_id, server_name, status,
            trigger_source, plan_version, started_at, finished_at, duration_ms, log,
            error_message, snapshot_json, release_id, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
        ON CONFLICT(id) DO UPDATE SET
            status=excluded.status,
            trigger_source=excluded.trigger_source,
            plan_version=excluded.plan_version,
            started_at=excluded.started_at,
            finished_at=excluded.finished_at,
            duration_ms=excluded.duration_ms,
            log=excluded.log,
            error_message=excluded.error_message,
            snapshot_json=excluded.snapshot_json,
            release_id=excluded.release_id
        "#,
        params![
            &run.id,
            &run.plan_id,
            &run.application_id,
            &run.environment_id,
            &run.server_id,
            &run.server_name,
            enum_to_text(&run.status)?,
            enum_to_text(&run.trigger_source)?,
            run.plan_version,
            run.started_at,
            run.finished_at,
            run.duration_ms,
            &run.log,
            run.error_message.as_deref(),
            run.snapshot_json.as_deref(),
            run.release_id.as_deref(),
            run.created_at,
        ],
    )?;
    Ok(())
}

pub(super) fn run_node_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunNode> {
    Ok(RunNode {
        id: row.get("id")?,
        run_id: row.get("run_id")?,
        node_id: row.get("node_id")?,
        node_key: row.get("node_key")?,
        title: row.get("title")?,
        action: row.get("action")?,
        risk_level: enum_from_text(&row.get::<_, String>("risk_level")?)?,
        status: enum_from_text(&row.get::<_, String>("status")?)?,
        attempt: row.get("attempt")?,
        started_at: row.get("started_at")?,
        finished_at: row.get("finished_at")?,
        duration_ms: row.get("duration_ms")?,
        exit_code: row.get("exit_code")?,
        output: row.get("output")?,
        error_message: row.get("error_message")?,
        created_at: row.get("created_at")?,
    })
}

pub fn list_run_nodes(conn: &Connection, run_id: &str) -> Result<Vec<RunNode>> {
    let mut statement =
        conn.prepare("SELECT * FROM run_nodes WHERE run_id = ?1 ORDER BY created_at ASC")?;
    let rows = statement.query_map([run_id], run_node_from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// 写入/更新一个节点执行记录（同样只给后续阶段的引擎用）。
pub fn upsert_run_node(conn: &Connection, node: &RunNode) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO run_nodes (
            id, run_id, node_id, node_key, title, action, risk_level, status, attempt,
            started_at, finished_at, duration_ms, exit_code, output, error_message, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
        ON CONFLICT(id) DO UPDATE SET
            action=excluded.action,
            risk_level=excluded.risk_level,
            status=excluded.status,
            attempt=excluded.attempt,
            started_at=excluded.started_at,
            finished_at=excluded.finished_at,
            duration_ms=excluded.duration_ms,
            exit_code=excluded.exit_code,
            output=excluded.output,
            error_message=excluded.error_message
        "#,
        params![
            &node.id,
            &node.run_id,
            node.node_id.as_deref(),
            &node.node_key,
            &node.title,
            &node.action,
            enum_to_text(&node.risk_level)?,
            enum_to_text(&node.status)?,
            node.attempt,
            node.started_at,
            node.finished_at,
            node.duration_ms,
            node.exit_code,
            &node.output,
            node.error_message.as_deref(),
            node.created_at,
        ],
    )?;
    Ok(())
}

// -- 版本 -------------------------------------------------------------------

pub fn list_releases(
    conn: &Connection,
    environment_id: Option<&str>,
    service_unit_id: Option<&str>,
) -> Result<Vec<ReleaseRecord>> {
    let mut statement = match (environment_id, service_unit_id) {
        (Some(_), Some(_)) => conn.prepare(
            "SELECT * FROM release_records WHERE environment_id = ?1 AND service_unit_id = ?2
             ORDER BY created_at DESC",
        )?,
        (Some(_), None) => conn.prepare(
            "SELECT * FROM release_records WHERE environment_id = ?1 ORDER BY created_at DESC",
        )?,
        (None, Some(_)) => conn.prepare(
            "SELECT * FROM release_records WHERE service_unit_id = ?1 ORDER BY created_at DESC",
        )?,
        (None, None) => conn.prepare("SELECT * FROM release_records ORDER BY created_at DESC")?,
    };
    let rows = match (environment_id, service_unit_id) {
        (Some(environment), Some(service)) => {
            statement.query_map(params![environment, service], release_from_row)?
        }
        (Some(environment), None) => statement.query_map([environment], release_from_row)?,
        (None, Some(service)) => statement.query_map([service], release_from_row)?,
        (None, None) => statement.query_map([], release_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn release_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReleaseRecord> {
    Ok(ReleaseRecord {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        environment_id: row.get("environment_id")?,
        service_unit_id: row.get("service_unit_id")?,
        run_id: row.get("run_id")?,
        version_label: row.get("version_label")?,
        artifact_id: row.get("artifact_id")?,
        is_active: row.get("is_active")?,
        activated_at: row.get("activated_at")?,
        replaced_release_id: row.get("replaced_release_id")?,
        nginx_backup_path: row.get("nginx_backup_path")?,
        image_digest: row.get("image_digest")?,
        config_snapshot_json: row.get("config_snapshot_json")?,
        status: enum_from_text(&row.get::<_, String>("status")?)?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn get_release(conn: &Connection, id: &str) -> Result<Option<ReleaseRecord>> {
    let mut statement = conn.prepare("SELECT * FROM release_records WHERE id = ?1")?;
    let mut rows = statement.query_map([id], release_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// 写入/更新版本记录。
///
/// 若这条是 `is_active`，先把同一个服务的其它**生效中**版本让位：
/// 既置 `is_active = 0`（库层部分唯一索引要求一个服务只能有一个生效版本），
/// 也把状态改成 `superseded` —— 状态字段是给人和 UI 看的，不能只翻布尔量留下
/// 两条都写 `active` 的记录。
pub fn upsert_release(conn: &Connection, release: &ReleaseRecord) -> Result<()> {
    if release.is_active {
        if let Some(service_id) = release.service_unit_id.as_deref() {
            conn.execute(
                "UPDATE release_records
                    SET is_active = 0, status = 'superseded', updated_at = ?3
                  WHERE service_unit_id = ?1 AND id != ?2 AND is_active = 1",
                params![service_id, &release.id, AppDb::now()],
            )?;
        }
    }
    conn.execute(
        r#"
        INSERT INTO release_records (
            id, application_id, environment_id, service_unit_id, run_id, version_label,
            artifact_id, is_active, activated_at, replaced_release_id, nginx_backup_path,
            image_digest, config_snapshot_json, status, notes, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            environment_id=excluded.environment_id,
            service_unit_id=excluded.service_unit_id,
            run_id=excluded.run_id,
            version_label=excluded.version_label,
            artifact_id=excluded.artifact_id,
            is_active=excluded.is_active,
            activated_at=excluded.activated_at,
            replaced_release_id=excluded.replaced_release_id,
            nginx_backup_path=excluded.nginx_backup_path,
            image_digest=excluded.image_digest,
            config_snapshot_json=excluded.config_snapshot_json,
            status=excluded.status,
            notes=excluded.notes,
            updated_at=excluded.updated_at
        "#,
        params![
            &release.id,
            &release.application_id,
            &release.environment_id,
            release.service_unit_id.as_deref(),
            release.run_id.as_deref(),
            &release.version_label,
            release.artifact_id.as_deref(),
            release.is_active,
            release.activated_at,
            release.replaced_release_id.as_deref(),
            release.nginx_backup_path.as_deref(),
            release.image_digest.as_deref(),
            release.config_snapshot_json.as_deref(),
            enum_to_text(&release.status)?,
            &release.notes,
            release.created_at,
            release.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_release(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM release_records WHERE id = ?1", [id])?;
    Ok(())
}

/// 某个服务当前生效的版本。
/// 把某个服务当前生效的版本标记为"已回滚"（P5.3 引擎回滚收尾用）。
///
/// 只改状态、不删记录：版本历史必须留着，否则"回滚过几次"就查不出来了。
pub fn mark_release_rolled_back(conn: &Connection, service_unit_id: &str, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE release_records SET status = ?1, is_active = 0, updated_at = ?2
         WHERE service_unit_id = ?3 AND is_active = 1",
        params![
            enum_to_text(&ReleaseStatus::RolledBack)?,
            now,
            service_unit_id
        ],
    )?;
    Ok(())
}

pub fn active_release(conn: &Connection, service_unit_id: &str) -> Result<Option<ReleaseRecord>> {
    let mut statement = conn.prepare(
        "SELECT * FROM release_records WHERE service_unit_id = ?1 AND is_active = 1 LIMIT 1",
    )?;
    let mut rows = statement.query_map([service_unit_id], release_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

// -- 迁移辅助（测试用） -----------------------------------------------------

/// 部署中心所有表的表名 —— 迁移测试用它断言 13 张表齐全。
pub const DEPLOYMENT_TABLES: &[&str] = &[
    "deployment_applications",
    "deployment_environments",
    "service_units",
    "service_relations",
    "capacity_profiles",
    "domain_bindings",
    "config_definitions",
    "secret_refs",
    "artifact_records",
    "deployment_plans",
    "plan_nodes",
    "plan_edges",
    "deployment_runs",
    "run_nodes",
    "release_records",
    // P5.1 制品导入任务（migration v10，见 `db/deployment_import.rs`）。
    "artifact_import_tasks",
    // P5.2 部署方案与安全策略（migration v11，见 `db/deployment_proposal.rs`）。
    "deployment_proposals",
    "deployment_security_policies",
];
