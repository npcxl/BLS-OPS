//! POSIX paths from a remote shell. These views only add restrictions. They
//! are never sent to the server or used to claim that a symlink is safe.
use std::borrow::Cow;

pub(crate) fn lexical(path: &str) -> Cow<'_, str> {
    if !path.starts_with('/')
        || (!path.contains("//") && !path.split('/').any(|s| matches!(s, "." | "..")))
    {
        return Cow::Borrowed(path);
    }
    let mut components = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                components.pop();
            }
            name => components.push(name),
        }
    }
    Cow::Owned(format!("/{}", components.join("/")))
}

/// Preserve '=' in absolute filenames. Recognise both --output=/path and
/// short options with an attached absolute path, e.g. -t/dir and -o/file.
pub(crate) fn operand(arg: &str) -> &str {
    if arg.starts_with('/') {
        return arg;
    }
    if let Some((key, value)) = arg.split_once('=') {
        if !key.contains('/') {
            return value;
        }
    }
    if let Some((flag, _)) = arg.split_once('/') {
        if flag == "@"
            || (flag.starts_with('-') && flag[1..].bytes().all(|b| b.is_ascii_alphabetic()))
        {
            return &arg[flag.len()..];
        }
    }
    arg
}

#[derive(Default)]
pub(crate) struct Locations {
    // Keep earlier candidates because a conditional cd may not have run.
    dirs: Vec<String>,
    overflow: bool,
}

impl Locations {
    pub(crate) fn observe(&mut self, argv: &[String]) -> bool {
        if !argv
            .first()
            .is_some_and(|s| matches!(super::base_name(s), "cd" | "pushd"))
        {
            return false;
        }
        let Some(dir) = argv
            .get(1..)
            .and_then(|a| a.last())
            .filter(|s| !s.starts_with('-'))
        else {
            return true;
        };
        if dir.contains(['$', '*', '?', '[', '\x60']) {
            return true;
        }
        if dir.starts_with('/') {
            self.remember(dir.clone());
        } else {
            for idx in 0..self.dirs.len() {
                self.remember(format!("{}/{dir}", self.dirs[idx]));
                if self.overflow {
                    break;
                }
            }
        }
        true
    }

    fn remember(&mut self, dir: String) {
        const MAX_CANDIDATES: usize = 12;
        if dir.len() > 4096 || self.dirs.len() >= MAX_CANDIDATES {
            self.overflow = true;
            return;
        }
        let path = lexical(&dir).into_owned();
        if !self.dirs.contains(&path) {
            self.dirs.push(path);
        }
    }

    /// Resolve possible aliases for restrictions only. Use the original
    /// argument as well, including when the caller supplies a flag or path.
    pub(crate) fn touches(&self, args: &[String], check: impl Fn(&str) -> bool) -> bool {
        args.iter().any(|arg| {
            let path = operand(arg);
            if path.starts_with('/') {
                return check(path);
            }
            if path.is_empty() || path.starts_with('-') || path.contains("://") {
                return false;
            }
            self.overflow
                || self.dirs.iter().any(|base| {
                    let joined = format!("{}/{path}", base.trim_end_matches('/'));
                    check(&lexical(&joined))
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_lexical_views_do_not_rewrite_literals_or_escape_the_root() {
        assert_eq!(lexical("/../../a/../srv//./prod/"), "/srv/prod");
        assert_eq!(lexical("rel/../.hidden"), "rel/../.hidden");
        assert_eq!(operand("/srv/config/a=b"), "/srv/config/a=b");
        assert_eq!(operand("--output=/srv/config/a=b"), "/srv/config/a=b");
        assert_eq!(operand("-o/srv/config"), "/srv/config");
        assert_eq!(
            operand("https://example.org/a=b"),
            "https://example.org/a=b"
        );
    }
}
