//! Application data directory resolution and overrides.

use std::path::{Path, PathBuf};

use crate::error::{AppError, ErrorKind};

/// Resolved, application-owned paths.
///
/// The data directory is intentionally separate from the legacy BLS-OPS/Tauri
/// data so the native application can import old data explicitly later without
/// mutating or overwriting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    /// Directory name under the platform data root.
    pub const APP_DIR_NAME: &str = "BLS-OPS-Windows";
    /// Environment variable that overrides the data directory (useful for tests
    /// and portable runs).
    pub const DATA_DIR_ENV: &str = "BLS_OPS_WINDOWS_DATA_DIR";

    /// Discovers the platform data directory, or the environment override.
    ///
    /// * Windows: `%APPDATA%\BLS-OPS-Windows`
    /// * macOS: `~/Library/Application Support/BLS-OPS-Windows`
    pub fn discover() -> Result<Self, AppError> {
        if let Some(raw) = std::env::var_os(Self::DATA_DIR_ENV) {
            if !raw.is_empty() {
                return Ok(Self {
                    data_dir: PathBuf::from(raw),
                });
            }
        }

        let base = dirs::data_dir().ok_or_else(|| {
            AppError::new(ErrorKind::Configuration, "无法定位当前用户的应用数据目录")
        })?;
        Ok(Self {
            data_dir: base.join(Self::APP_DIR_NAME),
        })
    }

    /// Builds paths rooted at an explicit directory.
    pub fn with_data_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: dir.into(),
        }
    }

    /// Root directory for application-owned data.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Directory containing sanitized log files.
    pub fn log_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    /// Path to the SQLite database owned by the native application.
    pub fn db_file(&self) -> PathBuf {
        self.data_dir.join("rust-ops.db")
    }

    /// Path to a JSON configuration file stored in the data directory.
    pub fn config_file(&self, file_name: &str) -> PathBuf {
        self.data_dir.join(file_name)
    }

    /// Creates the base directories if they do not exist yet.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(self.log_dir())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_data_dir_derives_child_paths() {
        let root = std::env::temp_dir().join("rust-ops-paths-test");
        let paths = AppPaths::with_data_dir(&root);
        assert_eq!(paths.data_dir(), root.as_path());
        assert_eq!(paths.log_dir(), root.join("logs"));
        assert_eq!(
            paths.config_file("ui-state.json"),
            root.join("ui-state.json")
        );
    }
}
