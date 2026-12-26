//! Database panel keeps a separate SQL editor and draft for each engine.
use super::{
    db_clients::{Engine, Request},
    *,
};
use rust_ops_ui::text_input::TextInput;

pub(crate) struct Form {
    pub(crate) host: Entity<TextInput>,
    pub(crate) port: Entity<TextInput>,
    pub(crate) db: Entity<TextInput>,
    pub(crate) user: Entity<TextInput>,
    pub(crate) password: Entity<TextInput>,
}
impl Form {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let mut field = |title: &'static str, secure| {
            cx.new(|cx| TextInput::new(title, secure, p.fg.into(), p.text(13.), cx))
        };
        Self {
            host: field("数据库地址", false),
            port: field("端口", false),
            db: field("库名 / 编号", false),
            user: field("用户名", false),
            password: field("密码 · 仅本次", true),
        }
    }
    pub(super) fn request(
        &self,
        kind: Engine,
        query: String,
        w: &mut Window,
        cx: &mut Context<DesktopApp>,
    ) -> Result<Request> {
        let host = self.host.read(cx).text().trim().to_owned();
        let port = self.port.read(cx).text();
        let port = if port.trim().is_empty() {
            match kind {
                Engine::MySQL => 3306,
                Engine::Postgres => 5432,
                Engine::Redis => 6379,
                _ => 0,
            }
        } else {
            port.trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("请填写有效端口"))?
        };
        let password = self.password.read(cx).text();
        self.password.update(cx, |i, cx| i.set_text("", w, cx));
        Ok(Request {
            kind,
            host,
            port,
            db: self.db.read(cx).text().trim().to_owned(),
            user: self.user.read(cx).text().trim().to_owned(),
            password,
            query,
        })
    }
}
impl DesktopApp {
    fn switch_database(&mut self, kind: Engine, w: &mut Window, cx: &mut Context<Self>) {
        let data = &mut self.workspace.native.data;
        if data.kind == kind || data.querying {
            return;
        }
        if let Some(editor) = data.editor.take() {
            data.editors.insert(data.kind, editor);
        }
        data.kind = kind;
        data.editor = data.editors.remove(&kind);
        data.table = Table::default();
        data.error = None;
        let p = self.palette();
        self.workspace.native.data.form = if kind == Engine::SQLite {
            None
        } else {
            Some(Form::new(&p, cx))
        };
        self.init_editor(w, cx);
        cx.notify();
    }
    pub(super) fn database_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.workspace.native.data;
        let p = self.palette();
        let tabs = div().flex().flex_wrap().gap(px(3.)).children(
            [
                Engine::SQLite,
                Engine::MySQL,
                Engine::Postgres,
                Engine::Redis,
            ]
            .map(|engine| {
                button(
                    &p,
                    if engine == data.kind {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .id(engine.label())
                .child(engine.label())
                .text_size(p.text(12.))
                .on_click(
                    cx.listener(move |a, _: &ClickEvent, w, cx| a.switch_database(engine, w, cx)),
                )
            }),
        );
        let mut el = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(7.))
            .w_full()
            .child(tabs);
        if let Some(form) = &data.form {
            let field = |input: &Entity<TextInput>| {
                div()
                    .min_w(px(0.))
                    .flex_1()
                    .p(px(7.))
                    .rounded_md()
                    .bg(p.hover)
                    .child(input.clone())
            };
            el = el
                .child(
                    div()
                        .flex()
                        .gap(px(5.))
                        .child(field(&form.host))
                        .child(div().w(px(76.)).child(field(&form.port))),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(5.))
                        .child(field(&form.db))
                        .child(field(&form.user))
                        .child(field(&form.password)),
                )
                .child(div().text_color(p.fg_muted).text_size(p.text(11.)).child(
                    "使用只读账户。远程连接要求 TLS，仅回环 IP 使用明文。留空端口使用默认值。",
                ));
        }
        el.into_any_element()
    }
    pub(super) fn remote_query(&mut self, req: Request, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.handle() else {
            self.workspace.native.data.querying = false;
            self.notify_error("后台服务不可用");
            return;
        };
        let task = rt.spawn(req.run());
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|x| x);
            let _ = this.update(cx, |a, cx| {
                let d = &mut a.workspace.native.data;
                d.querying = false;
                match result {
                    Ok(table) => d.table = table,
                    Err(e) => d.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
    }
}
