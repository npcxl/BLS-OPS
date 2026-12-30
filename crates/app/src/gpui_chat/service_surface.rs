//! Geometry shared by the conversation card and the independent inspector.
/// The inspector can be narrower than its stored preference after resizing.
#[derive(Clone, Copy)]
pub(super) enum ServiceSurface<'a> {
    Chat(&'a str),
    Panel(&'a str, f32),
}

impl<'a> ServiceSurface<'a> {
    pub(super) fn layout(self, chat_width: f32, scale: f32) -> (&'a str, bool, bool) {
        match self {
            Self::Chat(key) => (key, false, chat_width < 380. * scale),
            Self::Panel(key, width) => (key, true, width < 380. * scale),
        }
    }
}

#[test]
fn compact_rows_use_their_own_column() {
    assert_eq!(
        ServiceSurface::Panel("panel-x", 300.).layout(900., 1.),
        ("panel-x", true, true)
    );
    assert_eq!(
        ServiceSurface::Chat("x").layout(410., 1.),
        ("x", false, false)
    );
    assert_eq!(
        ServiceSurface::Panel("panel-x", 400.).layout(320., 1.15),
        ("panel-x", true, true)
    );
}

/// Abbreviate only the label. The original string remains available for the
/// tooltip, selection and actions.
pub(super) fn abbreviated_location(value: &str, compact: bool) -> String {
    let limit = if compact { 18 } else { 31 };
    if value.chars().count() <= limit || !value.starts_with('/') {
        return value.to_owned();
    }
    let last = value
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(value);
    if last.chars().count() > limit - 5 {
        let end = last
            .chars()
            .skip(last.chars().count() - (limit - 5))
            .collect::<String>();
        return format!("/…/…{end}");
    }
    let mut path = last;
    for (i, _) in value.rmatch_indices('/').skip(1) {
        let candidate = &value[i + 1..];
        if candidate.chars().count() > limit - 4 {
            break;
        }
        path = candidate;
    }
    format!("/…/{path}")
}

#[test]
fn panel_locations_keep_the_filename_and_never_change_the_actual_path() {
    let full = "/opt/project/very/long/deployment/路径/compose.yml";
    let shown = abbreviated_location(full, false);
    let compact = abbreviated_location(full, true);
    assert!(compact.ends_with("compose.yml") && compact.chars().count() <= 18);
    assert!(shown.ends_with("/路径/compose.yml") && shown.chars().count() <= 31);
    assert_eq!(abbreviated_location("/opt/app", false), "/opt/app");
    assert_eq!(
        abbreviated_location("127.0.0.1:3000", false),
        "127.0.0.1:3000"
    );
    assert!(abbreviated_location(
        "/custom/生产环境/服务配置文件超长名字测试abcdef1234567890.yaml",
        true
    )
    .ends_with(".yaml"));
}
