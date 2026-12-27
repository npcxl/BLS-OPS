//! Expose POSIX paths and web links for explicit clicks. Never dereference
//! Markdown destinations or load anything while rendering a reply.
use super::MarkdownBlock;
use markdown::{mdast::Node, to_mdast, ParseOptions};
use std::{collections::HashMap, sync::Arc};

pub type OpenPath = Arc<dyn Fn(&str, &mut gpui::Window, &mut gpui::App) + Send + Sync>;

#[derive(Debug, Default)]
pub struct PathLinks(HashMap<String, LinkedText>);

#[derive(Debug)]
pub(super) struct LinkedText {
    pub source: String,
    pub paths: Arc<Vec<String>>,
}

impl PathLinks {
    pub fn new<'a>(blocks: impl Iterator<Item = &'a MarkdownBlock>) -> Self {
        let mut links = Self::default();
        let mut add = |s: &String| {
            if (s.contains('/') || s.contains("www.")) && !links.0.contains_key(s) {
                if let Some(linked) = link_paths(s) {
                    links.0.insert(s.clone(), linked);
                }
            }
        };
        for block in blocks {
            match block {
                MarkdownBlock::Heading { text, .. }
                | MarkdownBlock::Ordered { text, .. }
                | MarkdownBlock::Bullet(text)
                | MarkdownBlock::Quote(text)
                | MarkdownBlock::Paragraph(text) => add(text),
                MarkdownBlock::Table { header, rows } => header
                    .iter()
                    .chain(rows.iter().flatten())
                    .for_each(&mut add),
                _ => {}
            }
        }
        links
    }

    pub(super) fn get(&self, raw: &str) -> Option<&LinkedText> {
        self.0.get(raw)
    }
}

fn path_char(c: char) -> bool {
    c.is_alphanumeric() || "/._~+@%=-".contains(c)
}

fn valid(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 4096
        && !path.contains("//")
        && !path.split('/').any(|s| matches!(s, "." | ".."))
        && path.chars().all(|c| path_char(c) || c == ' ')
}

fn web(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("www."))
        && !value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>\\\"".contains(c))
}
fn link_paths(raw: &str) -> Option<LinkedText> {
    let tree = to_mdast(raw, &ParseOptions::gfm()).ok()?;
    let mut stack = vec![&tree];
    let mut source = String::new();
    let mut paths = Vec::new();
    let mut cursor = 0;
    let mut link = |start: usize, end: usize, path: &str| {
        source.push_str(&raw[cursor..start]);
        if raw[start..end].starts_with(['[', '<']) {
            source.push_str(&raw[start..end]);
            cursor = end;
            paths.push(path.to_owned());
            return;
        }
        source.push('[');
        source.push_str(&raw[start..end]);
        source.push_str("](<");
        source.push_str(path);
        source.push_str(">)");
        cursor = end;
        paths.push(path.to_string());
    };
    while let Some(node) = stack.pop() {
        let Some(pos) = node.position() else { continue };
        let (a, b) = (pos.start.offset, pos.end.offset);
        match node {
            Node::InlineCode(code) if valid(&code.value) || web(&code.value) => {
                link(a, b, &code.value)
            }
            Node::Text(_) => {
                let text = &raw[a..b];
                // GFM doesn't autolink immediately after some Chinese punctuation.
                let mut skip = 0;
                for (i, c) in text.char_indices() {
                    if i < skip || !matches!(c, '/' | 'h' | 'H' | 'w' | 'W') {
                        continue;
                    }
                    let start = a + i;
                    if raw[..start]
                        .chars()
                        .next_back()
                        .is_some_and(|c| !c.is_whitespace() && !"（(【，。；：、‘“\"".contains(c))
                    {
                        continue;
                    }
                    let tail = &text[i..];
                    if c != '/' {
                        let len = tail
                            .find(|ch: char| {
                                ch.is_whitespace() || "<>，。；、）】’”！？\"`".contains(ch)
                            })
                            .unwrap_or(tail.len());
                        let url = tail[..len].trim_end_matches(['.', ',', ';', ')']);
                        if web(url) {
                            link(start, start + url.len(), url);
                            skip = i + url.len();
                        }
                        continue;
                    }
                    let len = tail.find(|c| !path_char(c)).unwrap_or(tail.len());
                    let path = tail[..len].trim_end_matches('.');
                    if path.len() > 1
                        && valid(path)
                        && tail[len..].chars().next().is_none_or(|c| {
                            c.is_whitespace() || "，。；、）】’”！？,;:!)]".contains(c)
                        })
                    {
                        link(start, start + path.len(), path);
                    }
                }
            }
            Node::Link(node) if web(&node.url) => {
                let url = node
                    .url
                    .trim_end_matches(['。', '，', '；', '！', '？', '）']);
                if raw[a..b].starts_with('[') || raw[a..b].starts_with('<') {
                    link(a, b, &node.url);
                } else if raw[a..b].starts_with(url) {
                    link(a, a + url.len(), url);
                }
            }
            // Do not promote a hidden href or any part of a URL/image to a file action.
            Node::Link(link_node)
                if valid(&link_node.url)
                    && matches!(link_node.children.as_slice(), [Node::Text(label)] if label.value == link_node.url) =>
            {
                link(a, b, &link_node.url);
            }
            Node::Link(_) | Node::LinkReference(_) | Node::Image(_) | Node::ImageReference(_) => {}
            _ => {
                if let Some(children) = node.children() {
                    stack.extend(children.iter().rev());
                }
            }
        }
    }
    if paths.is_empty() {
        return None;
    }
    source.push_str(&raw[cursor..]);
    Some(LinkedText {
        source,
        paths: Arc::new(paths),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locate_path_preserves_inline_code_and_resolves_multiple_targets() {
        let raw="定时任务 `/etc/cron.d/` 只有 `certbot`，备份 `/root/cron-backup/a.bak.123`，脚本 `/root/测试 文件.sh`，路径 /opt/demo/index.html。";
        let linked = link_paths(raw).unwrap();
        assert_eq!(
            *linked.paths,
            [
                "/etc/cron.d/",
                "/root/cron-backup/a.bak.123",
                "/root/测试 文件.sh",
                "/opt/demo/index.html"
            ]
        );
        let doc = to_mdast(&linked.source, &ParseOptions::gfm()).unwrap();
        let nodes = doc.children().unwrap()[0].children().unwrap();
        let targets = nodes
            .iter()
            .filter_map(|node| {
                if let Node::Link(link) = node {
                    Some(link.url.clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(targets, *linked.paths);
        assert!(nodes.iter().any(|node|matches!(node,Node::Link(link) if matches!(link.children.first(),Some(Node::InlineCode(_))))));
        assert_eq!(
            *link_paths("[/etc/hosts](/etc/hosts)").unwrap().paths,
            ["/etc/hosts"]
        );
    }
    #[test]
    fn locate_path_and_web_targets_are_separate() {
        let raw="已部署：https://example.org/test.html。 文件 `/srv/test.html` 和 [查看](https://example.org/status)";
        let result = link_paths(raw).unwrap();
        assert_eq!(
            *result.paths,
            [
                "https://example.org/test.html",
                "/srv/test.html",
                "https://example.org/status"
            ]
        );
        assert_eq!(
            *link_paths("https://example.org/test/").unwrap().paths,
            ["https://example.org/test/"]
        );
        assert_eq!(
            *link_paths("`https://example.org/x`").unwrap().paths,
            ["https://example.org/x"]
        );
    }
    #[test]
    fn locate_path_ignores_hidden_destinations_and_commands() {
        for raw in [
            "[bad](javascript:alert)",
            "![图](https://example.org/image.png)",
            "[查看](/srv/private)",
            "![图](/logo.png)",
            "`grep /srv/site`",
            "`/etc/../root`",
            "//host/path",
            "./test/index.html",
            "`cat /etc/config | head`",
            "/var/../etc/passwd",
        ] {
            assert!(link_paths(raw).is_none(), "{raw}");
        }
        let blocks = crate::markdown::parse_blocks("```sh\ncat /tmp/file\n```");
        assert!(PathLinks::new(blocks.iter()).0.is_empty());
    }
}
