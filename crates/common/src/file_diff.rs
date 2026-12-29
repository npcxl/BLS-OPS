//! Shared line comparison for the native editor and the migration source.
use serde::{Deserialize, Serialize};

/// Diff 的行数上限：再大就不在界面里逐行渲染（避免一次生成几万个节点）。
const MAX_DIFF_LINES: usize = 20_000;

/// 差异计算的内存预算。大文件优先尝试带状动态规划，避免把少数修改误计成整段替换。
const MAX_LCS_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffKind {
    Context,
    Add,
    Del,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    /// 旧文件行号（新增行为 `None`）。
    pub old_no: Option<u32>,
    /// 新文件行号（删除行为 `None`）。
    pub new_no: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub hunks: Vec<DiffHunk>,
    pub additions: u32,
    pub deletions: u32,
    /// 未修改行总数（界面据此显示「N unmodified lines」）。
    pub unchanged: u32,
    /// 内容太大 / 太散，没有逐行比较。
    pub too_large: bool,
    pub note: Option<String>,
}

/// 按行切分：末尾换行不算额外一行，空行保留。
fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal,
    Add,
    Del,
}

type Step = (Op, usize, usize);

/// A script with at most k insertions and deletions cannot stray more than k
/// columns from the diagonal. Only accept results within that exact bound.
fn sparse_script(a: &[&str], b: &[&str], offset: usize) -> Option<Vec<Step>> {
    let rows = a.len() + 1;
    let k = ((MAX_LCS_CELLS / rows).saturating_sub(3) / 2).min(128);
    if a.len().abs_diff(b.len()) > k {
        return None;
    }
    let width = 2 * k + 3; // one sentinel at either edge
    let cell = |i: usize, j: usize| i * width + (k + 1 + j - i);
    let mut cost = vec![(k + 1) as u16; rows * width];
    for i in (0..rows).rev() {
        for j in (i.saturating_sub(k)..=b.len().min(i + k)).rev() {
            let pos = cell(i, j);
            cost[pos] = if i == a.len() {
                (b.len() - j) as u16
            } else if j == b.len() {
                (a.len() - i) as u16
            } else if a[i] == b[j] {
                cost[pos + width]
            } else {
                1 + cost[pos + width - 1].min(cost[pos + 1])
            };
        }
    }
    if cost[cell(0, 0)] as usize > k {
        return None;
    }
    let (mut i, mut j) = (0, 0);
    let mut ops = Vec::with_capacity(a.len().max(b.len()));
    while i < a.len() || j < b.len() {
        let pos = cell(i, j);
        let op = if i < a.len() && j < b.len() && a[i] == b[j] {
            Op::Equal
        } else if j == b.len() || (i < a.len() && cost[pos + width - 1] <= cost[pos + 1]) {
            Op::Del
        } else {
            Op::Add
        };
        ops.push((op, i + offset, j + offset));
        i += usize::from(op != Op::Add);
        j += usize::from(op != Op::Del);
    }
    Some(ops)
}

/// Return whether the middle had to be presented as a block replacement.
fn edit_script(a: &[&str], b: &[&str]) -> (Vec<Step>, bool) {
    let mut block = false;
    // 先剥掉公共前后缀：配置文件的改动通常只占几行，剥完规模会小一个量级。
    let mut start = 0usize;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let mut end = 0usize;
    while end < a.len() - start
        && end < b.len() - start
        && a[a.len() - 1 - end] == b[b.len() - 1 - end]
    {
        end += 1;
    }
    let mut ops: Vec<(Op, usize, usize)> = Vec::with_capacity(a.len() + b.len());
    for index in 0..start {
        ops.push((Op::Equal, index, index));
    }
    let mid_a = &a[start..a.len() - end];
    let mid_b = &b[start..b.len() - end];
    if !mid_a.is_empty() && !mid_b.is_empty() {
        let cells = mid_a.len().saturating_mul(mid_b.len());
        if cells <= MAX_LCS_CELLS {
            let width = mid_b.len() + 1;
            let mut table = vec![0u32; (mid_a.len() + 1) * width];
            for i in (0..mid_a.len()).rev() {
                for j in (0..mid_b.len()).rev() {
                    table[i * width + j] = if mid_a[i] == mid_b[j] {
                        table[(i + 1) * width + j + 1] + 1
                    } else {
                        table[(i + 1) * width + j].max(table[i * width + j + 1])
                    };
                }
            }
            let (mut i, mut j) = (0usize, 0usize);
            while i < mid_a.len() && j < mid_b.len() {
                if mid_a[i] == mid_b[j] {
                    ops.push((Op::Equal, start + i, start + j));
                    i += 1;
                    j += 1;
                } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
                    ops.push((Op::Del, start + i, start + j));
                    i += 1;
                } else {
                    ops.push((Op::Add, start + i, start + j));
                    j += 1;
                }
            }
            while i < mid_a.len() {
                ops.push((Op::Del, start + i, start + j));
                i += 1;
            }
            while j < mid_b.len() {
                ops.push((Op::Add, start + i, start + j));
                j += 1;
            }
        } else if let Some(sparse) = sparse_script(mid_a, mid_b, start) {
            ops.extend(sparse);
        } else {
            block = true;
            for index in 0..mid_a.len() {
                ops.push((Op::Del, start + index, start));
            }
            for index in 0..mid_b.len() {
                ops.push((Op::Add, start + mid_a.len(), start + index));
            }
        }
    } else {
        for index in 0..mid_a.len() {
            ops.push((Op::Del, start + index, start));
        }
        for index in 0..mid_b.len() {
            ops.push((Op::Add, start, start + index));
        }
    }
    for index in 0..end {
        ops.push((Op::Equal, a.len() - end + index, b.len() - end + index));
    }
    (ops, block)
}

/// 生成统一 Diff：每段带 3 行上下文，靠近的改动合并成一段。
pub fn diff_lines(before: &str, after: &str) -> FileDiff {
    let a = split_lines(before);
    let b = split_lines(after);
    if a.len() + b.len() > MAX_DIFF_LINES {
        return FileDiff {
            hunks: Vec::new(),
            additions: b.len() as u32,
            deletions: a.len() as u32,
            unchanged: 0,
            too_large: true,
            note: Some(format!("文件超过 {MAX_DIFF_LINES} 行，未逐行比较")),
        };
    }

    let (script, block) = edit_script(&a, &b);
    let mut additions = 0u32;
    let mut deletions = 0u32;
    let mut unchanged = 0u32;
    let mut numbered: Vec<(Op, String, Option<u32>, Option<u32>)> =
        Vec::with_capacity(script.len());
    for (op, old_index, new_index) in script {
        match op {
            Op::Equal => {
                unchanged += 1;
                numbered.push((
                    Op::Equal,
                    a[old_index].to_string(),
                    Some(old_index as u32 + 1),
                    Some(new_index as u32 + 1),
                ));
            }
            Op::Del => {
                deletions += 1;
                numbered.push((
                    Op::Del,
                    a[old_index].to_string(),
                    Some(old_index as u32 + 1),
                    None,
                ));
            }
            Op::Add => {
                additions += 1;
                numbered.push((
                    Op::Add,
                    b[new_index].to_string(),
                    None,
                    Some(new_index as u32 + 1),
                ));
            }
        }
    }

    // 需要展示的下标：有改动的行 + 前后 3 行上下文，重叠区间合并。
    const CONTEXT: usize = 3;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (index, (op, ..)) in numbered.iter().enumerate() {
        if *op == Op::Equal {
            continue;
        }
        let from = index.saturating_sub(CONTEXT);
        let to = (index + CONTEXT).min(numbered.len().saturating_sub(1));
        match ranges.last_mut() {
            Some((_, last_to)) if from <= *last_to + 1 => *last_to = (*last_to).max(to),
            _ => ranges.push((from, to)),
        }
    }

    let mut hunks = Vec::new();
    for (from, to) in ranges {
        let slice = &numbered[from..=to];
        let old_start = slice
            .iter()
            .find_map(|(op, _, old, _)| (*op != Op::Add).then_some(*old).flatten())
            .unwrap_or(0);
        let new_start = slice
            .iter()
            .find_map(|(op, _, _, new)| (*op != Op::Del).then_some(*new).flatten())
            .unwrap_or(0);
        let old_lines = slice.iter().filter(|(op, ..)| *op != Op::Add).count() as u32;
        let new_lines = slice.iter().filter(|(op, ..)| *op != Op::Del).count() as u32;
        let lines = slice
            .iter()
            .map(|(op, text, old, new)| DiffLine {
                kind: match op {
                    Op::Equal => DiffKind::Context,
                    Op::Add => DiffKind::Add,
                    Op::Del => DiffKind::Del,
                },
                text: text.clone(),
                old_no: *old,
                new_no: *new,
            })
            .collect();
        hunks.push(DiffHunk {
            old_start,
            old_lines,
            new_start,
            new_lines,
            lines,
        });
    }

    FileDiff {
        hunks,
        additions,
        deletions,
        unchanged,
        too_large: false,
        note: block.then(|| "改动范围较大，按整段替换展示".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_diff_matches_small_exact_scripts_and_marks_unresolved_blocks() {
        let inputs = [
            "",
            "a",
            "b",
            "a\nb",
            "a\nb\na",
            "b\na\nb",
            "a\na\na",
            "b\na\na\nb",
        ];
        for x in inputs {
            for y in inputs {
                let (a, b) = (split_lines(x), split_lines(y));
                let ops = sparse_script(&a, &b, 0).unwrap();
                let (mut i, mut j) = (0, 0);
                for &(op, old, new) in &ops {
                    assert_eq!((old, new), (i, j));
                    if op == Op::Equal {
                        assert_eq!(a[i], b[j]);
                    }
                    i += usize::from(op != Op::Add);
                    j += usize::from(op != Op::Del);
                }
                assert_eq!((i, j), (a.len(), b.len()));
                assert_eq!(ops.len(), edit_script(&a, &b).0.len());
            }
        }
        let diff = diff_lines(&"old\n".repeat(2200), &"new\n".repeat(2200));
        assert!(diff.note.is_some());
    }

    #[test]
    fn distant_edits_keep_thousands_of_unchanged_lines() {
        let middle = "same\n".repeat(3_000);
        let diff = diff_lines(&format!("old\n{middle}end"), &format!("new\n{middle}last"));
        assert_eq!(
            (diff.additions, diff.deletions, diff.unchanged),
            (2, 2, 3000)
        );
        assert_eq!(diff.hunks.len(), 2);
        assert_eq!(
            diff.hunks.last().unwrap().lines.last().unwrap().new_no,
            Some(3002)
        );
    }

    #[test]
    fn distant_insertions_and_deletions_preserve_old_and_new_coordinates() {
        let middle = "same\n".repeat(2500);
        let a = format!("common\n{middle}ending");
        let b = format!("common\nadded\nmore\n{middle}ending\nlast");
        let forward = diff_lines(&a, &b);
        assert_eq!(
            (forward.additions, forward.deletions, forward.unchanged),
            (3, 0, 2502)
        );
        let backward = diff_lines(&b, &a);
        assert_eq!(
            (backward.additions, backward.deletions, backward.unchanged),
            (0, 3, 2502)
        );
        assert_eq!(forward.hunks[1].lines.last().unwrap().new_no, Some(2505));
        assert_eq!(backward.hunks[1].lines.last().unwrap().old_no, Some(2505));
    }
}
