//! Verified text writes, separate from the lifetime of editor windows. Only
//! bounded, masked previews are retained, never the before/after documents.
use rust_ops_common::{
    file_diff::{diff_lines, DiffKind},
    ids::{MessageId, ServerId, SessionId},
    opskey::mask,
    redact::redact_str,
};
use rust_ops_ssh::RemoteFileContent;
use std::collections::{HashMap, HashSet, VecDeque};

type Target = (SessionId, ServerId);
pub(crate) const LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Omission {
    PrivateKey,
    TooLarge,
    Truncated,
    Block,
}

pub(crate) struct Preview {
    pub lines: Vec<String>,
    pub counts: Option<(u32, u32)>,
    pub omission: Option<Omission>,
    pub eof_changed: bool,
}

impl Preview {
    // Used for approval and read-back alike. Run on the worker, not in render().
    pub fn new(before: &str, after: &str) -> Self {
        let mut out = Self {
            lines: Vec::new(),
            counts: None,
            omission: None,
            eof_changed: before.ends_with('\n') != after.ends_with('\n'),
        };
        if [before, after]
            .iter()
            .any(|s| s.contains("PRIVATE KEY-----"))
        {
            out.omission = Some(Omission::PrivateKey);
            return out;
        }
        let diff = diff_lines(before, after);
        if diff.too_large {
            out.omission = Some(Omission::TooLarge);
            return out;
        }
        if diff.note.is_some() {
            out.omission = Some(Omission::Block);
        } else {
            out.counts = Some((diff.additions, diff.deletions));
        }
        let mut size = 0;
        for line in diff.hunks.iter().flat_map(|h| &h.lines) {
            let (prefix, number) = match line.kind {
                DiffKind::Add => ("+", line.new_no),
                DiffKind::Del => ("-", line.old_no),
                DiffKind::Context => continue,
            };
            if out.lines.len() >= 160 || size + line.text.len() > 16_000 {
                out.omission.get_or_insert(Omission::Truncated);
                break;
            }
            let safe = mask(&redact_str(line.text.trim_end_matches('\r')));
            let safe = safe.replace(
                |c: char| {
                    (c.is_control() && c != '\t')
                        || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                },
                "�",
            );
            size += safe.len();
            if size > 16_000 {
                out.omission.get_or_insert(Omission::Truncated);
                break;
            }
            out.lines.push(format!(
                "{prefix} {:>4}  {safe}",
                number.unwrap_or_default()
            ));
        }
        out
    }

    pub fn note(&self, l: rust_ops_ui::theme::Language) -> Option<&'static str> {
        Some(match self.omission {
            Some(Omission::PrivateKey) => l.pick(
                "含私钥，已隐藏差异正文",
                "Diff hidden because it contains a private key",
            ),
            Some(Omission::TooLarge) => {
                l.pick("文件行数过多，未逐行对比", "Too many lines to compare")
            }
            Some(Omission::Block) => l.pick(
                "改动范围较大，仅预览整段替换的部分内容",
                "Large replacement · partial block preview",
            ),
            Some(Omission::Truncated) => l.pick("仅显示部分差异", "Only part of the diff is shown"),
            None if self.eof_changed && self.lines.is_empty() => {
                l.pick("文件末尾换行发生变化", "Final newline changed")
            }
            None => return None,
        })
    }
}

#[derive(Clone)]
pub(crate) struct Backup {
    pub path: String,
    pub hash: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Agent(MessageId),
    Editor,
    Restore,
}

pub(crate) struct Write {
    pub seq: u64,
    pub time: chrono::DateTime<chrono::Local>,
    pub origin: Origin,
    pub target: Target,
    pub path: String,
    pub hash: String,
    pub backup: Option<Backup>,
    pub diff: Preview,
    pub returned_to_previous: bool,
}

#[derive(Default)]
pub(crate) struct Journal {
    entries: VecDeque<Write>,
    serial: u64,
    // Only one preview is mounted at once, by identity, not row position.
    pub expanded: Option<u64>,
    pub last_ai_for: Option<Target>,
}

impl Journal {
    pub fn record(
        &mut self,
        target: Target,
        origin: Origin,
        file: &RemoteFileContent,
        backup: Option<Backup>,
        diff: Preview,
    ) {
        if file.binary || file.content.is_none() || file.version.sha256.is_empty() {
            return;
        }
        // This only claims a content match, not that no other writes happened.
        let returned_to_previous = backup.as_ref().is_some_and(|previous| {
            previous.hash != file.version.sha256
                && self.for_target(target).any(|w| {
                    w.path == file.path
                        && (w.hash == file.version.sha256
                            || w.backup
                                .as_ref()
                                .is_some_and(|b| b.hash == file.version.sha256))
                })
        });
        self.serial += 1;
        self.entries.push_front(Write {
            seq: self.serial,
            time: chrono::Local::now(),
            target,
            origin,
            path: file.path.clone(),
            hash: file.version.sha256.clone(),
            backup,
            diff,
            returned_to_previous,
        });
        self.entries.truncate(LIMIT);
    }

    pub fn for_target(&self, target: Target) -> impl Iterator<Item = &Write> {
        self.entries.iter().filter(move |w| w.target == target)
    }

    pub fn paths<'a>(
        &'a self,
        target: Target,
        open: impl Iterator<Item = &'a str>,
    ) -> Vec<&'a str> {
        let mut seen = HashSet::new();
        open.chain(self.for_target(target).map(|w| w.path.as_str()))
            .filter(|path| seen.insert(*path))
            .collect()
    }

    pub fn last_ai(&self, target: Target) -> Option<MessageId> {
        self.for_target(target).find_map(|w| match w.origin {
            Origin::Agent(run) => Some(run),
            _ => None,
        })
    }

    // Newest path first. Repeated writes remain independently inspectable:
    // summing their +/- counts would incorrectly claim a net diff.
    pub fn groups(&self, target: Target) -> Vec<Vec<&Write>> {
        let mut indices = HashMap::new();
        let mut groups = Vec::<Vec<&Write>>::new();
        let run = self
            .last_ai(target)
            .filter(|_| self.last_ai_for == Some(target));
        for w in self.for_target(target) {
            if run.is_some_and(|run| w.origin != Origin::Agent(run)) {
                continue;
            }
            let index = *indices.entry(w.path.as_str()).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[index].push(w);
        }
        groups
    }

    pub fn latest(&self, target: Target, path: &str) -> Option<&Write> {
        self.for_target(target).find(|w| w.path == path)
    }

    // Reattach only the last matching receipt to a freshly opened file.
    // The server-side version and backup checks still run before restoration.
    pub fn backup(&self, target: Target, file: &RemoteFileContent) -> Option<Backup> {
        self.latest(target, &file.path)
            .filter(|w| w.hash == file.version.sha256)
            .and_then(|w| w.backup.clone())
    }

    pub fn forget(&mut self, remove: impl Fn(Target) -> bool) {
        self.entries.retain(|w| !remove(w.target));
        if self.last_ai_for.is_some_and(remove) {
            self.last_ai_for = None;
        }
        if !self.entries.iter().any(|w| Some(w.seq) == self.expanded) {
            self.expanded = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_ssh::RemoteFileVersion;
    use rust_ops_ui::theme::Language;

    fn target() -> Target {
        (SessionId::new(), ServerId::new())
    }
    fn file(path: &str, hash: &str) -> RemoteFileContent {
        RemoteFileContent {
            path: path.into(),
            content: Some("ready".into()),
            size: 5,
            binary: false,
            version: RemoteFileVersion {
                sha256: hash.into(),
                ..Default::default()
            },
        }
    }
    fn backup() -> Option<Backup> {
        Some(Backup {
            path: "/data/site.bak".into(),
            hash: "before".into(),
        })
    }

    #[test]
    fn verified_creation_survives_no_open_tab_and_is_not_a_restore_point() {
        let mut history = Journal::default();
        let owner = target();
        let created = file("/index.html", "created");
        history.record(
            owner,
            Origin::Agent(MessageId::new()),
            &created,
            None,
            Preview::new("", "ready"),
        );
        assert_eq!(history.paths(owner, std::iter::empty()), ["/index.html"]);
        let groups = history.groups(owner);
        assert_eq!(groups[0][0].diff.counts, Some((1, 0)));
        assert!(history.backup(owner, &created).is_none());
        assert!(history.groups((owner.0, ServerId::new())).is_empty());
        assert!(history.groups((SessionId::new(), owner.1)).is_empty());
    }

    #[test]
    fn versions_are_per_path_and_latest_ai_scope_excludes_manual_writes_and_other_runs() {
        let owner = target();
        let mut h = Journal::default();
        let run = Origin::Agent(MessageId::new());
        let a = file("/a/site", "a");
        let b = file("/b/site", "b");
        h.record(
            owner,
            Origin::Agent(MessageId::new()),
            &b,
            None,
            Preview::new("", "old"),
        );
        h.record(owner, run, &a, None, Preview::new("", "v1"));
        h.record(owner, run, &a, backup(), Preview::new("v1", "v2"));
        h.record(
            owner,
            Origin::Editor,
            &b,
            backup(),
            Preview::new("old", "v3"),
        );
        let paths = h.paths(owner, ["/a/site", "/a/site", "/draft"].into_iter());
        assert_eq!(paths, ["/a/site", "/draft", "/b/site"]);
        let groups = h.groups(owner);
        assert_eq!((groups.len(), groups[0].len(), groups[1].len()), (2, 2, 2));
        assert_eq!(groups[0][0].origin, Origin::Editor);
        h.last_ai_for = Some(owner);
        let visible = h.groups(owner);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].len(), 2);
        assert_eq!(visible[0][0].diff.counts, Some((1, 1)));
        assert_eq!(visible[0][1].diff.counts, Some((1, 0)));
        assert_eq!(visible[0][0].path, "/a/site");
        assert_eq!(h.for_target(owner).count(), 4);
    }

    #[test]
    fn matching_earlier_content_is_visible_without_removing_either_write() {
        let owner = target();
        let mut h = Journal::default();
        let run = Origin::Agent(MessageId::new());
        h.record(
            owner,
            run,
            &file("/a", "new"),
            backup(),
            Preview::new("old", "new"),
        );
        let saved = Backup {
            path: "/a.2.bak".into(),
            hash: "new".into(),
        };
        h.record(
            owner,
            run,
            &file("/a", "before"),
            Some(saved.clone()),
            Preview::new("new", "old"),
        );
        h.record(
            owner,
            run,
            &file("/b", "before"),
            Some(saved),
            Preview::new("new", "old"),
        );
        assert!(h.latest(owner, "/a").unwrap().returned_to_previous);
        assert!(!h.latest(owner, "/b").unwrap().returned_to_previous);
        assert_eq!(h.for_target(owner).count(), 3);
    }

    #[test]
    fn reopening_requires_same_owner_file_and_latest_verified_version() {
        let owner = target();
        let other = (SessionId::new(), owner.1);
        let f = file("/data/site", "saved");
        let mut h = Journal::default();
        h.record(
            owner,
            Origin::Editor,
            &f,
            backup(),
            Preview::new("before", "ready"),
        );
        assert_eq!(h.backup(owner, &f).unwrap().hash, "before");
        assert!(h.backup(other, &f).is_none());
        assert!(h.backup(owner, &file("/other/site", "saved")).is_none());
        let newer = file("/data/site", "other");
        assert!(h.backup(owner, &newer).is_none());
        h.record(
            owner,
            Origin::Restore,
            &newer,
            backup(),
            Preview::new("ready", "before"),
        );
        assert!(h.backup(owner, &f).is_none());
        assert!(h.backup(owner, &newer).is_some());
    }

    #[test]
    fn bounded_receipts_do_not_reuse_stale_selection_or_survive_removal() {
        let a = target();
        let b = (SessionId::new(), a.1);
        let mut h = Journal::default();
        let mut missing = file("/f", "ok");
        missing.content = None;
        h.record(
            a,
            Origin::Editor,
            &missing,
            backup(),
            Preview::new("test", ""),
        );
        assert!(h.groups(a).is_empty());
        for _ in 0..=LIMIT {
            h.record(
                a,
                Origin::Editor,
                &file("/f", "ok"),
                backup(),
                Preview::new("test", "ok"),
            );
        }
        assert_eq!(h.for_target(a).count(), LIMIT);
        assert!(!h.for_target(a).any(|w| w.seq == 1));
        h.expanded = Some(h.serial);
        h.last_ai_for = Some(a);
        h.record(
            b,
            Origin::Editor,
            &file("/f", "different"),
            backup(),
            Preview::new("test", "other"),
        );
        h.forget(|(s, _)| s == a.0);
        assert!(h.expanded.is_none() && h.last_ai_for.is_none());
        assert_eq!(h.for_target(b).count(), 1);
        h.forget(|(_, s)| s == a.1);
        assert!(h.entries.is_empty());
    }

    #[test]
    fn partial_hidden_and_line_ending_previews_are_explicit() {
        let key = Preview::new(
            "-----BEGIN PRIVATE KEY-----\nfixture\n-----END PRIVATE KEY-----",
            "safe",
        );
        assert!(key.lines.is_empty() && key.counts.is_none());
        assert_eq!(key.omission, Some(Omission::PrivateKey));
        let huge = Preview::new("", &"a\n".repeat(20_001));
        assert_eq!(huge.omission, Some(Omission::TooLarge));
        assert!(huge.counts.is_none());
        let block = Preview::new(&"a\n".repeat(2500), &"b\n".repeat(2500));
        assert!(block.counts.is_none());
        assert_eq!(block.omission, Some(Omission::Block));
        let truncated = Preview::new("", &"a\n".repeat(170));
        assert_eq!(truncated.lines.len(), 160);
        assert_eq!(truncated.counts, Some((170, 0)));
        assert_eq!(truncated.omission, Some(Omission::Truncated));
        let newline = Preview::new("a", "a\n");
        assert_eq!(newline.counts, Some((0, 0)));
        assert!(newline.note(Language::Zh).unwrap().contains("换行"));
        assert!(newline.note(Language::En).unwrap().contains("newline"));
    }
}
