//! Persistent configuration for the native window and application shell.

use rust_ops_common::ids::{ServerId, SessionId};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use rust_ops_ui::theme::{InterfaceStyle, Language, ThemeMode};

/// Current configuration schema version.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;
/// Default inner width in logical points.
pub const DEFAULT_WIDTH: f32 = if cfg!(windows) { 1440.0 } else { 1280.0 };
/// Default inner height in logical points.
pub const DEFAULT_HEIGHT: f32 = 820.0;
/// Minimum inner width in logical points.
pub const MIN_WIDTH: f32 = if cfg!(windows) { 980.0 } else { 900.0 };
/// Minimum inner height in logical points.
pub const MIN_HEIGHT: f32 = if cfg!(windows) { 620.0 } else { 600.0 };
/// Upper bound protecting against bogus saved sizes.
pub const MAX_WIDTH: f32 = 7680.0;
/// Upper bound protecting against bogus saved sizes.
pub const MAX_HEIGHT: f32 = 4320.0;
/// File name of the UI state store inside the application data directory.
pub const UI_STATE_FILE: &str = "ui-state.json";
/// Default left sidebar width in logical points.
pub const DEFAULT_SIDEBAR_WIDTH: f32 = 240.0;
/// Default right auxiliary panel width in logical points.
pub const DEFAULT_RIGHT_PANEL_WIDTH: f32 = 454.0;
/// Minimum/maximum font scale accepted from configuration.
pub const MIN_FONT_SCALE: f32 = 0.85;
/// Maximum font scale accepted from configuration.
pub const MAX_FONT_SCALE: f32 = 1.35;

/// Restorable geometry of the main window (logical points).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    /// Inner width in logical points.
    pub width: f32,
    /// Inner height in logical points.
    pub height: f32,
    /// Outer top-left position in logical points, when known.
    pub position: Option<[f32; 2]>,
    /// Whether the window was maximized on its last normal frame.
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            position: None,
            maximized: false,
        }
    }
}

impl WindowState {
    /// Clamps invalid, non-finite or out-of-range values to sane defaults.
    pub fn sanitize(mut self) -> Self {
        self.width = sanitize_dimension(self.width, DEFAULT_WIDTH, MIN_WIDTH, MAX_WIDTH);
        self.height = sanitize_dimension(self.height, DEFAULT_HEIGHT, MIN_HEIGHT, MAX_HEIGHT);
        self.position = self.position.and_then(|position| {
            if position[0].is_finite() && position[1].is_finite() {
                Some([
                    position[0].clamp(-100_000.0, 100_000.0),
                    position[1].clamp(-100_000.0, 100_000.0),
                ])
            } else {
                None
            }
        });
        self
    }
}

fn sanitize_dimension(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

/// Look, language, panel layout and edit preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// Appearance theme mode.
    pub theme: ThemeMode,
    /// Color family, independent of system / light / dark.
    pub interface_style: InterfaceStyle,
    /// Animate explicit style selections unless the OS requests reduced motion.
    pub interface_motion: bool,
    /// Interface language.
    pub language: Language,
    /// Global font scale factor.
    pub font_scale: f32,
    /// Whether the left sidebar is visible.
    pub sidebar_visible: bool,
    /// Last left sidebar width in logical points.
    pub sidebar_width: f32,
    /// Sidebar sections remember their state independently of panel visibility.
    pub tasks_collapsed: bool,
    pub hide_suggestions: bool,
    pub hide_timestamps: bool,
    pub compact_steps: bool,
    pub hide_task_badge: bool,
    pub disable_reconnect: bool,
    pub(crate) access: crate::approval::AccessPreferences,
    pub desktop_notifications: bool,
    pub compact_desktop_notices: bool,
    pub desktop_notice_seconds: u8,
    pub(crate) git_grants: Vec<crate::work_git::Grant>,
    pub(crate) database_targets: HashMap<SessionId, uuid::Uuid>,
    pub(crate) import_report: Option<crate::legacy::Report>,
    pub(crate) database_profiles: Vec<crate::data_tools::Profile>,
    pub(crate) terminal_options: crate::terminal_options::TerminalOptions,
    pub(crate) work: crate::workflow::Options,
    pub(crate) opskeys: Vec<crate::opskey::Item>,
    pub(crate) channels: Vec<crate::alerts::Channel>,
    pub mute_notifications: bool,
    pub hide_success: bool,
    pub hide_errors: bool,
    pub hide_banners: bool,
    pub hide_memory_preview: bool,
    #[serde(default)]
    pub disable_chat_recall: bool,
    pub disable_recovery_memory: bool,
    pub tools_collapsed: bool,
    /// Whether the right auxiliary panel is visible.
    pub right_panel_visible: bool,
    /// Last right auxiliary panel width in logical points.
    pub right_panel_width: f32,
    /// Stable task metadata. Never infer a target from server display order.
    pub targets: HashMap<SessionId, ServerId>,
    pub(crate) clusters: HashMap<SessionId, crate::cluster::Group>,
    pub(crate) last_chat: Option<SessionId>,
    pub(crate) compact_through: HashMap<SessionId, rust_ops_common::ids::MessageId>,
    pub(crate) chat_models: HashMap<SessionId, crate::conversation_model::Choice>,
    pub pinned: HashSet<SessionId>,
    pub single_turn: HashSet<SessionId>,
    pub history_limit: HashMap<SessionId, usize>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            interface_style: InterfaceStyle::Default,
            interface_motion: true,
            language: Language::Zh,
            font_scale: 1.0,
            sidebar_visible: true,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            tasks_collapsed: false,
            hide_suggestions: false,
            hide_timestamps: false,
            compact_steps: false,
            hide_task_badge: false,
            disable_reconnect: false,
            access: Default::default(),
            desktop_notifications: true,
            compact_desktop_notices: false,
            desktop_notice_seconds: 6,
            git_grants: Vec::new(),
            database_targets: HashMap::new(),
            import_report: None,
            database_profiles: Vec::new(),
            terminal_options: Default::default(),
            work: Default::default(),
            opskeys: Vec::new(),
            channels: Vec::new(),
            mute_notifications: false,
            hide_success: false,
            hide_errors: false,
            hide_banners: false,
            hide_memory_preview: false,
            disable_chat_recall: false,
            disable_recovery_memory: false,
            tools_collapsed: true,
            right_panel_visible: false,
            right_panel_width: DEFAULT_RIGHT_PANEL_WIDTH,
            targets: HashMap::new(),
            clusters: HashMap::new(),
            last_chat: None,
            compact_through: HashMap::new(),
            chat_models: HashMap::new(),
            pinned: HashSet::new(),
            single_turn: HashSet::new(),
            history_limit: HashMap::new(),
        }
    }
}

impl UiConfig {
    /// Clamps non-finite or out-of-range values.
    pub fn sanitize(mut self) -> Self {
        self.number_clusters();
        self.font_scale = if self.font_scale.is_finite() {
            self.font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        } else {
            1.0
        };
        self.sidebar_width = if self.sidebar_width.is_finite() {
            self.sidebar_width.clamp(190.0, 440.0)
        } else {
            DEFAULT_SIDEBAR_WIDTH
        };
        self.right_panel_width = if self.right_panel_width.is_finite() {
            self.right_panel_width.clamp(300.0, 4096.0)
        } else {
            DEFAULT_RIGHT_PANEL_WIDTH
        };
        self
    }
}

/// Root application configuration persisted as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Schema version written by the application.
    pub schema_version: u32,
    /// Restored window geometry.
    pub window: WindowState,
    /// UI appearance and layout preferences.
    pub ui: UiConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            window: WindowState::default(),
            ui: UiConfig::default(),
        }
    }
}

impl AppConfig {
    /// Returns a copy with all fields normalized.
    pub fn sanitized(mut self) -> Self {
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.window = self.window.sanitize();
        self.ui = self.ui.sanitize();
        self
    }
}

/// Loads and atomically saves [`AppConfig`] as JSON.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    /// Creates a store backed by `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// File location of the configuration.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads the configuration, falling back to defaults when the file is
    /// missing or unreadable/corrupt. Never panics on malformed input.
    pub fn load(&self) -> AppConfig {
        match fs::read_to_string(&self.path) {
            Ok(text) => match serde_json::from_str::<AppConfig>(&text) {
                Ok(config) => {
                    if config.schema_version > CONFIG_SCHEMA_VERSION {
                        log::warn!(
                            "配置文件版本 {} 高于当前支持的版本 {}，已按当前版本读取",
                            config.schema_version,
                            CONFIG_SCHEMA_VERSION
                        );
                    }
                    config.sanitized()
                }
                Err(error) => {
                    log::warn!("配置文件解析失败，使用默认配置: {error}");
                    AppConfig::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => AppConfig::default(),
            Err(error) => {
                log::warn!("配置文件读取失败，使用默认配置: {error}");
                AppConfig::default()
            }
        }
    }

    /// Writes the configuration to a temporary file and renames it into place
    /// so a crash cannot leave a partially written JSON file.
    pub fn save(&self, config: &AppConfig) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut bytes =
            serde_json::to_vec_pretty(config).map_err(|error| io::Error::other(error))?;
        bytes.push(b'\n');
        let temp_path = temporary_path(&self.path);
        fs::write(&temp_path, bytes)?;
        fs::rename(&temp_path, &self.path)?;
        Ok(())
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".tmp");
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clamps_bogus_values() {
        let state = WindowState {
            width: -20.0,
            height: 100.0,
            position: Some([f32::NAN, 10.0]),
            maximized: true,
        }
        .sanitize();
        assert_eq!(state.width, MIN_WIDTH);
        assert_eq!(state.height, MIN_HEIGHT);
        assert_eq!(state.position, None);
        assert!(state.maximized);

        let huge = WindowState {
            width: 99_999.0,
            height: 99_999.0,
            position: Some([1.0, 2.0]),
            maximized: false,
        }
        .sanitize();
        assert_eq!(huge.width, MAX_WIDTH);
        assert_eq!(huge.height, MAX_HEIGHT);
        assert_eq!(huge.position, Some([1.0, 2.0]));
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ConfigStore::new(dir.path().join("ui-state.json"));
        assert_eq!(store.load(), AppConfig::default());

        fs::write(store.path(), b"{ not json").expect("write corrupt config");
        assert_eq!(store.load(), AppConfig::default());
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ConfigStore::new(dir.path().join("nested").join("ui-state.json"));
        let config = AppConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            window: WindowState {
                width: 1400.0,
                height: 900.0,
                position: Some([120.0, 80.0]),
                maximized: true,
            },
            ui: UiConfig {
                theme: ThemeMode::Dark,
                interface_style: InterfaceStyle::Autumn,
                interface_motion: false,
                language: Language::En,
                font_scale: 1.15,
                sidebar_visible: false,
                sidebar_width: 300.0,
                tasks_collapsed: true,
                tools_collapsed: true,
                right_panel_visible: true,
                right_panel_width: 340.0,
                ..UiConfig::default()
            },
        };
        store.save(&config).expect("save config");
        assert_eq!(store.load(), config);
        assert!(!temporary_path(store.path()).exists());
    }

    #[test]
    fn ui_preferences_are_sanitized() {
        let ui = UiConfig {
            font_scale: f32::NAN,
            sidebar_width: 10.0,
            right_panel_width: 9999.0,
            ..UiConfig::default()
        }
        .sanitize();
        assert_eq!(ui.font_scale, 1.0);
        assert_eq!(ui.sidebar_width, 190.0);
        assert_eq!(ui.right_panel_width, 4096.0);
    }

    #[test]
    fn old_and_unknown_styles_preserve_existing_preferences() {
        for json in [
            r#"{"theme":"dark","font_scale":1.15}"#,
            r#"{"theme":"dark","font_scale":1.15,"interface_style":"future"}"#,
        ] {
            let ui: UiConfig = serde_json::from_str(json).unwrap();
            assert_eq!(ui.theme, ThemeMode::Dark);
            assert_eq!(ui.font_scale, 1.15);
            assert_eq!(ui.interface_style, InterfaceStyle::Default);
            assert!(ui.interface_motion);
        }
    }

    #[test]
    fn legacy_partial_json_is_filled_with_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ConfigStore::new(dir.path().join("ui-state.json"));
        fs::write(store.path(), br#"{"window":{"width":1024.0}}"#).expect("write partial");
        let loaded = store.load();
        assert!(!loaded.ui.tasks_collapsed && loaded.ui.tools_collapsed);
        assert_eq!(loaded.window.width, 1024.0);
        assert_eq!(loaded.window.height, DEFAULT_HEIGHT);
        assert_eq!(loaded.schema_version, CONFIG_SCHEMA_VERSION);
    }
}
