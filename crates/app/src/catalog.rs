//! Provider selection. Cache successful replies by account and endpoint only.
use crate::gpui_app::{DesktopApp, SettingsTab};
use anyhow::{ensure, Result};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight};
use rust_ops_ai::{AiClientConfig, OpenAiClient};
use rust_ops_common::ids::ProviderId;
use rust_ops_storage::{AiProviderRecord, Store};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    widgets::{button, icon_button, ButtonKind},
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

#[derive(Deserialize)]
struct Preset {
    name: String,
    url: String,
    models: Vec<String>,
}
fn presets() -> &'static [Preset] {
    static LIST: OnceLock<Vec<Preset>> = OnceLock::new();
    LIST.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/providers.json"))
            .expect("bundled model catalog")
    })
}

#[derive(Default)]
pub struct Catalog {
    active: Option<ProviderId>,
    cache: HashMap<ProviderId, (String, Vec<String>)>,
    pending: HashSet<ProviderId>,
    errors: HashMap<ProviderId, String>,
}
impl Catalog {
    pub(crate) fn models(&self, p: &AiProviderRecord) -> Vec<String> {
        if let Some((url, models)) = self.cache.get(&p.id) {
            if url == &p.base_url && !models.is_empty() {
                return models.clone();
            }
        }
        let mut out = vec![p.model.clone()];
        if let Some(seed) = presets()
            .iter()
            .find(|s| s.url == p.base_url.trim_end_matches('/'))
        {
            out.extend(seed.models.iter().filter(|m| *m != &p.model).cloned());
        }
        out
    }
}
fn saved(store: &Store, p: &AiProviderRecord) -> Result<Option<(i64, Vec<String>)>> {
    let db = store.open()?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS provider_catalog(provider TEXT PRIMARY KEY,url TEXT NOT NULL,at INTEGER NOT NULL,models TEXT NOT NULL)")?;
    use rusqlite::OptionalExtension;
    let result = db
        .query_row(
            "SELECT at,models FROM provider_catalog WHERE provider=? AND url=?",
            rusqlite::params![p.id.to_string(), p.base_url],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    Ok(result.and_then(|(at, json)| serde_json::from_str(&json).ok().map(|v| (at, v))))
}
async fn download(store: Store, p: AiProviderRecord) -> Result<Vec<String>> {
    let key_source = p.clone();
    let api_key = tokio::task::spawn_blocking(move || crate::legacy::provider_key(&key_source))
        .await?
        .map_err(anyhow::Error::msg)?;
    let client = OpenAiClient::new(AiClientConfig {
        api_key,
        base_url: p.base_url.clone(),
        model: p.model.clone(),
        allow_insecure_http: p.allow_insecure_http,
        timeout_seconds: 15,
    })?;
    let mut models = client
        .list_models(&Default::default())
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.user_message()))?;
    let mut seen = HashSet::new();
    models.retain(|m| {
        !m.trim().is_empty()
            && m.len() <= 256
            && !m.chars().any(char::is_control)
            && seen.insert(m.clone())
    });
    ensure!(!models.is_empty(), "未返回可用模型，保留原列表");
    let db = store.open()?;
    db.execute("INSERT OR REPLACE INTO provider_catalog(provider,url,at,models) SELECT id,base_url,?,? FROM ai_providers WHERE id=? AND base_url=?",
        rusqlite::params![chrono::Utc::now().timestamp(),serde_json::to_string(&models)?,p.id.to_string(),p.base_url])?;
    Ok(models)
}
impl DesktopApp {
    pub(crate) fn provider_presets(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(presets().iter().enumerate().map(|(i, preset)| {
                button(&p, ButtonKind::Secondary)
                    .id(("preset", i))
                    .child(crate::brands::ai(&p, &preset.url, "", 20.))
                    .child(preset.name.clone())
                    .tooltip(crate::gpui_chrome::hint(&p, &preset.url))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.reset_provider_form(w, cx);
                        for (input, val) in [
                            (&a.form_name, preset.name.clone()),
                            (&a.form_base_url, preset.url.clone()),
                            (
                                &a.form_model,
                                preset.models.first().cloned().unwrap_or_default(),
                            ),
                        ] {
                            input.update(cx, |i, cx| i.set_text(val, w, cx))
                        }
                        w.focus(&a.form_api_key.read(cx).focus_handle_clone(), cx);
                        cx.notify();
                    }))
            }))
            .child(
                div()
                    .w_full()
                    .text_size(p.text(11.))
                    .text_color(p.fg_muted)
                    .child(l.pick(
                        "选择预设后填写 API Key，保存后可从对话里获取服务商的模型列表。",
                        "Choose a preset and save a key to fetch models.",
                    )),
            )
            .into_any_element()
    }
    pub(crate) fn open_catalog(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self
            .chat_provider()
            .as_ref()
            .map(|p| p.id)
            .or_else(|| self.providers.iter().find(|p| p.enabled).map(|p| p.id))
        {
            self.fetch_models(id, false, cx)
        }
    }
    fn fetch_models(&mut self, id: ProviderId, force: bool, cx: &mut Context<Self>) {
        let Some(record) = self
            .providers
            .iter()
            .find(|p| p.id == id && p.enabled)
            .cloned()
        else {
            return;
        };
        let catalog = &mut self.workspace.native.catalog;
        catalog.active = Some(id);
        cx.notify();
        if !catalog.pending.insert(id) {
            return;
        }
        catalog.errors.remove(&id);
        let store = self.store.clone();
        let Some(rt) = self.runtime.handle() else {
            catalog.pending.remove(&id);
            return;
        };
        cx.spawn(async move |weak, cx| {
            let p = record.clone();
            let db = store.clone();
            let cached = rt.spawn_blocking(move || saved(&db, &p)).await;
            let mut fresh = false;
            if let Ok(Ok(Some((at, models)))) = cached {
                fresh = !force && (0..900).contains(&(chrono::Utc::now().timestamp() - at));
                let _ = weak.update(cx, |a, cx| {
                    let c = &mut a.workspace.native.catalog;
                    c.cache.insert(id, (record.base_url.clone(), models));
                    if fresh {
                        c.pending.remove(&id);
                    }
                    cx.notify();
                });
            }
            if fresh {
                return;
            }
            if !force {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(650))
                    .await;
                if !weak
                    .update(cx, |a, _| {
                        let c = &mut a.workspace.native.catalog;
                        if c.active != Some(id)
                            || a.workspace.picker != Some(crate::gpui_picker::Picker::Models)
                        {
                            c.pending.remove(&id);
                            return false;
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    return;
                }
            }
            let url = record.base_url.clone();
            let result = rt
                .spawn(download(store, record))
                .await
                .map_err(anyhow::Error::from)
                .and_then(|v| v);
            let _ = weak.update(cx, |a, cx| {
                let c = &mut a.workspace.native.catalog;
                c.pending.remove(&id);
                match result {
                    Ok(list) => {
                        c.cache.insert(id, (url, list));
                    }
                    Err(e) => {
                        c.errors.insert(id, e.to_string());
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(crate) fn submit_model(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(v) = self
            .providers
            .iter()
            .find(|p| p.enabled && Some(p.id) == self.workspace.native.catalog.active)
        else {
            return;
        };
        let input = self.workspace.input.read(cx).text().trim().to_owned();
        if input.is_empty() {
            return;
        }
        let rows = self.workspace.native.catalog.models(v);
        let exact = rows.iter().find(|m| **m == input);
        let matches = rows
            .iter()
            .filter(|m| m.to_lowercase().contains(&input.to_lowercase()))
            .collect::<Vec<_>>();
        let model = if let Some(exact) = exact {
            exact.clone()
        } else {
            match matches.as_slice() {
                [one] => (*one).clone(),
                [] if crate::conversation_model::valid_model(&input) => input,
                _ => return,
            }
        };
        self.use_model(v.id, model, cx);
        self.close_picker(w, cx);
    }
    pub(crate) fn model_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let c = &self.workspace.native.catalog;
        let current = self.chat_provider();
        let l = self.lang();
        let mut left = div()
            .id("provider-list")
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .w(px(204.))
            .flex_none()
            .h_full()
            .gap(px(4.))
            .pr(px(9.))
            .border_r_1()
            .border_color(p.hairline);
        for provider in self.providers.iter().filter(|s| s.enabled) {
            let id = provider.id;
            left = left.child(
                div()
                    .id(format!("choose-{id}"))
                    .flex_none()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .p(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .when(c.active == Some(id), |el| el.bg(p.active))
                    .hover(move |s| s.bg(p.hover))
                    .child(crate::brands::ai(&p, &provider.base_url, "", 32.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(provider.name.clone()),
                            )
                            .child(
                                div()
                                    .text_color(p.fg_muted)
                                    .text_size(p.text(11.))
                                    .truncate()
                                    .child(crate::brands::model_label(&provider.model)),
                            ),
                    )
                    .child(Icon::Next.tinted(12., p.fg_subtle))
                    .on_hover(cx.listener(move |a, over: &bool, _, cx| {
                        if *over && a.workspace.native.catalog.active != Some(id) {
                            a.fetch_models(id, false, cx)
                        }
                    }))
                    .on_click(
                        cx.listener(move |a, _: &ClickEvent, _, cx| a.fetch_models(id, false, cx)),
                    ),
            )
        }
        let mut right = div().flex().flex_col().flex_1().min_w(px(0.)).gap(px(9.));
        if let Some(v) = self.providers.iter().find(|v| Some(v.id) == c.active) {
            let id = v.id;
            let raw = self.workspace.input.read(cx).text().trim().to_owned();
            let q = raw.to_lowercase();
            let mut items = div()
                .id(format!("models-{id}"))
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .gap(px(2.))
                .overflow_y_scroll();
            let mut rows = c.models(v);
            if !q.is_empty() {
                rows.retain(|m| m.to_lowercase().contains(&q))
            }
            if rows.is_empty() && crate::conversation_model::valid_model(&raw) {
                items = items.child(
                    button(&p, ButtonKind::Secondary)
                        .id("custom-model")
                        .child(div().truncate().child(format!(
                            "{} {raw}",
                            l.pick("使用自定义型号", "Use model ID")
                        )))
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.use_model(id, raw.clone(), cx);
                            a.close_picker(w, cx);
                        })),
                );
            } else if rows.is_empty() {
                items = items.child(
                    div()
                        .text_color(p.fg_muted)
                        .child(l.pick("没有匹配的型号", "No matching model")),
                );
            }
            for (i, m) in rows.into_iter().enumerate() {
                let selected = current.as_ref().is_some_and(|p| p.id == id && p.model == m);
                items = items.child(
                    div()
                        .id(("model", i))
                        .h(px(36.))
                        .px(px(9.))
                        .rounded(px(8.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .when(selected, |b| b.bg(p.active))
                        .hover(move |s| s.bg(p.hover))
                        .gap(px(7.))
                        .child(crate::brands::ai(&p, &v.base_url, &m, 24.))
                        .tooltip(crate::gpui_chrome::hint(&p, &m))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .child(crate::brands::model_label(&m)),
                        )
                        .when(selected, |b| b.child("✓"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.close_picker(w, cx);
                            a.use_model(id, m.clone(), cx)
                        })),
                )
            }
            right = right
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(7.))
                        .child(crate::brands::ai(&p, &v.base_url, "", 28.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .child(v.name.clone()),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("refresh-models")
                                .child(if c.pending.contains(&id) {
                                    "获取中…"
                                } else {
                                    "获取列表"
                                })
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.fetch_models(id, true, cx)
                                })),
                        ),
                )
                .child(
                    div()
                        .p(px(7.))
                        .rounded_md()
                        .bg(p.hover)
                        .child(self.workspace.input.clone()),
                )
                .when_some(c.errors.get(&id), |b, err| {
                    b.child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.warning)
                            .child(err.clone()),
                    )
                })
                .child(items);
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("model-shade")
                    .absolute()
                    .inset_0()
                    .bg(p.overlay)
                    .occlude()
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.close_picker(w, cx))),
            )
            .child(
                div()
                    .occlude()
                    .w(px(660.))
                    .h(px(420.))
                    .bg(p.content)
                    .rounded(px(16.))
                    .p(px(16.))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(l.pick("当前对话", "Current chat"))
                            .child(
                                button(&p, ButtonKind::Ghost)
                                    .id("model-default")
                                    .child(if self.chat_choice().is_some() {
                                        l.pick("恢复默认模型", "Use default")
                                    } else {
                                        l.pick("✓ 跟随默认模型", "✓ Using default")
                                    })
                                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                        a.follow_default_model(cx);
                                        a.close_picker(w, cx)
                                    })),
                            )
                            .child(
                                button(&p, ButtonKind::Secondary)
                                    .id("preset-manage")
                                    .child("预设与管理")
                                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                        a.close_picker(w, cx);
                                        a.open_settings(SettingsTab::Model, cx)
                                    })),
                            )
                            .child(
                                icon_button(&p)
                                    .id("close-models")
                                    .motion_icon(Icon::Close, 14., p.icon())
                                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                        a.close_picker(w, cx)
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.))
                            .flex()
                            .gap(px(12.))
                            .child(left)
                            .child(right),
                    ),
            )
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preset_integrity() {
        assert!(presets().len() >= 15);
        for p in presets() {
            assert!(p.url.starts_with("https://"));
            assert!(!p.name.is_empty());
        }
    }
}
