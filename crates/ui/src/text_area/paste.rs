use super::*;
/// Only the chat composer accepts files. Explorer can also offer image or text
/// previews for the same selection, so prefer the original files.
pub enum PasteAttachment {
    Paths(Vec<std::path::PathBuf>),
    Image(std::sync::Arc<gpui::Image>),
}
impl gpui::EventEmitter<PasteAttachment> for TextArea {}
impl PasteAttachment {
    pub(super) fn from_clipboard(item: &ClipboardItem) -> Option<Self> {
        use gpui::ClipboardEntry;
        let mut paths = Vec::new();
        let mut image = None;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(files) => paths.extend_from_slice(files.paths()),
                ClipboardEntry::Image(data) if image.is_none() => image = Some(data),
                _ => {}
            }
        }
        if !paths.is_empty() {
            Some(Self::Paths(paths))
        } else {
            image.map(|data| Self::Image(std::sync::Arc::new(data.clone())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_and_bitmap_pastes_reach_attachments_and_plain_text_is_untouched() {
        let files = gpui::ExternalPaths(
            [std::path::PathBuf::from("sample.png")]
                .into_iter()
                .collect(),
        );
        let item: ClipboardItem = gpui::ClipboardEntry::ExternalPaths(files).into();
        assert!(
            matches!(PasteAttachment::from_clipboard(&item),Some(PasteAttachment::Paths(paths)) if paths.len()==1 && paths[0].ends_with("sample.png"))
        );
        let image = gpui::Image {
            bytes: vec![1, 2, 3],
            format: gpui::ImageFormat::Png,
            id: 3,
        };
        assert!(
            matches!(PasteAttachment::from_clipboard(&ClipboardItem::new_image(&image)),Some(PasteAttachment::Image(ref data)) if data.bytes==image.bytes)
        );
        assert!(
            PasteAttachment::from_clipboard(&ClipboardItem::new_string("普通文本".into()))
                .is_none()
        );
    }
}
