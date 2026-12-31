//! Bounded local display receipts. Model context retains its separate token budget.
pub(super) fn tail_truncate(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let skip = count - max_chars;
    let tail: String = text.chars().skip(skip).collect();
    format!("…（前 {skip} 字符已省略，保留尾部）\n{tail}")
}

pub(super) fn display(
    tool: &str,
    summary: &str,
    success: bool,
    content: &str,
    service_card: Option<String>,
) -> String {
    if success && tool == "service_snapshot" {
        return service_card.unwrap_or_else(|| content.to_owned());
    }
    // Keep the column header and complete rows for the read-only Service preview.
    // Even a partial receipt must never look like a complete inventory.
    if success
        && tool == "run_command"
        && summary.contains("kubectl")
        && summary.contains("get")
        && content.contains("CLUSTER-IP")
        && content.contains("PORT(S)")
    {
        const MAX: usize = 12_000;
        if content.len() <= MAX {
            return content.to_owned();
        }
        if let Some(end) = content.as_bytes()[..MAX].iter().rposition(|b| *b == b'\n') {
            return format!("{}\n…（仅保留部分结果）", &content[..end]);
        }
    }
    tail_truncate(content, 2000)
}

#[test]
fn kubectl_preview_preserves_headers_and_marks_truncation_without_changing_other_receipts() {
    let header = "exit_code: 0\ntruncated: false\n--- stdout ---\nNAME TYPE CLUSTER-IP EXTERNAL-IP PORT(S) AGE\n";
    let content = format!(
        "{header}{}\n--- stderr ---\n",
        "服务 ClusterIP 10.0.1.1 <none> 80/TCP 2d\n".repeat(500)
    );
    let receipt = display("run_command", "kubectl get svc", true, &content, None);
    assert!(receipt.starts_with(header) && receipt.ends_with("…（仅保留部分结果）"));
    assert!(receipt.len() < 12100);
    for (command, success) in [("kubectl get svc", false), ("cat output", true)] {
        assert_eq!(
            display("run_command", command, success, &content, None),
            tail_truncate(&content, 2000)
        );
    }
}
