//! Shared directory controls. Keep file actions bound to the listing that produced them.
use super::*;
impl DesktopApp {
    pub(super) fn remote_row(
        &self,
        entry: &RemoteFileEntry,
        target: (SessionId, ServerId),
        generation: u64,
        p: &rust_ops_ui::theme::OpsPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let files = &self.workspace.files;
        let l = self.lang();

        let path = entry.path.clone();
        let dir = entry.kind == KIND_DIRECTORY;
        let file = entry.kind == KIND_FILE;
        let action = |id: String, icon: Icon, label: &'static str| {
            icon_button(p)
                .id(id)
                .size(px(25.))
                .p(px(0.))
                .flex_none()
                .justify_center()
                .invisible()
                .group_hover("remote-row", |b| b.visible())
                .motion_icon(icon, 14., p.icon())
                .aria_label(label)
                .tooltip(crate::gpui_chrome::hint(p, label))
        };
        div()
            .id(format!("entry-{path}"))
            .when(dir, |row| {
                row.tooltip(crate::gpui_chrome::hint(
                    p,
                    &format!("{} · {}", entry.path, entry_details(entry)),
                ))
            })
            .when(file || dir, |row| {
                let context_path = path.clone();
                let name = entry.name.clone();
                row.on_mouse_up(
                    gpui::MouseButton::Right,
                    cx.listener(move |a, e: &gpui::MouseUpEvent, _, cx| {
                        cx.stop_propagation();
                        if a.file_target() != Some(target)
                            || a.workspace.files.generation != generation
                            || a.workspace.files.pending
                        {
                            return;
                        }
                        a.workspace.files.selected = Some(context_path.clone());
                        cx.notify();
                        a.file_menu(
                            e.position,
                            target,
                            generation,
                            context_path.clone(),
                            name.clone(),
                            file,
                            cx,
                        );
                    }),
                )
            })
            .flex()
            .items_center()
            .group("remote-row")
            .when(files.selected.as_ref() == Some(&path), |el| {
                el.bg(p.surface2)
            })
            .gap(px(4.))
            .px(px(12.))
            .h(p.text(if dir { 34. } else { 46. }))
            .flex_none()
            .child(if dir {
                Icon::Folder.tinted(16., p.fg_muted).into_any_element()
            } else if file {
                crate::file_icons::file(&entry.name, 17. * p.scale, p.fg_muted)
            } else {
                Icon::File.tinted(15., p.fg_muted).into_any_element()
            })
            .child(
                div()
                    .flex_1()
                    .ml(px(4.))
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(crate::file_icons::filename(&entry.name))
                    .when(!dir, |item| {
                        item.child(
                            div()
                                .truncate()
                                .text_size(p.text(11.5))
                                .text_color(p.fg_subtle)
                                .child(entry_details(entry)),
                        )
                    }),
            )
            .when(file, |row| {
                let remote = path.clone();
                let name = entry.name.clone();
                let preview = path.clone();
                row.child(
                    action(
                        format!("attach-{path}"),
                        Icon::Paperclip,
                        l.pick("添加路径到对话", "Attach path to chat"),
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        cx.stop_propagation();
                        if a.workspace.files.generation == generation {
                            a.attach_server_file(target, remote.clone(), w, cx);
                        }
                    })),
                )
                .child(
                    action(
                        format!("download-{path}"),
                        Icon::Download,
                        l.pick("下载文件", "Download file"),
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        a.pick_download(target, generation, name.clone(), cx);
                    })),
                )
                .child(
                    action(
                        format!("preview-{path}"),
                        Icon::Expand,
                        l.pick("预览文件", "Preview file"),
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if a.file_target() == Some(target)
                            && a.workspace.files.generation == generation
                        {
                            a.load_remote(Some(preview.clone()), true, cx);
                        }
                    })),
                )
            })
            .when(file || dir, |row| {
                row.cursor_pointer()
                    .hover(move |s| s.bg(p.hover))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if this.file_target() == Some(target)
                            && this.workspace.files.generation == generation
                        {
                            if file && event.click_count() == 1 {
                                this.workspace.files.cancel_file_open();
                                this.workspace.files.selected = Some(path.clone());
                                cx.notify();
                            } else {
                                if file {
                                    this.edit_remote(path.clone(), cx);
                                } else {
                                    this.load_remote(Some(path.clone()), false, cx);
                                }
                            }
                        }
                    }))
            })
            .into_any_element()
    }
    pub(crate) fn toggle_directory_filter(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        let input = &self.workspace.transfers.query;
        let open = !self.workspace.files.show_filter && input.read(cx).is_empty();
        self.workspace.files.show_filter = open;
        if open {
            w.focus(&input.read(cx).focus_handle_clone(), cx);
        } else {
            input.update(cx, |i, cx| i.reset_text(cx));
            self.focus_composer(w, cx);
        }
        cx.notify();
    }
}
