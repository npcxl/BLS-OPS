//! P5.0 部署中心 —— SQL 访问层（15 张新表，migration v9）。
//!
//! 与 `db/projects.rs` 同一套写法：`anyhow::Result`、显式级联删除、
//! 每个实体一个 row mapper。
//!
//! # 两个刻意的实现决定
//!
//! 1. **枚举一律以 serde 的 `snake_case` 字符串落库**（`enum_to_text` /
//!    `enum_from_text`）。这样数据库里的字面量与 IPC 上传给前端的完全一致 ——
//!    换一套手写映射就迟早会漂移。
//! 2. **保存计划图在一个事务里**：先 upsert 计划，再整体替换节点与边。
//!    节点 id 会被边引用，所以必须先删边、再删节点、再插入 —— 顺序反过来会
//!    撞外键。
//!
//! P5.0 没有任何"执行"路径：`upsert_run` / `upsert_run_node` 只有仓储层，
//! 由后续阶段的 Workflow Engine 使用（IPC 只暴露只读的 list/get）。

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::schema::AppDb;
use crate::deployment::model::*;

// -- 通用 -------------------------------------------------------------------

/// 单元枚举 → 数据库文本（serde 的 snake_case 表示）。
fn enum_to_text<T: Serialize>(value: &T) -> Result<String> {
    Ok(match serde_json::to_value(value)? {
        serde_json::Value::String(text) => text,
        other => other.to_string(),
    })
}

/// 数据库文本 → 单元枚举。
fn enum_from_text<T: DeserializeOwned>(text: &str) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(text.to_string())).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })
}

/// 复杂结构（`ServiceRuntime` / 字符串数组）→ JSON 文本。
fn to_json<T: Serialize>(value: &T) -> Result<String> {
    Ok(serde_json::to_string(value)?)
}

/// JSON 文本 → 复杂结构。
fn from_json<T: DeserializeOwned>(text: &str) -> rusqlite::Result<T> {
    serde_json::from_str(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })
}

// -- 应用 -------------------------------------------------------------------

pub fn list_applications(
    conn: &Connection,
    server_id: Option<&str>,
) -> Result<Vec<DeploymentApplication>> {
    let mut statement = match server_id {
        Some(_) => conn.prepare(
            "SELECT * FROM deployment_applications WHERE server_id = ?1 ORDER BY name ASC",
        )?,
        None => conn.prepare("SELECT * FROM deployment_applications ORDER BY name ASC")?,
    };
    let rows = match server_id {
        Some(server) => statement.query_map([server], application_from_row)?,
        None => statement.query_map([], application_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get_application(conn: &Connection, id: &str) -> Result<Option<DeploymentApplication>> {
    let mut statement = conn.prepare("SELECT * FROM deployment_applications WHERE id = ?1")?;
    let mut rows = statement.query_map([id], application_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub fn application_exists(conn: &Connection, id: &str) -> Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM deployment_applications WHERE id = ?1",
        [id],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn application_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeploymentApplication> {
    Ok(DeploymentApplication {
        id: row.get("id")?,
        server_id: row.get("server_id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        application_kind: enum_from_text(&row.get::<_, String>("application_kind")?)?,
        source_kind: enum_from_text(&row.get::<_, String>("source_kind")?)?,
        source_ref: row.get("source_ref")?,
        default_branch: row.get("default_branch")?,
        confirmed_project_path: row.get("confirmed_project_path")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_application(conn: &Connection, application: &DeploymentApplication) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO deployment_applications (
            id, server_id, name, description, application_kind, source_kind, source_ref,
            default_branch, confirmed_project_path, status, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
        ON CONFLICT(id) DO UPDATE SET
            server_id=excluded.server_id,
            name=excluded.name,
            description=excluded.description,
            application_kind=excluded.application_kind,
            source_kind=excluded.source_kind,
            source_ref=excluded.source_ref,
            default_branch=excluded.default_branch,
            confirmed_project_path=excluded.confirmed_project_path,
            status=excluded.status,
            updated_at=excluded.updated_at
        "#,
        params![
            &application.id,
            &application.server_id,
            &application.name,
            &application.description,
            enum_to_text(&application.application_kind)?,
            enum_to_text(&application.source_kind)?,
            &application.source_ref,
            &application.default_branch,
            application.confirmed_project_path.as_deref(),
            &application.status,
            application.created_at,
            application.updated_at,
        ],
    )?;
    Ok(())
}

/// 删应用：连环境、服务、关系、方案（含节点与边）、运行、版本、制品、配置、
/// 密钥引用一并清掉，并如实回报删除数量（UI 要告诉用户删了什么）。
pub fn delete_application_cascade(conn: &Connection, id: &str) -> Result<DeploymentCascadeResult> {
    let mut result = DeploymentCascadeResult::default();
    result.services = conn.query_row(
        "SELECT COUNT(*) FROM service_units WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.relations = conn.query_row(
        "SELECT COUNT(*) FROM service_relations WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.plans = conn.query_row(
        "SELECT COUNT(*) FROM deployment_plans WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.runs = conn.query_row(
        "SELECT COUNT(*) FROM deployment_runs WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.releases = conn.query_row(
        "SELECT COUNT(*) FROM release_records WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.artifacts = conn.query_row(
        "SELECT COUNT(*) FROM artifact_records WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.configs = conn.query_row(
        "SELECT COUNT(*) FROM config_definitions WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.secrets = conn.query_row(
        "SELECT COUNT(*) FROM secret_refs WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.environments = conn.query_row(
        "SELECT COUNT(*) FROM deployment_environments WHERE application_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.domains = conn.query_row(
        "SELECT COUNT(*) FROM domain_bindings WHERE environment_id IN
            (SELECT id FROM deployment_environments WHERE application_id = ?1)",
        [id],
        |row| row.get(0),
    )?;

    // 顺序：先删引用方，再删被引用方（外键开着，反过来会撞约束）。
    conn.execute(
        "DELETE FROM run_nodes WHERE run_id IN
            (SELECT id FROM deployment_runs WHERE application_id = ?1)",
        [id],
    )?;
    conn.execute(
        "DELETE FROM deployment_runs WHERE application_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM plan_edges WHERE plan_id IN
            (SELECT id FROM deployment_plans WHERE application_id = ?1)",
        [id],
    )?;
    conn.execute(
        "DELETE FROM plan_nodes WHERE plan_id IN
            (SELECT id FROM deployment_plans WHERE application_id = ?1)",
        [id],
    )?;
    conn.execute(
        "DELETE FROM deployment_plans WHERE application_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM release_records WHERE application_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM domain_bindings WHERE environment_id IN
        (SELECT id FROM deployment_environments WHERE application_id = ?1)",
        [id],
    )?;
    conn.execute(
        "DELETE FROM capacity_profiles WHERE environment_id IN
            (SELECT id FROM deployment_environments WHERE application_id = ?1)",
        [id],
    )?;
    conn.execute("DELETE FROM service_units WHERE application_id = ?1", [id])?;
    conn.execute(
        "DELETE FROM service_relations WHERE application_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM artifact_records WHERE application_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM config_definitions WHERE application_id = ?1",
        [id],
    )?;
    conn.execute("DELETE FROM secret_refs WHERE application_id = ?1", [id])?;
    conn.execute(
        "DELETE FROM deployment_environments WHERE application_id = ?1",
        [id],
    )?;
    conn.execute("DELETE FROM deployment_applications WHERE id = ?1", [id])?;
    Ok(result)
}

// -- 环境 -------------------------------------------------------------------

pub fn list_environments(
    conn: &Connection,
    application_id: Option<&str>,
) -> Result<Vec<DeploymentEnvironment>> {
    let mut statement = match application_id {
        Some(_) => conn.prepare(
            "SELECT * FROM deployment_environments WHERE application_id = ?1 ORDER BY created_at ASC",
        )?,
        None => conn.prepare("SELECT * FROM deployment_environments ORDER BY created_at ASC")?,
    };
    let rows = match application_id {
        Some(application) => statement.query_map([application], environment_from_row)?,
        None => statement.query_map([], environment_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get_environment(conn: &Connection, id: &str) -> Result<Option<DeploymentEnvironment>> {
    let mut statement = conn.prepare("SELECT * FROM deployment_environments WHERE id = ?1")?;
    let mut rows = statement.query_map([id], environment_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

fn environment_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeploymentEnvironment> {
    Ok(DeploymentEnvironment {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        server_id: row.get("server_id")?,
        name: row.get("name")?,
        kind: enum_from_text(&row.get::<_, String>("kind")?)?,
        deploy_root: row.get("deploy_root")?,
        capacity_profile_id: row.get("capacity_profile_id")?,
        notes: row.get("notes")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_environment(conn: &Connection, environment: &DeploymentEnvironment) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO deployment_environments (
            id, application_id, server_id, name, kind, deploy_root, capacity_profile_id,
            notes, status, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            server_id=excluded.server_id,
            name=excluded.name,
            kind=excluded.kind,
            deploy_root=excluded.deploy_root,
            capacity_profile_id=excluded.capacity_profile_id,
            notes=excluded.notes,
            status=excluded.status,
            updated_at=excluded.updated_at
        "#,
        params![
            &environment.id,
            &environment.application_id,
            &environment.server_id,
            &environment.name,
            enum_to_text(&environment.kind)?,
            &environment.deploy_root,
            environment.capacity_profile_id.as_deref(),
            &environment.notes,
            &environment.status,
            environment.created_at,
            environment.updated_at,
        ],
    )?;
    Ok(())
}

/// 删环境：连同它的服务、容量画像、域名绑定、方案（含节点与边）与运行记录。
pub fn delete_environment_cascade(conn: &Connection, id: &str) -> Result<DeploymentCascadeResult> {
    let mut result = DeploymentCascadeResult::default();
    result.services = conn.query_row(
        "SELECT COUNT(*) FROM service_units WHERE environment_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.plans = conn.query_row(
        "SELECT COUNT(*) FROM deployment_plans WHERE environment_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.domains = conn.query_row(
        "SELECT COUNT(*) FROM domain_bindings WHERE environment_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    result.releases = conn.query_row(
        "SELECT COUNT(*) FROM release_records WHERE environment_id = ?1",
        [id],
        |row| row.get(0),
    )?;

    conn.execute(
        "DELETE FROM plan_edges WHERE plan_id IN
            (SELECT id FROM deployment_plans WHERE environment_id = ?1)",
        [id],
    )?;
    conn.execute(
        "DELETE FROM plan_nodes WHERE plan_id IN
            (SELECT id FROM deployment_plans WHERE environment_id = ?1)",
        [id],
    )?;
    conn.execute(
        "DELETE FROM deployment_plans WHERE environment_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM release_records WHERE environment_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM domain_bindings WHERE environment_id = ?1",
        [id],
    )?;
    conn.execute(
        "DELETE FROM capacity_profiles WHERE environment_id = ?1",
        [id],
    )?;
    conn.execute("DELETE FROM service_units WHERE environment_id = ?1", [id])?;
    conn.execute("DELETE FROM deployment_environments WHERE id = ?1", [id])?;
    Ok(result)
}

// -- 服务 -------------------------------------------------------------------

pub fn list_service_units(
    conn: &Connection,
    application_id: Option<&str>,
    environment_id: Option<&str>,
) -> Result<Vec<ServiceUnit>> {
    let mut statement = match (application_id, environment_id) {
        (Some(_), Some(_)) => conn.prepare(
            "SELECT * FROM service_units WHERE application_id = ?1 AND environment_id = ?2
             ORDER BY name ASC",
        )?,
        (Some(_), None) => {
            conn.prepare("SELECT * FROM service_units WHERE application_id = ?1 ORDER BY name ASC")?
        }
        (None, Some(_)) => {
            conn.prepare("SELECT * FROM service_units WHERE environment_id = ?1 ORDER BY name ASC")?
        }
        (None, None) => conn.prepare("SELECT * FROM service_units ORDER BY name ASC")?,
    };
    let rows = match (application_id, environment_id) {
        (Some(application), Some(environment)) => {
            statement.query_map(params![application, environment], service_unit_from_row)?
        }
        (Some(application), None) => statement.query_map([application], service_unit_from_row)?,
        (None, Some(environment)) => statement.query_map([environment], service_unit_from_row)?,
        (None, None) => statement.query_map([], service_unit_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get_service_unit(conn: &Connection, id: &str) -> Result<Option<ServiceUnit>> {
    let mut statement = conn.prepare("SELECT * FROM service_units WHERE id = ?1")?;
    let mut rows = statement.query_map([id], service_unit_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

fn service_unit_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ServiceUnit> {
    Ok(ServiceUnit {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        environment_id: row.get("environment_id")?,
        name: row.get("name")?,
        role: enum_from_text(&row.get::<_, String>("role")?)?,
        service_kind: enum_from_text(&row.get::<_, String>("service_kind")?)?,
        runtime: from_json(&row.get::<_, String>("runtime_json")?)?,
        deploy_path: row.get("deploy_path")?,
        confirmed_project_id: row.get("confirmed_project_id")?,
        confirmed_project_path: row.get("confirmed_project_path")?,
        artifact_id: row.get("artifact_id")?,
        status: row.get("status")?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_service_unit(conn: &Connection, unit: &ServiceUnit) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO service_units (
            id, application_id, environment_id, name, role, service_kind, runtime_json,
            deploy_path, confirmed_project_id, confirmed_project_path, artifact_id,
            status, notes, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            environment_id=excluded.environment_id,
            name=excluded.name,
            role=excluded.role,
            service_kind=excluded.service_kind,
            runtime_json=excluded.runtime_json,
            deploy_path=excluded.deploy_path,
            confirmed_project_id=excluded.confirmed_project_id,
            confirmed_project_path=excluded.confirmed_project_path,
            artifact_id=excluded.artifact_id,
            status=excluded.status,
            notes=excluded.notes,
            updated_at=excluded.updated_at
        "#,
        params![
            &unit.id,
            &unit.application_id,
            &unit.environment_id,
            &unit.name,
            enum_to_text(&unit.role)?,
            enum_to_text(&unit.service_kind)?,
            to_json(&unit.runtime)?,
            unit.deploy_path.as_deref(),
            unit.confirmed_project_id.as_deref(),
            unit.confirmed_project_path.as_deref(),
            unit.artifact_id.as_deref(),
            &unit.status,
            &unit.notes,
            unit.created_at,
            unit.updated_at,
        ],
    )?;
    Ok(())
}

/// 把 P3.8 的已确认项目挂到服务上（`project_id` 为空 = 只记路径）。
///
/// 反向查询（某个已确认项目被哪些服务引用）走
/// `idx_service_units_confirmed_project`。
pub fn link_service_confirmed_project(
    conn: &Connection,
    unit_id: &str,
    project_id: Option<&str>,
    project_path: &str,
) -> Result<()> {
    conn.execute(
        "UPDATE service_units
            SET confirmed_project_id = ?1, confirmed_project_path = ?2, updated_at = ?3
          WHERE id = ?4",
        params![project_id, project_path, AppDb::now(), unit_id],
    )?;
    Ok(())
}

pub fn unlink_service_confirmed_project(conn: &Connection, unit_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE service_units
            SET confirmed_project_id = NULL, confirmed_project_path = NULL, updated_at = ?1
          WHERE id = ?2",
        params![AppDb::now(), unit_id],
    )?;
    Ok(())
}

/// 引用某个已确认项目的服务 id 列表。
pub fn service_units_for_confirmed_project(
    conn: &Connection,
    project_id: &str,
) -> Result<Vec<String>> {
    let mut statement =
        conn.prepare("SELECT id FROM service_units WHERE confirmed_project_id = ?1")?;
    let rows = statement.query_map([project_id], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// 删服务：连带它的关系、域名绑定与制品挂载（制品本体保留）。
pub fn delete_service_unit_cascade(conn: &Connection, id: &str) -> Result<i64> {
    let relations: i64 = conn.query_row(
        "SELECT COUNT(*) FROM service_relations WHERE from_service_id = ?1 OR to_service_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    conn.execute(
        "DELETE FROM service_relations WHERE from_service_id = ?1 OR to_service_id = ?1",
        [id],
    )?;
    conn.execute(
        "UPDATE domain_bindings SET service_unit_id = NULL WHERE service_unit_id = ?1",
        [id],
    )?;
    conn.execute(
        "UPDATE artifact_records SET service_unit_id = NULL WHERE service_unit_id = ?1",
        [id],
    )?;
    conn.execute("DELETE FROM service_units WHERE id = ?1", [id])?;
    Ok(relations)
}

// -- 服务关系 ---------------------------------------------------------------

pub fn list_service_relations(
    conn: &Connection,
    application_id: Option<&str>,
) -> Result<Vec<ServiceRelation>> {
    let mut statement = match application_id {
        Some(_) => conn.prepare(
            "SELECT * FROM service_relations WHERE application_id = ?1 ORDER BY created_at ASC",
        )?,
        None => conn.prepare("SELECT * FROM service_relations ORDER BY created_at ASC")?,
    };
    let rows = match application_id {
        Some(application) => statement.query_map([application], relation_from_row)?,
        None => statement.query_map([], relation_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn relation_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ServiceRelation> {
    Ok(ServiceRelation {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        from_service_id: row.get("from_service_id")?,
        to_service_id: row.get("to_service_id")?,
        relation_kind: enum_from_text(&row.get::<_, String>("relation_kind")?)?,
        required: row.get("required")?,
        failure_policy: enum_from_text(&row.get::<_, String>("failure_policy")?)?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_service_relation(conn: &Connection, relation: &ServiceRelation) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO service_relations (
            id, application_id, from_service_id, to_service_id, relation_kind, required,
            failure_policy, notes, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
        ON CONFLICT(id) DO UPDATE SET
            application_id=excluded.application_id,
            from_service_id=excluded.from_service_id,
            to_service_id=excluded.to_service_id,
            relation_kind=excluded.relation_kind,
            required=excluded.required,
            failure_policy=excluded.failure_policy,
            notes=excluded.notes,
            updated_at=excluded.updated_at
        "#,
        params![
            &relation.id,
            &relation.application_id,
            &relation.from_service_id,
            &relation.to_service_id,
            enum_to_text(&relation.relation_kind)?,
            relation.required,
            enum_to_text(&relation.failure_policy)?,
            &relation.notes,
            relation.created_at,
            relation.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_service_relation(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM service_relations WHERE id = ?1", [id])?;
    Ok(())
}

// -- 容量画像 ---------------------------------------------------------------

pub fn get_capacity_profile(
    conn: &Connection,
    environment_id: &str,
) -> Result<Option<CapacityProfile>> {
    let mut statement =
        conn.prepare("SELECT * FROM capacity_profiles WHERE environment_id = ?1")?;
    let mut rows = statement.query_map([environment_id], capacity_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

fn capacity_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CapacityProfile> {
    Ok(CapacityProfile {
        id: row.get("id")?,
        environment_id: row.get("environment_id")?,
        expected_dau: row.get("expected_dau")?,
        concurrent_users: row.get("concurrent_users")?,
        peak_qps: row.get("peak_qps")?,
        avg_qps: row.get("avg_qps")?,
        websocket_connections: row.get("websocket_connections")?,
        response_target_ms: row.get("response_target_ms")?,
        monthly_bandwidth_gb: row.get("monthly_bandwidth_gb")?,
        monthly_upload_gb: row.get("monthly_upload_gb")?,
        monthly_data_growth_gb: row.get("monthly_data_growth_gb")?,
        availability_target: row.get("availability_target")?,
        rpo_minutes: row.get("rpo_minutes")?,
        rto_minutes: row.get("rto_minutes")?,
        monthly_budget: row.get("monthly_budget")?,
        budget_currency: row.get("budget_currency")?,
        estimation_basis: enum_from_text(&row.get::<_, String>("estimation_basis")?)?,
        assumptions: from_json(&row.get::<_, String>("assumptions")?)?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_capacity_profile(conn: &Connection, profile: &CapacityProfile) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO capacity_profiles (
            id, environment_id, expected_dau, concurrent_users, peak_qps, avg_qps,
            websocket_connections, response_target_ms, monthly_bandwidth_gb, monthly_upload_gb,
            monthly_data_growth_gb, availability_target, rpo_minutes, rto_minutes,
            monthly_budget, budget_currency, estimation_basis, assumptions, notes,
            created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
        ON CONFLICT(id) DO UPDATE SET
            environment_id=excluded.environment_id,
            expected_dau=excluded.expected_dau,
            concurrent_users=excluded.concurrent_users,
            peak_qps=excluded.peak_qps,
            avg_qps=excluded.avg_qps,
            websocket_connections=excluded.websocket_connections,
            response_target_ms=excluded.response_target_ms,
            monthly_bandwidth_gb=excluded.monthly_bandwidth_gb,
            monthly_upload_gb=excluded.monthly_upload_gb,
            monthly_data_growth_gb=excluded.monthly_data_growth_gb,
            availability_target=excluded.availability_target,
            rpo_minutes=excluded.rpo_minutes,
            rto_minutes=excluded.rto_minutes,
            monthly_budget=excluded.monthly_budget,
            budget_currency=excluded.budget_currency,
            estimation_basis=excluded.estimation_basis,
            assumptions=excluded.assumptions,
            notes=excluded.notes,
            updated_at=excluded.updated_at
        "#,
        params![
            &profile.id,
            &profile.environment_id,
            profile.expected_dau,
            profile.concurrent_users,
            profile.peak_qps,
            profile.avg_qps,
            profile.websocket_connections,
            profile.response_target_ms,
            profile.monthly_bandwidth_gb,
            profile.monthly_upload_gb,
            profile.monthly_data_growth_gb,
            profile.availability_target.as_deref(),
            profile.rpo_minutes,
            profile.rto_minutes,
            profile.monthly_budget,
            profile.budget_currency.as_deref(),
            enum_to_text(&profile.estimation_basis)?,
            to_json(&profile.assumptions)?,
            &profile.notes,
            profile.created_at,
            profile.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_capacity_profile(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM capacity_profiles WHERE id = ?1", [id])?;
    Ok(())
}

// -- 域名绑定 ---------------------------------------------------------------

pub fn list_domain_bindings(
    conn: &Connection,
    environment_id: Option<&str>,
) -> Result<Vec<DomainBinding>> {
    let mut statement = match environment_id {
        Some(_) => conn.prepare(
            "SELECT * FROM domain_bindings WHERE environment_id = ?1 ORDER BY domain ASC",
        )?,
        None => conn.prepare("SELECT * FROM domain_bindings ORDER BY domain ASC")?,
    };
    let rows = match environment_id {
        Some(environment) => statement.query_map([environment], domain_from_row)?,
        None => statement.query_map([], domain_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn domain_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DomainBinding> {
    Ok(DomainBinding {
        id: row.get("id")?,
        environment_id: row.get("environment_id")?,
        service_unit_id: row.get("service_unit_id")?,
        domain: row.get("domain")?,
        listen_port: row.get::<_, i64>("listen_port")? as u16,
        path_prefix: row.get("path_prefix")?,
        dns_credential_ref: row.get("dns_credential_ref")?,
        dns_status: enum_from_text(&row.get::<_, String>("dns_status")?)?,
        dns_checked_at: row.get("dns_checked_at")?,
        ssl_mode: enum_from_text(&row.get::<_, String>("ssl_mode")?)?,
        ssl_status: enum_from_text(&row.get::<_, String>("ssl_status")?)?,
        ssl_expires_at: row.get("ssl_expires_at")?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_domain_binding(conn: &Connection, binding: &DomainBinding) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO domain_bindings (
            id, environment_id, service_unit_id, domain, listen_port, path_prefix,
            dns_credential_ref, dns_status, dns_checked_at, ssl_mode, ssl_status,
            ssl_expires_at, notes, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
        ON CONFLICT(id) DO UPDATE SET
            environment_id=excluded.environment_id,
            service_unit_id=excluded.service_unit_id,
            domain=excluded.domain,
            listen_port=excluded.listen_port,
            path_prefix=excluded.path_prefix,
            dns_credential_ref=excluded.dns_credential_ref,
            dns_status=excluded.dns_status,
            dns_checked_at=excluded.dns_checked_at,
            ssl_mode=excluded.ssl_mode,
            ssl_status=excluded.ssl_status,
            ssl_expires_at=excluded.ssl_expires_at,
            notes=excluded.notes,
            updated_at=excluded.updated_at
        "#,
        params![
            &binding.id,
            &binding.environment_id,
            binding.service_unit_id.as_deref(),
            &binding.domain,
            binding.listen_port as i64,
            &binding.path_prefix,
            binding.dns_credential_ref.as_deref(),
            enum_to_text(&binding.dns_status)?,
            binding.dns_checked_at,
            enum_to_text(&binding.ssl_mode)?,
            enum_to_text(&binding.ssl_status)?,
            binding.ssl_expires_at,
            &binding.notes,
            binding.created_at,
            binding.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_domain_binding(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM domain_bindings WHERE id = ?1", [id])?;
    Ok(())
}

// -- 配置定义 ---------------------------------------------------------------

pub fn list_config_definitions(
    conn: &Connection,
    application_id: Option<&str>,
) -> Result<Vec<ConfigDefinition>> {
    let mut statement = match application_id {
        Some(_) => conn.prepare(
            "SELECT * FROM config_definitions WHERE application_id = ?1 ORDER BY key ASC",
        )?,
        None => conn.prepare("SELECT * FROM config_definitions ORDER BY key ASC")?,
    };
    let rows = match application_id {
        Some(application) => statement.query_map([application], config_from_row)?,
        None => statement.query_map([], config_from_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn config_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConfigDefinition> {
    Ok(ConfigDefinition {
        id: row.get("id")?,
        application_id: row.get("application_id")?,
        service_unit_id: row.get("service_unit_id")?,
        key: row.get("key")?,
        data_type: enum_from_text(&row.get::<_, String>("data_type")?)?,
        required: row.get("required")?,
        secret: row.get("secret")?,
        scope: enum_from_text(&row.get::<_, String>("scope")?)?,
        source_kind: enum_from_text(&row.get::<_, String>("source_kind")?)?,
        source_ref: row.get("source_ref")?,
        default_value: row.get("default_value")?,
        description: row.get("description")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

mod records;
pub use records::*;
