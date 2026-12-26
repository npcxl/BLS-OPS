#[tauri::command]
pub async fn ai_chat_agent(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
    session_id: String,
    messages: Vec<ops_core::commands::AgentTurn>,
    max_rounds: Option<u32>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::AgentReply> {
    ops_core::commands::ai_chat_agent(state.inner(), task_id, session_id, messages, max_rounds)
        .await
}
