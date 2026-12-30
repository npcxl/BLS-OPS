//! Only explicit list, test and stdout modes may inspect archives without a write grant.
//! The archive operand is consumed separately so an option value cannot supply the mode.
use super::{unknown, CommandRisk};

pub(super) fn classify(exe: &str, args: &[String]) -> Option<CommandRisk> {
    let read = match exe {
        "tar" | "gtar" | "bsdtar" => {
            if args.iter().any(|a| {
                [
                    "--checkpoint-action",
                    "--to-command",
                    "--use-compress-program",
                    "--rsh-command",
                    "--rmt-command",
                    "--info-script",
                    "--new-volume-script",
                    "--files-from",
                    "--listed-incremental",
                ]
                .iter()
                .any(|flag| a.starts_with(flag))
                    || (a.starts_with('-')
                        && !a.starts_with("--")
                        && a.contains(['I', 'F', 'T', 'g']))
            }) {
                return Some(unknown(
                    "tar 参数可能运行外部命令、读取额外选项或更新快照，请核对。",
                ));
            }
            tar_list(args)
        }
        "unzip" | "zipinfo" => zip_query(exe, args),
        "7z" | "7zz" | "7za" => {
            matches!(args.first().map(String::as_str), Some("l" | "t"))
                && args[1..].iter().all(|s| {
                    !s.starts_with('-')
                        || matches!(
                            s.as_str(),
                            "-slt" | "-ba" | "-bd" | "-bso0" | "-bsp0" | "-bse0"
                        )
                })
        }
        "gzip" | "gunzip" | "bzip2" | "bunzip2" | "xz" | "unxz" | "zstd" | "unzstd" | "zcat"
        | "gzcat" | "bzcat" | "xzcat" | "lzcat" | "zstdcat" => compressed_query(exe, args),
        // zipgrep can be a shell script. Limit it to literal patterns and archives.
        "zipgrep" => {
            let plain = |v: &str| {
                !v.is_empty()
                    && !v.starts_with('-')
                    && v.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/_-.@".contains(&c))
            };
            let rest = match args.first().map(String::as_str) {
                Some("-l" | "-i" | "-n" | "-c") => &args[1..],
                _ => args,
            };
            matches!(rest,[pattern,file] if plain(pattern)&&plain(file))
        }
        _ => return None,
    };
    read.then_some(CommandRisk::ReadOnly)
}

fn tar_list(args: &[String]) -> bool {
    let mut listing = false;
    let mut archive = false;
    let mut next_file = false;
    let mut literal = false;
    for (index, arg) in args.iter().enumerate() {
        if next_file {
            if arg.starts_with('-') && arg != "-" || arg.contains(':') || arg.is_empty() {
                return false;
            }
            archive = true;
            next_file = false;
            continue;
        }
        if literal {
            continue;
        }
        match arg.as_str() {
            "--" => {
                literal = true;
                continue;
            }
            "--list" => {
                listing = true;
                continue;
            }
            "--file" => {
                next_file = true;
                continue;
            }
            "--gzip" | "--xz" | "--bzip2" | "--zstd" | "--verbose" | "--numeric-owner"
            | "--full-time" | "--utc" | "--force-local" | "--wildcards" | "--no-wildcards" => {
                continue
            }
            flag if flag.starts_with("--file=") => {
                if flag.len() == 7 || flag.contains(':') {
                    return false;
                }
                archive = true;
                continue;
            }
            flag if flag.starts_with("--") => return false,
            _ => {}
        }
        // Accept both "tar tzvf file" and "tar -tzvf file", never infer a
        // listing operation from a later member name, or the suffix after -f.
        let cluster = match arg.strip_prefix('-') {
            Some(value) => value,
            None if index == 0 => arg.as_str(),
            None => continue,
        };
        for (offset, flag) in cluster.char_indices() {
            match flag {
                't' => listing = true,
                'f' => {
                    let file = &cluster[offset + 1..];
                    if file.contains(':') || (!arg.starts_with('-') && !file.is_empty()) {
                        return false;
                    }
                    next_file = file.is_empty();
                    archive |= !next_file;
                    break;
                }
                'z' | 'j' | 'J' | 'v' | 'O' | 'a' => (),
                _ => return false,
            }
        }
    }
    listing && archive && !next_file
}

fn zip_query(exe: &str, args: &[String]) -> bool {
    let mut query = exe == "zipinfo";
    let mut archive_seen = false;
    for arg in args {
        if let Some(flags) = arg.strip_prefix('-') {
            if flags.is_empty() || archive_seen {
                return false;
            }
            for flag in flags.chars() {
                match flag {
                    'l' | 't' | 'v' | 'Z' | 'p' | 'c' => query = true,
                    'q' => (),
                    '1' | '2' | 'h' | 'm' | 's' | 'T'
                        if exe == "zipinfo"
                            || args.first().is_some_and(|a| a.starts_with("-Z")) =>
                    {
                        ()
                    }
                    _ => return false,
                }
            }
        } else {
            archive_seen = true;
        }
    }
    query && archive_seen
}

fn compressed_query(exe: &str, args: &[String]) -> bool {
    let mut inspect = exe.ends_with("cat");
    for arg in args {
        match arg.as_str() {
            "--" => break,
            "--test" | "--list" | "--stdout" | "--to-stdout" => inspect = true,
            "--decompress" | "--verbose" | "--quiet" => (),
            v if v.starts_with('-') => {
                for flag in v[1..].chars() {
                    match flag {
                        't' | 'c' => inspect = true,
                        'l' if !matches!(exe, "zstd" | "unzstd" | "bzip2" | "bunzip2") => {
                            inspect = true
                        }
                        'd' | 'v' | 'q' => (),
                        _ => return false,
                    }
                }
            }
            _ => (),
        }
    }
    inspect
}
