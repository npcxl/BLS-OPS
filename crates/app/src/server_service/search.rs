//! Bounded read-only SFTP search and text preview. Never forwards a shell pattern.
use super::*;
use anyhow::ensure;
use regex::{Regex, RegexBuilder};
use rust_ops_ssh::{KIND_DIRECTORY, KIND_FILE};
use std::collections::VecDeque;

const FILE_LIMIT: u64 = 4 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 16 * 1024 * 1024;
const FILES: usize = 96;
const DIRS: usize = 40;
const DEPTH: usize = 6;
const OUTPUT: usize = 10_000;

fn safe(s: &str) -> String {
    rust_ops_common::opskey::mask(&rust_ops_common::redact::redact_str(s))
}
pub(super) fn stream_preview(bytes: &[u8]) -> String {
    // The next tick will see the remaining bytes of a split scalar.
    let end = match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        _ => bytes.len(),
    };
    let text = String::from_utf8_lossy(&bytes[..end]);
    safe(text.trim_end_matches(['\r', '\n']))
}

fn pattern(query: &str, regex: bool, ignore_case: bool) -> Result<Regex> {
    let raw = if regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    RegexBuilder::new(&raw)
        .size_limit(2 * 1024 * 1024)
        .case_insensitive(ignore_case)
        .build()
        .map_err(|_| anyhow!("正则表达式无效或过于复杂"))
}

#[derive(Default)]
struct Results {
    result: String,
    count: usize,
    bytes: u64,
    skipped: usize,
    matches: usize,
    partial: bool,
}
impl Results {
    fn collect(&mut self, path: &str, content: &str, re: &Regex) {
        self.count += 1;
        if content.contains("PRIVATE KEY-----") {
            self.skipped += 1;
            return;
        }
        for (idx, line) in content.lines().enumerate() {
            let Some(hit) = re.find(line) else { continue };
            let sample = if line.len() > 1800 {
                // Do not return unredacted fragments of an oversized line.
                self.partial = true;
                format!("匹配位置 {} 字节（长行省略）", hit.start() + 1)
            } else {
                safe(line)
            };
            let row = format!("{}:{}: {sample}\n", safe(path), idx + 1);
            if self.result.len() + row.len() > OUTPUT {
                self.partial = true;
                break;
            }
            self.matches += 1;
            self.result.push_str(&row);
        }
    }
    fn render(self) -> String {
        format!(
            "已检查 {} 个文本文件，匹配 {} 行，跳过 {} 项。{}\n{}",
            self.count,
            self.matches,
            self.skipped,
            if self.partial || self.skipped > 0 {
                "仅部分结果，未覆盖全部文件。"
            } else {
                ""
            },
            self.result
        )
    }
}

impl ServerToolExecutor {
    pub(super) async fn search_files(
        &self,
        path: String,
        query: String,
        regex: bool,
        ignore_case: bool,
        recursive: bool,
    ) -> Result<String> {
        let re = pattern(&query, regex, ignore_case)?;
        let manager = &self.service.sessions;
        let key = server_session_key(self.server_id);
        let mut queue = VecDeque::from([(path, 0usize)]);
        let mut seen = HashSet::new();
        let mut found = Results::default();
        let mut attempted = 0;
        'scan: while let Some((path, depth)) = queue.pop_front() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let (folder, entries, selected) = match manager.locate_path(&key, path.clone()).await {
                Ok(items) => items,
                Err(e) if depth == 0 => return Err(e),
                Err(_) => {
                    found.skipped += 1;
                    continue;
                }
            };
            let expected = selected
                .map(|i| entries[i].path.as_str())
                .unwrap_or_else(|| folder.path());
            if path != expected {
                ensure!(depth > 0, "目标为链接或已移动，请使用实际路径");
                found.skipped += 1;
                continue;
            }
            for (i, entry) in entries.iter().enumerate() {
                if selected.is_some_and(|ix| ix != i) {
                    continue;
                }
                if entry.kind == KIND_DIRECTORY && recursive {
                    if depth >= DEPTH || seen.len() + queue.len() >= DIRS {
                        found.skipped += 1;
                        continue;
                    }
                    queue.push_back((entry.path.clone(), depth + 1));
                    continue;
                }
                if entry.kind != KIND_FILE {
                    if entry.kind != KIND_DIRECTORY {
                        found.skipped += 1
                    }
                    continue;
                }
                if attempted >= FILES || found.bytes >= TOTAL_LIMIT || found.result.len() >= OUTPUT
                {
                    found.partial = true;
                    break 'scan;
                }
                let max = FILE_LIMIT.min(TOTAL_LIMIT - found.bytes);
                if entry.size > max {
                    ensure!(selected.is_none(), "单文件检索上限 4 MiB，请缩小检索范围");
                    found.skipped += 1;
                    continue;
                }
                attempted += 1;
                let remote = match folder.read_search_file(&entry.name, max).await {
                    Ok(file) => file,
                    Err(e) if selected.is_some() => return Err(e),
                    Err(_) => {
                        found.skipped += 1;
                        continue;
                    }
                };
                found.bytes += remote.size;
                if let Some(text) = remote.content {
                    found.collect(&entry.path, &text, &re);
                } else {
                    ensure!(selected.is_none(), "不能搜索二进制文件");
                    found.skipped += 1;
                }
            }
        }
        Ok(found.render())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stream_without_newline_and_split_unicode() {
        let data = "progress 68% 完成".as_bytes();
        assert_eq!(stream_preview(data), "progress 68% 完成");
        assert_eq!(stream_preview(&data[..data.len() - 1]), "progress 68% 完");
        assert!(!stream_preview(b"token=test-value").contains("test-value"));
    }
    #[test]
    fn grep_literal_regex_and_context() {
        let mut f = Results::default();
        f.collect(
            "/dir/config",
            "ABC\nA.C\nabc",
            &pattern("a.c", false, true).unwrap(),
        );
        assert_eq!(f.result, "/dir/config:2: A.C\n");
        f.collect("/log", "abc\nABC", &pattern("^A.C", true, false).unwrap());
        assert!(f.result.contains("/log:2: ABC"));
        assert!(pattern("[", true, false).is_err());
        f.collect(
            "/cfg",
            "password=fixture-pass",
            &pattern("password", false, false).unwrap(),
        );
        assert!(!f.render().contains("fixture-pass"));
    }
}
