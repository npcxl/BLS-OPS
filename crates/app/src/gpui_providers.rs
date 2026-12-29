//! Model provider management actions for the settings overlay.

use gpui::{Context, Window};
use rust_ops_common::events::NoticeLevel;
use rust_ops_common::ids::ProviderId;
use rust_ops_common::secrets;
use rust_ops_storage::{AiProviderRecord, Store};

use crate::gpui_app::{run_background, DesktopApp};

impl DesktopApp {
    fn fill_provider_form(
        &mut self,
        record: &AiProviderRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form_name.update(cx, |input, cx| {
            input.set_text(record.name.clone(), window, cx)
        });
        self.form_base_url.update(cx, |input, cx| {
            input.set_text(record.base_url.clone(), window, cx)
        });
        self.form_model.update(cx, |input, cx| {
            input.set_text(record.model.clone(), window, cx)
        });
        self.form_api_key
            .update(cx, |input, cx| input.clear(window, cx));
    }

    pub(crate) fn edit_provider(
        &mut self,
        id: ProviderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(record) = self.providers.iter().find(|item| item.id == id).cloned() {
            self.editing_provider = Some(id);
            self.pending_delete_provider = None;
            self.fill_provider_form(&record, window, cx);
            self.provider_error = None;
            self.provider_notice = None;
        }
        cx.notify();
    }

    pub(crate) fn reset_provider_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_provider = None;
        self.provider_error = None;
        self.provider_notice = None;
        self.form_name
            .update(cx, |input, cx| input.clear(window, cx));
        self.form_base_url
            .update(cx, |input, cx| input.clear(window, cx));
        self.form_model
            .update(cx, |input, cx| input.clear(window, cx));
        self.form_api_key
            .update(cx, |input, cx| input.clear(window, cx));
        cx.notify();
    }

    pub(crate) fn save_provider(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        let name = self.form_name.read(cx).text();
        let base_url_input = self.form_base_url.read(cx).text();
        let model = self.form_model.read(cx).text();
        let api_key = self.form_api_key.read(cx).text();
        if name.trim().is_empty() {
            self.provider_error = Some(
                lang.pick("提供商名称不能为空", "Provider name cannot be empty")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        if model.trim().is_empty() {
            self.provider_error = Some(
                lang.pick("模型名不能为空", "Model name cannot be empty")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        let existing = self
            .editing_provider
            .and_then(|id| self.providers.iter().find(|item| item.id == id).cloned());
        let allow_insecure = existing
            .as_ref()
            .map(|record| record.base_url.starts_with("http://"))
            .unwrap_or(false)
            || base_url_input.trim().starts_with("http://");
        let base_url = match rust_ops_ai::validate_base_url(&base_url_input, allow_insecure) {
            Ok(url) => url,
            Err(error) => {
                self.provider_error = Some(error.user_message());
                cx.notify();
                return;
            }
        };
        let id = existing
            .as_ref()
            .map(|record| record.id)
            .unwrap_or_else(ProviderId::new);
        let account = secrets::provider_account(&id.to_string());
        let trimmed_key = api_key.trim().to_owned();
        let api_key_ref = if trimmed_key.is_empty() {
            existing
                .as_ref()
                .filter(|record| {
                    record.base_url.trim_end_matches('/') == base_url.trim_end_matches('/')
                })
                .and_then(|record| record.api_key_ref.clone())
        } else {
            Some(account.clone())
        };
        if api_key_ref.is_none() {
            self.provider_error = Some(
                lang.pick("请填写 API Key", "Please enter an API key")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        let now = Store::now();
        let is_default = existing
            .as_ref()
            .map(|record| record.is_default)
            .unwrap_or(true)
            || self.providers.is_empty();
        let record = AiProviderRecord {
            id,
            name: name.trim().to_owned(),
            base_url,
            model: model.trim().to_owned(),
            api_key_ref,
            allow_insecure_http: allow_insecure,
            enabled: true,
            is_default,
            created_at: existing
                .as_ref()
                .map(|record| record.created_at)
                .unwrap_or(now),
            updated_at: now,
        };
        self.provider_error = None;
        self.provider_notice = Some(
            lang.pick("正在后台保存模型提供商…", "Saving provider in background…")
                .to_owned(),
        );
        let store = self.store.clone();
        let key_error_prefix = format!(
            "{}: ",
            lang.pick("保存 API Key 失败", "Failed to save API key")
        );
        let save_error_prefix = format!(
            "{}: ",
            lang.pick("保存模型提供商失败", "Failed to save provider")
        );
        let wrote_secret = !trimmed_key.is_empty();
        let saved_notice = lang
            .pick("模型提供商已保存", "Model provider saved")
            .to_owned();
        run_background(
            cx,
            async move {
                if !trimmed_key.is_empty() {
                    let trimmed_key =
                        crate::opskey::form_secret(trimmed_key).map_err(|e| e.to_string())?;
                    secrets::save_secret(&account, &trimmed_key)
                        .map_err(|error| format!("{key_error_prefix}{error}"))?;
                }
                let saved = store
                    .save_provider(&record)
                    .map_err(|error| format!("{save_error_prefix}{error}"))?;
                if is_default {
                    let _ = store.set_default_provider(saved.id);
                }
                let providers = store
                    .list_providers()
                    .map_err(|error| format!("{save_error_prefix}{error}"))?;
                let default_provider = store.default_provider().unwrap_or_else(|error| {
                    log::error!("读取默认模型失败: {error}");
                    None
                });
                Ok::<
                    (
                        AiProviderRecord,
                        Vec<AiProviderRecord>,
                        Option<AiProviderRecord>,
                    ),
                    String,
                >((saved, providers, default_provider))
            },
            move |app, result, cx| match result {
                Ok((saved, providers, default_provider)) => {
                    app.editing_provider = None;
                    app.provider_error = None;
                    if wrote_secret {
                        app.opskey_notice("模型 API Key", "Model API key");
                    }
                    app.provider_notice = Some(saved_notice.clone());
                    app.providers = providers;
                    app.default_provider = default_provider;
                    app.form_name.update(cx, |input, cx| input.reset_text(cx));
                    app.form_base_url
                        .update(cx, |input, cx| input.reset_text(cx));
                    app.form_model.update(cx, |input, cx| input.reset_text(cx));
                    app.form_api_key
                        .update(cx, |input, cx| input.reset_text(cx));
                    log::info!("模型提供商已保存: {} ({})", saved.name, saved.model);
                }
                Err(error) => {
                    app.provider_notice = None;
                    app.provider_error = Some(error);
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn request_delete_provider(&mut self, id: ProviderId, cx: &mut Context<Self>) {
        self.pending_delete_provider = Some(id);
        self.provider_error = None;
        self.provider_notice = None;
        cx.notify();
    }

    pub(crate) fn cancel_delete_provider(&mut self, cx: &mut Context<Self>) {
        self.pending_delete_provider = None;
        cx.notify();
    }

    pub(crate) fn confirm_delete_provider(
        &mut self,
        id: ProviderId,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang();
        let store = self.store.clone();
        let record = self.providers.iter().find(|item| item.id == id).cloned();
        let delete_error_prefix = format!(
            "{}: ",
            lang.pick("删除模型提供商失败", "Failed to delete provider")
        );
        let deleted_notice = lang
            .pick("模型提供商已删除", "Model provider deleted")
            .to_owned();
        let missing_notice = lang
            .pick("提供商不存在", "Provider does not exist")
            .to_owned();
        run_background(
            cx,
            async move {
                let existed = store
                    .delete_provider(id)
                    .map_err(|error| format!("{delete_error_prefix}{error}"))?;
                if existed {
                    if let Some(record) = record {
                        if let Err(error) = secrets::delete_secret(&record.keyring_account()) {
                            log::warn!("删除凭据条目失败（可能不存在）: {error}");
                        }
                    }
                }
                let providers = store
                    .list_providers()
                    .map_err(|error| format!("{delete_error_prefix}{error}"))?;
                let default_provider = store.default_provider().unwrap_or_else(|error| {
                    log::error!("读取默认模型失败: {error}");
                    None
                });
                Ok::<(bool, Vec<AiProviderRecord>, Option<AiProviderRecord>), String>((
                    existed,
                    providers,
                    default_provider,
                ))
            },
            move |app, result, cx| {
                app.pending_delete_provider = None;
                match result {
                    Ok((true, providers, default_provider)) => {
                        if app.editing_provider == Some(id) {
                            app.editing_provider = None;
                            app.form_name.update(cx, |input, cx| input.reset_text(cx));
                            app.form_base_url
                                .update(cx, |input, cx| input.reset_text(cx));
                            app.form_model.update(cx, |input, cx| input.reset_text(cx));
                            app.form_api_key
                                .update(cx, |input, cx| input.reset_text(cx));
                        }
                        app.providers = providers;
                        app.default_provider = default_provider;
                        app.provider_error = None;
                        app.provider_notice = Some(deleted_notice.clone());
                    }
                    Ok((false, providers, default_provider)) => {
                        app.providers = providers;
                        app.default_provider = default_provider;
                        app.provider_notice = None;
                        app.provider_error = Some(missing_notice.clone());
                    }
                    Err(error) => {
                        app.provider_notice = None;
                        app.provider_error = Some(error);
                    }
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn set_default_provider(&mut self, id: ProviderId, cx: &mut Context<Self>) {
        let lang = self.lang();
        let store = self.store.clone();
        run_background(
            cx,
            async move {
                anyhow::ensure!(
                    store.set_default_provider(id)?,
                    "{}",
                    lang.pick("提供商不存在或已停用", "Provider missing or disabled")
                );
                Ok::<_, anyhow::Error>((store.list_providers()?, store.default_provider()?))
            },
            move |app, result, cx| {
                match result {
                    Ok((providers, default)) => {
                        app.providers = providers;
                        app.default_provider = default;
                        app.provider_notice = Some(
                            lang.pick("已设为默认提供商", "Default provider set")
                                .to_owned(),
                        );
                        app.provider_error = None;
                    }
                    Err(e) => {
                        app.provider_error = Some(e.to_string());
                        app.notify_error(e.to_string());
                    }
                }
                cx.notify();
            },
        );
    }

    pub(crate) fn test_provider(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang();
        let base_url_input = self.form_base_url.read(cx).text();
        let model = self.form_model.read(cx).text();
        let plain_key = self.form_api_key.read(cx).text();
        if model.trim().is_empty() {
            self.provider_error = Some(
                lang.pick("模型名不能为空", "Model name cannot be empty")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        let allow_insecure = base_url_input.trim().starts_with("http://");
        let base_url = match rust_ops_ai::validate_base_url(&base_url_input, allow_insecure) {
            Ok(url) => url,
            Err(error) => {
                self.provider_error = Some(error.user_message());
                cx.notify();
                return;
            }
        };
        let saved_account = if plain_key.trim().is_empty() {
            self.editing_provider
                .and_then(|id| self.providers.iter().find(|item| item.id == id))
                .filter(|record| {
                    record.base_url.trim_end_matches('/') == base_url.trim_end_matches('/')
                })
                .filter(|record| record.api_key_ref.is_some())
                .cloned()
        } else {
            None
        };
        if plain_key.trim().is_empty() && saved_account.is_none() {
            self.provider_error = Some(
                lang.pick(
                    "测试连接前请填写 API Key",
                    "Enter an API key before testing the connection",
                )
                .to_owned(),
            );
            cx.notify();
            return;
        }
        self.provider_error = None;
        self.provider_notice = Some(
            lang.pick(
                "连接测试已启动，结果会显示在通知中",
                "Connection test started; results appear in notices",
            )
            .to_owned(),
        );
        let model = model.trim().to_owned();
        let plain_key = plain_key.trim().to_owned();
        self.remember_form_value(&plain_key, rust_ops_common::opskey::Kind::Token, cx);
        let result = self.runtime.scheduler().spawn(
            lang.pick("测试模型连接", "Test model connection")
                .to_owned(),
            move |ctx| async move {
                let api_key = if !plain_key.is_empty() {
                    tokio::task::spawn_blocking(move || crate::opskey::form_secret(plain_key))
                        .await??
                } else {
                    let account =
                        saved_account.ok_or_else(|| anyhow::anyhow!("请先配置 API Key"))?;
                    tokio::task::spawn_blocking(move || crate::legacy::provider_key(&account))
                        .await
                        .map_err(|error| anyhow::anyhow!("读取 API Key 失败：{error}"))?
                        .map_err(|error| anyhow::anyhow!("读取 API Key 失败：{error}"))?
                };
                let client = rust_ops_ai::OpenAiClient::new(rust_ops_ai::AiClientConfig {
                    base_url,
                    model,
                    api_key,
                    allow_insecure_http: allow_insecure,
                    timeout_seconds: 30,
                })
                .map_err(|error| anyhow::anyhow!(error.user_message()))?;
                let models = client
                    .list_models(&ctx.cancellation_token())
                    .await
                    .map_err(|error| anyhow::anyhow!(error.user_message()))?;
                ctx.notice(
                    NoticeLevel::Success,
                    lang.pick(
                        "模型连接成功，可用模型",
                        "Model connection succeeded, available models",
                    )
                    .to_owned()
                        + &format!(": {}", models.len()),
                );
                Ok(())
            },
        );
        if let Err(error) = result {
            self.provider_error = Some(format!(
                "{}: {error}",
                lang.pick("无法启动连接测试", "Failed to start connection test")
            ));
            self.provider_notice = None;
        }
        cx.notify();
    }
}
