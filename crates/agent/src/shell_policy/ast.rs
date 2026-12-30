//! Bash grammar supplies structure. The token reader only decodes the words
//! of one leaf command; it does not decide which branches can run.
use super::{
    assignments, base_name, classify_segment, impact, segment_without_env, split, unknown, write,
    CommandRisk,
};
use std::cell::Cell;
use tree_sitter::{ParseOptions, Parser};

const MAX_BYTES: usize = 64 * 1024;
const MAX_NODES: usize = 8192;
thread_local! { static DEPTH:Cell<u8>=const {Cell::new(0)}; }

#[derive(Default)]
struct Program {
    commands: Vec<Vec<String>>,
    special: Option<CommandRisk>,
}

fn merge(result: &mut Option<CommandRisk>, risk: CommandRisk) {
    let score = |r: &CommandRisk| match r {
        CommandRisk::ReadOnly => 0,
        CommandRisk::Write { severe: false, .. } => 1,
        CommandRisk::Unknown { .. } => 2,
        CommandRisk::Write { severe: true, .. } => 3,
    };
    if score(&risk) > result.as_ref().map_or(0, score) {
        *result = Some(risk)
    }
}

fn parse(input: &str) -> Result<Program, String> {
    if input.trim().is_empty() || input.len() > MAX_BYTES || input.contains('\0') {
        return Err("命令为空、过长或含无效字符，请拆分后重新核实。".into());
    }
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_bash::LANGUAGE.into())
        .map_err(|_| "无法加载 Bash 语法")?;
    // Limit parser work before the AST node and nesting limits can run.
    let started = std::time::Instant::now();
    let mut cancelled =
        |_: &tree_sitter::ParseState| started.elapsed() > std::time::Duration::from_millis(150);
    let options = ParseOptions::new().progress_callback(&mut cancelled);
    let tree = parser
        .parse_with_options(
            &mut |offset, _| input.as_bytes().get(offset..).unwrap_or_default(),
            None,
            Some(options),
        )
        .ok_or("解析命令超时，请拆分后核实。")?;
    let root = tree.root_node();
    if root.has_error() {
        return Err("Shell 语法不完整或无法可靠解析，请拆分并核实。".into());
    }
    let mut program = Program::default();
    let mut stack = vec![(root, 0)];
    let mut visited = 0;
    while let Some((node, depth)) = stack.pop() {
        visited += 1;
        if visited > MAX_NODES || depth > 64 {
            return Err("命令嵌套过深或步骤过多，请拆分。".into());
        }
        let text = &input[node.byte_range()];
        let kind = node.kind();
        let part = match kind {
            "command" => {
                if let Some(name) = node.child_by_field_name("name") {
                    let raw = &input[name.byte_range()];
                    if raw.contains(['$', '\x60', '*', '?', '[']) && raw != "[" && raw != "[[" {
                        merge(
                            &mut program.special,
                            unknown("无法静态确认动态展开后的可执行程序"),
                        );
                    }
                }
                true
            }
            "variable_assignment" => !node.parent().is_some_and(|p| {
                matches!(p.kind(), "command" | "declaration_command" | "subscript")
            }),
            "file_redirect" => !node.parent().is_some_and(|p| p.kind() == "command"),
            "declaration_command" | "unset_command" => true,
            "command_substitution" | "heredoc_redirect" | "herestring_redirect" => {
                merge(
                    &mut program.special,
                    write("含命令替换或脚本输入，已检查内部步骤。"),
                );
                false
            }
            "while_statement" => {
                merge(&mut program.special, write("循环可能持续占用服务器。"));
                false
            }
            "for_statement" | "if_statement" | "case_statement" | "test_command" => {
                if kind == "test_command" {
                    program.commands.push(vec!["test".into()])
                }
                false
            }
            "process_substitution"
            | "function_definition"
            | "ansi_c_string"
            | "translated_string"
            | "c_style_for_statement"
            | "subscript"
            | "&" => {
                merge(
                    &mut program.special,
                    unknown("脚本包含动态运行环境、进程替换或后台任务，请核实实际影响。"),
                );
                false
            }
            "compound_statement" if text.starts_with("((") => {
                merge(&mut program.special, write("Shell 算术语句可能更改变量。"));
                false
            }
            _ => false,
        };
        if part {
            // Even an unresolved redirect must not hide a mandatory deny
            // or a more serious action elsewhere in the program.
            match split::split_command(text) {
                Ok(parsed) => program.commands.extend(parsed.segments),
                Err(reason) => merge(&mut program.special, unknown(reason)),
            }
        }
        // Walk even the arguments and here-doc bodies: command substitutions
        // can occur there. Quoted literal content never becomes a command.
        if node.child_count() + stack.len() > MAX_NODES {
            return Err("命令参数过多，请拆分。".into());
        }
        for index in (0..node.child_count()).rev() {
            if let Some(child) = node.child(index) {
                stack.push((child, depth + 1))
            }
        }
    }
    Ok(program)
}

fn locale_env(args: &[String]) -> Option<&[String]> {
    let mut it = args;
    while let Some((word, rest)) = it.split_first() {
        let Some((name, value)) = word.split_once('=') else {
            break;
        };
        if !matches!(name, "LANG" | "LC_ALL" | "LC_CTYPE" | "LC_MESSAGES" | "TZ")
            || value.is_empty()
            || !value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return None;
        }
        it = rest;
    }
    (it.len() < args.len() && !it.is_empty() && !it[0].starts_with('-')).then_some(it)
}

fn classify_words(words: &[String]) -> CommandRisk {
    if words.is_empty() {
        return unknown("命令内容为空");
    }
    if words.len() > 512 {
        return unknown("命令参数过多，请拆分核实");
    }
    let Some(argv) = segment_without_env(words) else {
        return assignments::classify(words);
    };
    match argv[0].as_str() {
        ":" if argv.len() == words.len() => CommandRisk::ReadOnly,
        "env" if argv.len() == words.len() => match locale_env(&argv[1..]) {
            Some(inner) => classify_segment(inner),
            None => classify_segment(words),
        },
        _ => classify_segment(words),
    }
}

pub(super) fn classify(input: &str) -> CommandRisk {
    // Inline shells are parsed recursively by devops::classify_shell.
    DEPTH.with(|depth| {
        let old = depth.get();
        if old >= 8 {
            return unknown("内联 shell 嵌套过深，无法确定执行范围");
        }
        depth.set(old + 1);
        let result = classify_inner(input);
        depth.set(old);
        result
    })
}

fn classify_inner(input: &str) -> CommandRisk {
    let program = match parse(input) {
        Ok(p) => p,
        Err(e) => return unknown(e),
    };
    if program.commands.is_empty() {
        return program
            .special
            .unwrap_or_else(|| unknown("没有可判定的命令"));
    }
    let mut merged = program.special;
    let mut locations = super::paths::Locations::default();
    for (i, segment) in program.commands.iter().enumerate() {
        // An exact swap gets recovery guidance. It is never a write grant.
        let swap = segment.first().is_some_and(|s| s == "rm")
            && program.commands.get(i + 1).is_some_and(|next| {
                impact::replace_build_output(segment, next)
                    && input.trim() == format!("{} && {}", segment.join(" "), next.join(" "))
            });
        let risk = if swap {
            unknown("不能仅凭 dist 或 build 目录名确认可以删除。先核对产物、当前版本和可恢复的备份，优先使用保留旧版的切换操作。")
        } else {
            classify_words(segment)
        };
        if let Some(argv) = segment_without_env(segment) {
            if !locations.observe(argv)
                && matches!(risk, CommandRisk::Write { severe: false, .. })
                && locations.touches(&argv[1..], impact::critical_path)
            {
                merge(
                    &mut merged,
                    super::severe_write("写入可能涉及系统或访问配置，请核对实际路径。"),
                );
            }
        }
        merge(&mut merged, risk);
    }
    merged.unwrap_or(CommandRisk::ReadOnly)
}

/// Canonical views for additional restrictions only. Never use these views
/// to grant an allow-list exception or to construct an executable string.
pub(crate) fn command_words(input: &str) -> Vec<Vec<String>> {
    let mut result = Vec::new();
    let mut jobs = vec![(input.to_owned(), 0)];
    let mut remaining = MAX_BYTES * 2;
    while let Some((text, level)) = jobs.pop() {
        if level > 8 || text.len() > remaining {
            continue;
        }
        remaining -= text.len();
        let Ok(program) = parse(&text) else { continue };
        for words in program.commands {
            let mut args = words.as_slice();
            for _ in 0..8 {
                let Some(argv) = segment_without_env(args) else {
                    break;
                };
                let mut norm = argv.to_vec();
                let exe = base_name(&argv[0]);
                norm[0] = exe.to_string();
                if matches!(exe, "git" | "docker" | "podman" | "systemctl" | "kubectl") {
                    let flags = if exe == "git" {
                        &["-C", "-c", "--git-dir", "--work-tree"][..]
                    } else {
                        super::flags_with_value(exe)
                    };
                    if let Some((verb, rest)) = super::verb_and_rest(&argv[1..], flags) {
                        if rest.len() + 2 < norm.len() {
                            let mut short = vec![exe.to_owned(), verb.to_owned()];
                            short.extend_from_slice(rest);
                            result.push(short);
                        }
                    }
                }
                result.push(norm);
                match exe {
                    "sudo" | "doas" | "env" | "command" | "timeout" | "nohup" | "nice"
                    | "stdbuf" | "ionice" | "xargs" => {
                        let mut tail = &argv[1..];
                        while let Some((flag, rest)) = tail.split_first() {
                            if !flag.starts_with('-') {
                                break;
                            }
                            let flag = flag.as_str();
                            let takes_value = match exe {
                                "sudo" | "doas" => matches!(
                                    flag,
                                    "-u" | "-g"
                                        | "-p"
                                        | "-C"
                                        | "-h"
                                        | "-T"
                                        | "-D"
                                        | "--user"
                                        | "--group"
                                        | "--chdir"
                                ),
                                "nice" => matches!(flag, "-n" | "--adjustment"),
                                "ionice" => matches!(flag, "-n" | "-c"),
                                "timeout" => {
                                    matches!(flag, "-s" | "-k" | "--signal" | "--kill-after")
                                }
                                "stdbuf" => matches!(flag, "-i" | "-o" | "-e"),
                                "env" => matches!(flag, "-u" | "-C" | "--unset" | "--chdir"),
                                "xargs" => matches!(
                                    flag,
                                    "-I" | "-J"
                                        | "-L"
                                        | "-n"
                                        | "-P"
                                        | "-s"
                                        | "-d"
                                        | "-E"
                                        | "-a"
                                        | "--replace"
                                        | "--max-args"
                                        | "--max-procs"
                                        | "--delimiter"
                                        | "--arg-file"
                                ),
                                _ => false,
                            };
                            tail = if takes_value {
                                rest.get(1..).unwrap_or_default()
                            } else {
                                rest
                            };
                        }
                        if exe == "timeout" {
                            tail = tail.get(1..).unwrap_or_default()
                        }
                        args = tail;
                    }
                    "bash" | "sh" | "zsh" | "ash" | "dash" => {
                        if let Some(pair) = argv[1..]
                            .windows(2)
                            .find(|pair| pair[0].starts_with('-') && pair[0].contains('c'))
                        {
                            jobs.push((pair[1].clone(), level + 1));
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
    }
    result
}
