//! Secret-redacting logger that writes to stderr and a size-rotated file.
//!
//! Every formatted message passes through [`crate::redact::redact_str`] before
//! it reaches either sink, so credentials should never land in the log file or
//! terminal even if a caller formats them into a message by mistake.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Local};
use log::{Level, LevelFilter, Log, Metadata, Record, SetLoggerError};

use crate::redact::redact_str;

/// Default log file name inside the application log directory.
pub const DEFAULT_LOG_FILE: &str = "rust-ops.log";
/// Default rotation threshold (2 MiB).
pub const DEFAULT_MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
/// Environment variable used to override the minimum log level.
pub const LOG_LEVEL_ENV: &str = "RUST_OPS_LOG";

/// Logging configuration resolved before the logger is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoggingConfig {
    /// Minimum level that is recorded.
    pub level: LevelFilter,
    /// Maximum size of the active log file before rotation.
    pub max_file_bytes: u64,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LevelFilter::Info,
            max_file_bytes: DEFAULT_MAX_LOG_BYTES,
        }
    }
}

impl LoggingConfig {
    /// Reads the minimum level from `RUST_OPS_LOG` (defaults to `info`).
    pub fn from_env() -> Self {
        let level = std::env::var(LOG_LEVEL_ENV)
            .ok()
            .and_then(|value| parse_level(&value))
            .unwrap_or(LevelFilter::Info);
        Self {
            level,
            ..Self::default()
        }
    }
}

/// Parses a level name such as `debug` or `warn`.
pub fn parse_level(value: &str) -> Option<LevelFilter> {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" => Some(LevelFilter::Off),
        "error" => Some(LevelFilter::Error),
        "warn" | "warning" => Some(LevelFilter::Warn),
        "info" => Some(LevelFilter::Info),
        "debug" => Some(LevelFilter::Debug),
        "trace" => Some(LevelFilter::Trace),
        _ => None,
    }
}

/// Installs the global sanitized logger. Safe to call once per process.
///
/// Failure to open the log file is not fatal: logging then falls back to
/// stderr only. The returned error only signals that a global logger was
/// already installed.
pub fn init_logging(log_dir: &Path, config: LoggingConfig) -> Result<(), SetLoggerError> {
    let file_path = log_dir.join(DEFAULT_LOG_FILE);
    let file = match FileSink::open(&file_path, config.max_file_bytes) {
        Ok(sink) => Some(sink),
        Err(_) => None,
    };
    let logger = SanitizedLogger {
        file: Mutex::new(file),
        stderr: cfg!(debug_assertions),
    };
    log::set_boxed_logger(Box::new(logger))?;
    log::set_max_level(config.level);
    Ok(())
}

/// Formats one log line with timestamp, level, target and redacted message.
pub fn format_line(
    timestamp: DateTime<Local>,
    level: Level,
    target: &str,
    message: &str,
) -> String {
    format!(
        "[{}] {:<5} {}: {}",
        timestamp.format("%Y-%m-%d %H:%M:%S%.3f"),
        level,
        target,
        redact_str(message)
    )
}

struct SanitizedLogger {
    file: Mutex<Option<FileSink>>,
    stderr: bool,
}

impl Log for SanitizedLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format_line(
            Local::now(),
            record.level(),
            record.target(),
            &record.args().to_string(),
        );
        if self.stderr {
            let mut stderr = io::stderr().lock();
            let _ = writeln!(stderr, "{line}");
        }
        if let Ok(mut guard) = self.file.lock() {
            if let Some(sink) = guard.as_mut() {
                let _ = sink.write_line(&line);
            }
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock() {
            if let Some(sink) = guard.as_mut() {
                let _ = sink.flush();
            }
        }
    }
}

struct FileSink {
    path: PathBuf,
    backup_path: PathBuf,
    file: Option<File>,
    written: u64,
    max_bytes: u64,
}

impl FileSink {
    fn open(path: &Path, max_bytes: u64) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let written = file.metadata()?.len();
        Ok(Self {
            path: path.to_path_buf(),
            backup_path: backup_path_for(path),
            file: Some(file),
            written,
            max_bytes,
        })
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let needed = line.len() as u64 + 1;
        if self.max_bytes > 0
            && self.written > 0
            && self.written.saturating_add(needed) > self.max_bytes
        {
            let _ = self.rotate();
        }
        let file = match self.file.as_mut() {
            Some(file) => file,
            None => return Ok(()),
        };
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        self.written = file
            .metadata()
            .map(|meta| meta.len())
            .unwrap_or_else(|_| self.written.saturating_add(needed));
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Windows requires the current handle to be closed before renaming.
        self.file = None;
        let _ = fs::remove_file(&self.backup_path);
        let _ = fs::rename(&self.path, &self.backup_path);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.file = Some(file);
        self.written = 0;
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

fn backup_path_for(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".1");
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_level_names() {
        assert_eq!(parse_level("WARN"), Some(LevelFilter::Warn));
        assert_eq!(parse_level("warning"), Some(LevelFilter::Warn));
        assert_eq!(parse_level("debug"), Some(LevelFilter::Debug));
        assert_eq!(parse_level("verbose"), None);
    }

    #[test]
    fn formatted_lines_redact_secrets() {
        let timestamp = Local::now();
        let line = format_line(
            timestamp,
            Level::Error,
            "rust_ops_app",
            "connect failed password=hunter2",
        );
        assert!(line.contains("ERROR rust_ops_app: connect failed password=[REDACTED]"));
        assert!(!line.contains("hunter2"));
    }

    #[test]
    fn file_sink_rotates_and_redaction_happens_before_write() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("rust-ops.log");
        let mut sink = FileSink::open(&path, 64).expect("open sink");

        let timestamp = Local::now();
        for index in 0..5 {
            let message = format!("entry {index} token=secret-value-{index}");
            let line = format_line(timestamp, Level::Info, "test", &message);
            sink.write_line(&line).expect("write line");
        }

        let active = fs::read_to_string(&path).expect("read active log");
        let backup = fs::read_to_string(backup_path_for(&path)).expect("read rotated log");
        assert!(!active.contains("secret-value"));
        assert!(!backup.contains("secret-value"));
        assert!(active.contains("[REDACTED]"));
        assert!(backup.contains("[REDACTED]"));
        assert!(fs::metadata(&path).expect("active metadata").len() <= 64);
    }
}
