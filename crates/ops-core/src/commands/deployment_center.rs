//! P5.0 智能部署中心的 IPC 层（CRUD + 只读运行/版本）。
//!
//! # 边界
//!
//! * 命令**只做参数校验 + 落库**：没有 SSH、没有 SFTP、没有任何远程调用 ——
//!   本阶段不执行部署，因此也不存在"部署执行"入口。
//! * 前端传的是**结构化实体**（`deployment::model` 里的类型），不是命令字符串；
//!   每个实体在写库前都过 `deployment::validate`，那里会拒绝任何含 shell 元字符
//!   的文本，并保证 Secret 只有引用没有明文。
//! * 写操作全部记审计（`record_audit`），细节只记 id / 名称，绝不记密钥内容。
//!
//! # 与旧 P3 "P5 foundation" 的关系
//!
//! `commands/deployment.rs`（`project_*` / `deployment_*`，基于 `commands_json`）
//! 保持不动并标记为 legacy；本模块与它**没有数据往来**，唯一交集是
//! `deployment_service_unit_link_project`：把 P3.8 的已确认项目挂到服务上。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use rusqlite::Connection;

use crate::db;
use crate::deployment::artifact::model::{
    ArtifactConfirmOutcome, ArtifactImportConfirmation, ArtifactImportTask, ImportSource,
    ImportStage, ImportStatus, ServiceCandidate,
};
use crate::deployment::artifact::{remote, tasks};
use crate::deployment::{model::*, validate};
use crate::ops_error::{OpsError, OpsResult};
use crate::state::AppState;

use super::{open_db, record_audit};

/// 统一补齐 id 与时间戳：前端只负责业务字段。
fn stamp(id: &mut String, created_at: &mut i64, updated_at: &mut i64) {
    if id.trim().is_empty() {
        *id = uuid::Uuid::new_v4().to_string();
    }
    let now = db::AppDb::now();
    if *created_at <= 0 {
        *created_at = now;
    }
    *updated_at = now;
}

fn require_application(conn: &Connection, id: &str) -> Result<(), String> {
    match db::application_exists(conn, id).map_err(|error| error.to_string())? {
        true => Ok(()),
        false => Err("应用不存在，请先创建应用".to_string()),
    }
}

fn require_environment(conn: &Connection, id: &str) -> Result<DeploymentEnvironment, String> {
    db::get_environment(conn, id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "环境不存在，请先创建环境".to_string())
}

// -- 应用 -------------------------------------------------------------------

pub async fn deployment_application_list(
    state: &AppState,
    server_id: Option<String>,
) -> OpsResult<Vec<DeploymentApplication>> {
    let conn = open_db(&state)?;
    db::list_applications(&conn, server_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_application_get(
    state: &AppState,
    id: String,
) -> OpsResult<Option<DeploymentApplication>> {
    let conn = open_db(&state)?;
    db::get_application(&conn, &id).map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_application_save(
    state: &AppState,
    application: DeploymentApplication,
) -> OpsResult<DeploymentApplication> {
    let conn = open_db(&state)?;
    let mut application = application;
    stamp(
        &mut application.id,
        &mut application.created_at,
        &mut application.updated_at,
    );
    validate::validate_application(&application).map_err(|error| error.to_string())?;
    db::upsert_application(&conn, &application).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_application_save",
        Some(&application.server_id),
        None,
        &format!(
            "{{\"id\":\"{}\",\"name\":\"{}\"}}",
            application.id, application.name
        ),
    );
    Ok(application)
}

pub async fn deployment_application_delete(
    state: &AppState,
    id: String,
) -> OpsResult<DeploymentCascadeResult> {
    let conn = open_db(&state)?;
    let removed = db::delete_application_cascade(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_application_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(removed)
}

// -- 环境 -------------------------------------------------------------------

pub async fn deployment_environment_list(
    state: &AppState,
    application_id: Option<String>,
) -> OpsResult<Vec<DeploymentEnvironment>> {
    let conn = open_db(&state)?;
    db::list_environments(&conn, application_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_environment_get(
    state: &AppState,
    id: String,
) -> OpsResult<Option<DeploymentEnvironment>> {
    let conn = open_db(&state)?;
    db::get_environment(&conn, &id).map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_environment_save(
    state: &AppState,
    environment: DeploymentEnvironment,
) -> OpsResult<DeploymentEnvironment> {
    let conn = open_db(&state)?;
    let mut environment = environment;
    stamp(
        &mut environment.id,
        &mut environment.created_at,
        &mut environment.updated_at,
    );
    validate::validate_environment(&environment).map_err(|error| error.to_string())?;
    require_application(&conn, &environment.application_id)?;
    // P5.0 一应用一台服务器：环境跟着应用走，避免出现"应用在 A、环境在 B"的
    // 悬空配置（多服务器映射留给后续阶段）。
    let application = db::get_application(&conn, &environment.application_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| OpsError::from("应用不存在，请先创建应用"))?;
    if application.server_id != environment.server_id {
        return Err(OpsError::from(
            "环境必须与应用在同一台服务器上（P5.0 暂不支持跨服务器环境）",
        ));
    }
    db::upsert_environment(&conn, &environment).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_environment_save",
        Some(&environment.server_id),
        None,
        &format!(
            "{{\"id\":\"{}\",\"name\":\"{}\"}}",
            environment.id, environment.name
        ),
    );
    Ok(environment)
}

pub async fn deployment_environment_delete(
    state: &AppState,
    id: String,
) -> OpsResult<DeploymentCascadeResult> {
    let conn = open_db(&state)?;
    let removed = db::delete_environment_cascade(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_environment_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(removed)
}

// -- 服务 -------------------------------------------------------------------

pub async fn deployment_service_unit_list(
    state: &AppState,
    application_id: Option<String>,
    environment_id: Option<String>,
) -> OpsResult<Vec<ServiceUnit>> {
    let conn = open_db(&state)?;
    db::list_service_units(&conn, application_id.as_deref(), environment_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_service_unit_get(
    state: &AppState,
    id: String,
) -> OpsResult<Option<ServiceUnit>> {
    let conn = open_db(&state)?;
    db::get_service_unit(&conn, &id).map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_service_unit_save(
    state: &AppState,
    unit: ServiceUnit,
) -> OpsResult<ServiceUnit> {
    let conn = open_db(&state)?;
    let mut unit = unit;
    stamp(&mut unit.id, &mut unit.created_at, &mut unit.updated_at);
    // 服务目录必须落在环境根目录内 —— 校验需要环境的 deploy_root。
    let environment = require_environment(&conn, &unit.environment_id)?;
    if environment.application_id != unit.application_id {
        return Err(OpsError::from("服务必须归属于该环境所在的应用"));
    }
    validate::validate_service_unit(&unit, Some(&environment.deploy_root))
        .map_err(|error| error.to_string())?;
    if let Some(artifact_id) = unit.artifact_id.as_deref() {
        if !artifact_id.trim().is_empty()
            && db::get_artifact(&conn, artifact_id)
                .map_err(|error| error.to_string())?
                .is_none()
        {
            return Err(OpsError::from("所选制品不存在，请重新选择"));
        }
    }
    db::upsert_service_unit(&conn, &unit).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_service_unit_save",
        Some(&environment.server_id),
        None,
        &format!("{{\"id\":\"{}\",\"name\":\"{}\"}}", unit.id, unit.name),
    );
    Ok(unit)
}

pub async fn deployment_service_unit_delete(state: &AppState, id: String) -> OpsResult<i64> {
    let conn = open_db(&state)?;
    let relations =
        db::delete_service_unit_cascade(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_service_unit_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\",\"relations_removed\":{relations}}}"),
    );
    Ok(relations)
}

/// 把 P3.8 的已确认项目关联到这个服务（`project_id` 可空 = 只记路径）。
pub async fn deployment_service_unit_link_project(
    state: &AppState,
    unit_id: String,
    project_id: Option<String>,
    project_path: String,
) -> OpsResult<ServiceUnit> {
    let conn = open_db(&state)?;
    let unit = db::get_service_unit(&conn, &unit_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| OpsError::from("服务不存在"))?;
    let path = project_path.trim();
    if path.is_empty() {
        return Err(OpsError::from("项目路径不能为空"));
    }
    let project_id = project_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty());
    db::link_service_confirmed_project(&conn, &unit_id, project_id.as_deref(), path)
        .map_err(|error| error.to_string())?;
    let updated = db::get_service_unit(&conn, &unit_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| OpsError::from("服务不存在"))?;
    record_audit(
        &state,
        "deployment_service_unit_link_project",
        None,
        None,
        &format!(
            "{{\"unit\":\"{}\",\"path\":\"{}\"}}",
            unit.name,
            path.replace('"', "")
        ),
    );
    Ok(updated)
}

pub async fn deployment_service_unit_unlink_project(
    state: &AppState,
    unit_id: String,
) -> OpsResult<ServiceUnit> {
    let conn = open_db(&state)?;
    db::unlink_service_confirmed_project(&conn, &unit_id).map_err(|error| error.to_string())?;
    let updated = db::get_service_unit(&conn, &unit_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| OpsError::from("服务不存在"))?;
    record_audit(
        &state,
        "deployment_service_unit_unlink_project",
        None,
        None,
        &format!("{{\"unit\":\"{}\"}}", updated.name),
    );
    Ok(updated)
}

/// 反查：某个已确认项目被哪些服务引用（项目视图里显示"已用于部署"）。
pub async fn deployment_service_units_for_project(
    state: &AppState,
    project_id: String,
) -> OpsResult<Vec<String>> {
    let conn = open_db(&state)?;
    db::service_units_for_confirmed_project(&conn, &project_id)
        .map_err(|error| OpsError::from(error.to_string()))
}

// -- 服务关系 ---------------------------------------------------------------

pub async fn deployment_service_relation_list(
    state: &AppState,
    application_id: Option<String>,
) -> OpsResult<Vec<ServiceRelation>> {
    let conn = open_db(&state)?;
    db::list_service_relations(&conn, application_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_service_relation_save(
    state: &AppState,
    relation: ServiceRelation,
) -> OpsResult<ServiceRelation> {
    let conn = open_db(&state)?;
    let mut relation = relation;
    stamp(
        &mut relation.id,
        &mut relation.created_at,
        &mut relation.updated_at,
    );
    validate::validate_relation(&relation).map_err(|error| error.to_string())?;
    // 两端必须是同一个应用里的服务 —— 跨应用依赖是另一回事，别混进来。
    for service_id in [&relation.from_service_id, &relation.to_service_id] {
        let unit = db::get_service_unit(&conn, service_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| OpsError::from("关系里引用的服务不存在"))?;
        if unit.application_id != relation.application_id {
            return Err(OpsError::from("只能连接同一个应用里的服务"));
        }
    }
    db::upsert_service_relation(&conn, &relation).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_service_relation_save",
        None,
        None,
        &format!("{{\"id\":\"{}\"}}", relation.id),
    );
    Ok(relation)
}

pub async fn deployment_service_relation_delete(state: &AppState, id: String) -> OpsResult<()> {
    let conn = open_db(&state)?;
    db::delete_service_relation(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_service_relation_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(())
}

// -- 容量画像 ---------------------------------------------------------------

pub async fn deployment_capacity_get(
    state: &AppState,
    environment_id: String,
) -> OpsResult<Option<CapacityProfile>> {
    let conn = open_db(&state)?;
    db::get_capacity_profile(&conn, &environment_id)
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_capacity_save(
    state: &AppState,
    profile: CapacityProfile,
) -> OpsResult<CapacityProfile> {
    let conn = open_db(&state)?;
    let mut profile = profile;
    stamp(
        &mut profile.id,
        &mut profile.created_at,
        &mut profile.updated_at,
    );
    validate::validate_capacity(&profile).map_err(|error| error.to_string())?;
    let environment = require_environment(&conn, &profile.environment_id)?;
    db::upsert_capacity_profile(&conn, &profile).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_capacity_save",
        Some(&environment.server_id),
        None,
        &format!(
            "{{\"environment\":\"{}\",\"basis\":\"{:?}\"}}",
            environment.name, profile.estimation_basis
        ),
    );
    Ok(profile)
}

// -- 域名绑定 ---------------------------------------------------------------

pub async fn deployment_domain_list(
    state: &AppState,
    environment_id: Option<String>,
) -> OpsResult<Vec<DomainBinding>> {
    let conn = open_db(&state)?;
    db::list_domain_bindings(&conn, environment_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_domain_save(
    state: &AppState,
    binding: DomainBinding,
) -> OpsResult<DomainBinding> {
    let conn = open_db(&state)?;
    let mut binding = binding;
    stamp(
        &mut binding.id,
        &mut binding.created_at,
        &mut binding.updated_at,
    );
    validate::validate_domain_binding(&binding, None).map_err(|error| error.to_string())?;
    require_environment(&conn, &binding.environment_id)?;
    if let Some(service_id) = binding.service_unit_id.as_deref() {
        if !service_id.trim().is_empty() {
            let unit = db::get_service_unit(&conn, service_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| OpsError::from("所选服务不存在"))?;
            if unit.environment_id != binding.environment_id {
                return Err(OpsError::from("域名绑定的服务必须属于同一个环境"));
            }
        }
    }
    db::upsert_domain_binding(&conn, &binding).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_domain_save",
        None,
        None,
        &format!(
            "{{\"id\":\"{}\",\"domain\":\"{}\"}}",
            binding.id, binding.domain
        ),
    );
    Ok(binding)
}

pub async fn deployment_domain_delete(state: &AppState, id: String) -> OpsResult<()> {
    let conn = open_db(&state)?;
    db::delete_domain_binding(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_domain_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(())
}

// -- 配置定义 ---------------------------------------------------------------

pub async fn deployment_config_list(
    state: &AppState,
    application_id: Option<String>,
) -> OpsResult<Vec<ConfigDefinition>> {
    let conn = open_db(&state)?;
    db::list_config_definitions(&conn, application_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_config_save(
    state: &AppState,
    config: ConfigDefinition,
) -> OpsResult<ConfigDefinition> {
    let conn = open_db(&state)?;
    let mut config = config;
    stamp(
        &mut config.id,
        &mut config.created_at,
        &mut config.updated_at,
    );
    validate::validate_config(&config).map_err(|error| error.to_string())?;
    require_application(&conn, &config.application_id)?;
    // 密钥类配置引用的 SecretRef 必须真实存在。
    if let (true, Some(reference)) = (config.secret, config.source_ref.as_deref()) {
        if db::get_secret_ref(&conn, reference)
            .map_err(|error| error.to_string())?
            .is_none()
        {
            return Err(OpsError::from("所引用的密钥不存在，请先在密钥列表里创建"));
        }
    }
    db::upsert_config_definition(&conn, &config).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_config_save",
        None,
        None,
        &format!("{{\"id\":\"{}\",\"key\":\"{}\"}}", config.id, config.key),
    );
    Ok(config)
}

pub async fn deployment_config_delete(state: &AppState, id: String) -> OpsResult<()> {
    let conn = open_db(&state)?;
    db::delete_config_definition(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_config_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(())
}

// -- 密钥引用 ---------------------------------------------------------------

pub async fn deployment_secret_list(
    state: &AppState,
    application_id: Option<String>,
) -> OpsResult<Vec<SecretRef>> {
    let conn = open_db(&state)?;
    db::list_secret_refs(&conn, application_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

/// 保存密钥**引用**。这里从不接收、也不存密钥本体：
/// Keyring 方式只记账户名（明文用 `credential_save` 那套写进系统 Keyring），
/// 运行时文件方式只记路径模板。
pub async fn deployment_secret_save(
    state: &AppState,
    reference: SecretRef,
) -> OpsResult<SecretRef> {
    let conn = open_db(&state)?;
    let mut reference = reference;
    stamp(
        &mut reference.id,
        &mut reference.created_at,
        &mut reference.updated_at,
    );
    validate::validate_secret_ref(&reference).map_err(|error| error.to_string())?;
    if let Some(application_id) = reference.application_id.as_deref() {
        if !application_id.trim().is_empty() {
            require_application(&conn, application_id)?;
        }
    }
    db::upsert_secret_ref(&conn, &reference).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_secret_save",
        None,
        None,
        &format!(
            "{{\"id\":\"{}\",\"name\":\"{}\",\"store\":\"{:?}\"}}",
            reference.id, reference.name, reference.store_kind
        ),
    );
    Ok(reference)
}

pub async fn deployment_secret_delete(state: &AppState, id: String) -> OpsResult<()> {
    let conn = open_db(&state)?;
    db::delete_secret_ref(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_secret_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(())
}

// -- 制品元数据 -------------------------------------------------------------

pub async fn deployment_artifact_list(
    state: &AppState,
    application_id: Option<String>,
    service_unit_id: Option<String>,
) -> OpsResult<Vec<ArtifactRecord>> {
    let conn = open_db(&state)?;
    db::list_artifacts(&conn, application_id.as_deref(), service_unit_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_artifact_save(
    state: &AppState,
    artifact: ArtifactRecord,
) -> OpsResult<ArtifactRecord> {
    let conn = open_db(&state)?;
    let mut artifact = artifact;
    stamp(
        &mut artifact.id,
        &mut artifact.created_at,
        &mut artifact.updated_at,
    );
    validate::validate_artifact(&artifact).map_err(|error| error.to_string())?;
    require_application(&conn, &artifact.application_id)?;
    db::upsert_artifact(&conn, &artifact).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_artifact_save",
        None,
        None,
        &format!(
            "{{\"id\":\"{}\",\"kind\":\"{:?}\"}}",
            artifact.id, artifact.kind
        ),
    );
    Ok(artifact)
}

pub async fn deployment_artifact_delete(state: &AppState, id: String) -> OpsResult<()> {
    let conn = open_db(&state)?;
    db::delete_artifact(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_artifact_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(())
}

// -- 方案（图） -------------------------------------------------------------

pub async fn deployment_plan_list(
    state: &AppState,
    application_id: Option<String>,
    environment_id: Option<String>,
) -> OpsResult<Vec<DeploymentPlan>> {
    let conn = open_db(&state)?;
    db::list_plans(&conn, application_id.as_deref(), environment_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_plan_get(
    state: &AppState,
    id: String,
) -> OpsResult<Option<DeploymentPlanGraph>> {
    let conn = open_db(&state)?;
    db::get_plan_graph(&conn, &id).map_err(|error| OpsError::from(error.to_string()))
}

/// 保存整个方案图。校验顺序：实体合法性 → 图合法性（唯一 key / 无自环 /
/// 无重复边 / 无环 / 风险与审批不可下调）→ 事务写入。
pub async fn deployment_plan_save(
    state: &AppState,
    graph: DeploymentPlanGraph,
) -> OpsResult<DeploymentPlanGraph> {
    let conn = open_db(&state)?;
    let mut graph = graph;
    stamp(
        &mut graph.plan.id,
        &mut graph.plan.created_at,
        &mut graph.plan.updated_at,
    );
    for node in graph.nodes.iter_mut() {
        let mut id = node.id.clone();
        let mut created_at = node.created_at;
        let mut updated_at = node.updated_at;
        stamp(&mut id, &mut created_at, &mut updated_at);
        node.id = id;
        node.created_at = created_at;
        node.updated_at = updated_at;
        node.plan_id = graph.plan.id.clone();
    }
    for edge in graph.edges.iter_mut() {
        if edge.id.trim().is_empty() {
            edge.id = uuid::Uuid::new_v4().to_string();
        }
        if edge.created_at <= 0 {
            edge.created_at = db::AppDb::now();
        }
        edge.plan_id = graph.plan.id.clone();
    }

    let environment = require_environment(&conn, &graph.plan.environment_id)?;
    if environment.application_id != graph.plan.application_id {
        return Err(OpsError::from("方案必须归属于该环境的所在应用"));
    }
    for node in &graph.nodes {
        if let Some(service_id) = node.service_unit_id.as_deref() {
            if !service_id.trim().is_empty() {
                let unit = db::get_service_unit(&conn, service_id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("节点 {} 引用的服务不存在", node.node_key))?;
                if unit.environment_id != graph.plan.environment_id {
                    return Err(format!("节点 {} 引用的服务不属于该环境", node.node_key).into());
                }
            }
        }
    }
    validate::validate_plan_graph(&graph).map_err(|error| error.to_string())?;
    db::upsert_plan_graph(&conn, &graph).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_plan_save",
        Some(&environment.server_id),
        None,
        &format!(
            "{{\"id\":\"{}\",\"name\":\"{}\",\"version\":{},\"nodes\":{},\"edges\":{}}}",
            graph.plan.id,
            graph.plan.name,
            graph.plan.version,
            graph.nodes.len(),
            graph.edges.len()
        ),
    );
    db::get_plan_graph(&conn, &graph.plan.id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| OpsError::from("方案保存后读取失败"))
}

pub async fn deployment_plan_delete(state: &AppState, id: String) -> OpsResult<i64> {
    let conn = open_db(&state)?;
    let runs = db::delete_plan_cascade(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_plan_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\",\"runs_removed\":{runs}}}"),
    );
    Ok(runs)
}

// -- 运行（只读：P5.0 不执行部署） -------------------------------------------

pub async fn deployment_run_list(
    state: &AppState,
    application_id: Option<String>,
    plan_id: Option<String>,
    limit: Option<u32>,
) -> OpsResult<Vec<DeploymentRun>> {
    let conn = open_db(&state)?;
    db::list_runs(
        &conn,
        application_id.as_deref(),
        plan_id.as_deref(),
        limit.unwrap_or(50).min(500) as i64,
    )
    .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_run_get(
    state: &AppState,
    id: String,
) -> OpsResult<Option<DeploymentRunDetail>> {
    let conn = open_db(&state)?;
    let Some(run) = db::get_run(&conn, &id).map_err(|error| error.to_string())? else {
        return Ok(None);
    };
    let nodes = db::list_run_nodes(&conn, &id).map_err(|error| error.to_string())?;
    Ok(Some(DeploymentRunDetail { run, nodes }))
}

// -- 版本 -------------------------------------------------------------------

pub async fn deployment_release_list(
    state: &AppState,
    environment_id: Option<String>,
    service_unit_id: Option<String>,
) -> OpsResult<Vec<ReleaseRecord>> {
    let conn = open_db(&state)?;
    db::list_releases(&conn, environment_id.as_deref(), service_unit_id.as_deref())
        .map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_release_get(
    state: &AppState,
    id: String,
) -> OpsResult<Option<ReleaseRecord>> {
    let conn = open_db(&state)?;
    db::get_release(&conn, &id).map_err(|error| OpsError::from(error.to_string()))
}

pub async fn deployment_release_save(
    state: &AppState,
    release: ReleaseRecord,
) -> OpsResult<ReleaseRecord> {
    let conn = open_db(&state)?;
    let mut release = release;
    stamp(
        &mut release.id,
        &mut release.created_at,
        &mut release.updated_at,
    );
    validate::validate_release(&release).map_err(|error| error.to_string())?;
    require_environment(&conn, &release.environment_id)?;
    db::upsert_release(&conn, &release).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_release_save",
        None,
        None,
        &format!(
            "{{\"id\":\"{}\",\"version\":\"{}\",\"active\":{}}}",
            release.id, release.version_label, release.is_active
        ),
    );
    Ok(release)
}

pub async fn deployment_release_delete(state: &AppState, id: String) -> OpsResult<()> {
    let conn = open_db(&state)?;
    db::delete_release(&conn, &id).map_err(|error| error.to_string())?;
    record_audit(
        &state,
        "deployment_release_delete",
        None,
        None,
        &format!("{{\"id\":\"{id}\"}}"),
    );
    Ok(())
}

pub async fn deployment_release_active(
    state: &AppState,
    service_unit_id: String,
) -> OpsResult<Option<ReleaseRecord>> {
    let conn = open_db(&state)?;
    db::active_release(&conn, &service_unit_id).map_err(|error| OpsError::from(error.to_string()))
}

mod artifacts;
pub use artifacts::*;
