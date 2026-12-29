//! The entire model control opens the same picker, including its compact icon.
use super::*;
use crate::gpui_chrome::hint;
use gpui::{Div, Stateful};
use rust_ops_ui::theme::OpsPalette;

impl DesktopApp {
    fn pick_model(&mut self, _: &ClickEvent, w: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.workspace.menu = None;
        if self.providers.iter().any(|v| v.enabled) {
            self.open_picker(Picker::Models, w, cx);
        } else {
            self.open_settings(crate::gpui_app::SettingsTab::Model, cx);
        }
    }

    pub(crate) fn model_control(
        &self,
        p: &OpsPalette,
        available: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let l = self.lang();
        let provider = self.chat_provider();
        let label = provider
            .as_ref()
            .map(|v| crate::brands::model_label(&v.model))
            .unwrap_or_else(|| {
                if self.chat_choice().is_some() {
                    l.pick("重新选择模型", "Reselect model").to_owned()
                } else {
                    l.pick("选择模型", "Choose model").to_owned()
                }
            });
        let show_name = available >= 86. * p.scale.max(1.);
        let choose = l.pick("选择模型", "Choose model");
        div()
            .id("choose-model")
            .role(gpui::Role::Button)
            .aria_label(format!("{choose} · {label}"))
            .tooltip(hint(p, &label))
            .min_w_0()
            .max_w(px(available))
            .h(px(30.))
            .rounded_full()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(p.hover))
            .active(|s| s.opacity(0.7))
            .text_size(p.text(13.))
            .text_color(p.fg)
            .px(px(6.))
            .gap(px(4.))
            .when(show_name, |d| {
                d.child(div().min_w_0().truncate().child(label))
            })
            .when(!show_name, |d| d.child(Icon::Model.tinted(16., p.fg)))
            .child(Icon::Down.tinted(10., p.fg_muted))
            .on_click(cx.listener(Self::pick_model))
    }
}
