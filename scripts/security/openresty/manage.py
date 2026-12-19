"""Host OpenResty only. Changes are tied to a freshly reviewed content digest."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

args = json.loads(sys.argv[1])
base = Path("/etc/bls-ops/security")
logdir = Path("/var/log/bls-ops")
event_file = logdir / "ip-events.jsonl"
manifest = base / "manifest.json"
conf_roots = ("/etc/nginx/", "/usr/local/openresty/nginx/conf/", "/etc/openresty/", "/usr/local/nginx/conf/")


def need(ok, message):
    if not ok:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def trusted(path, directory=False):
    need(path.resolve() == path, "路径含链接，自动接入已停止")
    for item in [path] + list(path.parents):
        st = item.stat()
        need(st.st_uid == 0 and st.st_mode & 0o022 == 0, "路径所有者或写权限不安全")
    need(path.is_dir() if directory else path.is_file(), "文件类型不支持")


def text(path):
    need(path.stat().st_size <= 1048576, "配置过大，请人工接入")
    return path.read_bytes().decode("utf-8")


def masters():
    rows = []
    for item in Path("/proc").iterdir():
        if not item.name.isdigit():
            continue
        try:
            cmd = (item / "cmdline").read_bytes().split(b"\0")[0].decode()
            if not cmd.startswith(("nginx: master process ", "openresty: master process ")):
                continue
            binary = (item / "exe").resolve(strict=True)
            if binary.name in ("nginx", "openresty"):
                rows.append((int(item.name), binary, cmd))
        except (OSError, UnicodeError):
            pass
    return rows


def log_status(path):
    try:
        if path.resolve(strict=True) != path:
            return "unsafe"
        if not path.is_file():
            return "not_file"
        # Check access as this SSH user, without reading any log content.
        fd = os.open(str(path), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            return "" if stat.S_ISREG(os.fstat(fd).st_mode) else "not_file"
        finally:
            os.close(fd)
    except (FileNotFoundError, NotADirectoryError):
        return "missing"
    except PermissionError:
        return "denied"
    except (RuntimeError, OSError):
        return "unavailable"


def probe():
    paths, issues = [], {}
    for path in (event_file, Path("/var/log/nginx/access.log"), Path("/usr/local/openresty/nginx/logs/access.log"),
                 Path("/var/log/auth.log"), Path("/var/log/secure"), Path("/var/log/nginx/error.log"),
                 Path("/var/log/ufw.log"), Path("/var/log/kern.log"), Path("/var/log/audit/audit.log"),
                 Path("/var/log/modsec_audit.log"), Path("/var/log/nginx/modsec_audit.log"),
                 Path("/var/log/apache2/modsec_audit.log"), Path("/var/log/httpd/modsec_audit.log"),
                 Path("/var/log/modsecurity/audit.log"), Path("/usr/local/openresty/nginx/logs/modsec_audit.log")):
        issue = log_status(path)
        if issue:
            issues[str(path)] = issue
        else:
            paths.append(str(path))
    if args.get("logsOnly"):
        return dict(paths=paths, issues=issues)
    info = dict(paths=paths, installed=False, sites=[], config="", mode="logs",
                note="没有发现可管理的宿主机 OpenResty，可选择已有日志", changes=[], token="")
    try:
        info["installed"] = manifest.is_file()
        master = masters()
        need(len(master) == 1, "需要唯一可识别的宿主机网关进程，可改用已有日志")
        pid, binary, cmd = master[0]
        trusted(binary)
        need(str(binary).startswith(("/usr/", "/opt/")), "不支持此网关程序路径")
        version = subprocess.run([str(binary), "-V"], capture_output=True, timeout=5).stderr.decode(errors="replace")
        need("openresty/" in version, "当前为普通 Nginx，请选择已有访问日志")
        info["mode"] = "openresty"
        need(not re.search(r'\s-p', cmd), "自定义 prefix 需要人工接入")
        custom = re.search(r'\s-c\s*([^\s]+)', cmd)
        default = re.search(r'--conf-path=([^\s]+)', version)
        conf = Path(custom[1] if custom else default[1] if default else str(binary.parent.parent / "conf/nginx.conf"))
        if not conf.is_absolute() and not custom:
            conf = binary.parent.parent / conf
        need(str(conf).startswith(conf_roots), "配置路径需要人工确认")
        trusted(conf)
        info["config"] = str(conf)
        need(os.geteuid() == 0, "安装或撤回需要已有管理员会话，不自动提权")
        if manifest.exists():
            trusted(manifest)
            saved = json.loads(text(manifest))
            need(saved["config"] == str(conf), "网关配置位置已变更，停止自动撤回")
            info["sites"] = [saved["site"]]
        else:
            files = candidates(conf, version)
            info["sites"] = sorted(files)
            need(files, "没有可自动接入的独立站点，保留原配置")
        site = args.get("site") or info["sites"][0]
        need(site in info["sites"], "所选站点不可用，请重新预览")
        info["site"] = site
        if info["installed"]:
            files = {}
            for item in saved["files"]:
                path = Path(item["path"])
                backup = base / item["backup"]
                need(str(path).startswith(conf_roots) and backup.parent == base, "备份路径异常")
                trusted(path)
                trusted(backup)
                need(digest(path.read_bytes()) == item["after"] and digest(backup.read_bytes()) == item["before"],
                     "安装后配置或备份已变化，请人工核对，禁止覆盖")
                files[path] = backup.read_bytes()
            for key in ("ip-watch.lua", "http.conf", "server.conf"):
                trusted(base / key)
                need(digest((base / key).read_bytes()) == saved[key], "采集脚本已变化，请人工核对")
            change = "撤回采集并恢复原配置，保留历史日志"
        else:
            path, start, preserve = files[site]
            source = text(path)
            insert = "\n        # BLS-OPS IP watch\n        " + preserve + "include /etc/bls-ops/security/server.conf;\n"
            files = {path: (source[:start] + insert + source[start:]).encode()}
            main = files.get(conf, conf.read_bytes()).decode()
            point = http_block(main)[0]
            files[conf] = (main[:point] + "\n    include /etc/bls-ops/security/http.conf;\n" + main[point:]).encode()
            need(not base.exists() and not base.is_symlink(), "采集目录已存在，停止覆盖")
            change = "备份并加入 HTTP 采集配置和所选站点日志"
        changes = [str(p) for p in files] + [str(base), str(logdir)]
        fingerprint = [(str(path), digest(path.read_bytes()), digest(data)) for path, data in files.items()]
        token = digest(json.dumps([site, pid, str(binary), fingerprint, args["assets"]], sort_keys=True).encode())
        info.update(changes=changes, note=change, token=token)
        if args.get("apply"):
            need(args["apply"] == token, "预览已过期，请重新核对")
            apply(pid, binary, conf, files, site, info["installed"], fingerprint)
            return dict(done=True, installed=not info["installed"], changes=changes, site=site)
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, UnicodeError) as e:
        info["note"] = str(e) if isinstance(e, ValueError) and not isinstance(e, UnicodeError) else "无法安全读取网关配置或重载失败，请核对后再操作"
        info["token"] = ""
    return info


# Parse only straightforward blocks. Never infer a vhost by matching inside comments.
def blocks(data):
    token = re.compile(r'''#[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[{};]|[^\s{};#'"]+''')
    stack, result, words = [], [], []
    for m in token.finditer(data):
        word = m[0]
        if word.startswith("#"):
            continue
        if word == "{":
            stack.append((" ".join(words), m.end(), []))
            words = []
        elif word == "}":
            need(stack and not words, "配置结构复杂，需要人工接入")
            name, start, directives = stack.pop()
            result.append((name, start, m.start(), directives, [s[0] for s in stack]))
        elif word == ";":
            if stack and words:
                stack[-1][2].append(" ".join(words))
            words = []
        else:
            words.append(word)
    need(not stack and not words, "配置解析不完整")
    return result


def http_block(data):
    matches = [(a, b, entries) for name, a, b, entries, parents in blocks(data) if name == "http" and not parents]
    need(len(matches) == 1, "需要唯一 http 配置块")
    return matches[0]


def candidates(conf, version):
    main = text(conf)
    start, end, entries = http_block(main)
    need("bls_ip_watch" not in main and "log_by_lua" not in main, "已有 Lua 日志钩子，请人工合并")
    logs = [s for s in entries if s.startswith("access_log ")]
    paths = [conf]
    for rule in entries:
        if rule.startswith("include "):
            value = rule[8:].strip("'\"")
            glob = Path(value) if value.startswith("/") else conf.parent / value
            if str(glob).startswith(conf_roots) and "*" not in str(glob.parent) and ".." not in glob.parts:
                paths += list(glob.parent.glob(glob.name))[:100]
    # Preserve Nginx's compiled access log when the main configuration uses
    # the implicit default. Unknown included HTTP directives require review.
    if not logs:
        includes = [line for line in entries if line.startswith("include ")]
        if all(line.endswith("mime.types") for line in includes):
            setting = re.search(r"--http-log-path=([A-Za-z0-9_./+-]+)(?=\s|$)", version)
            default_log = setting[1] if setting else "logs/access.log"
            logs = ["access_log " + default_log + " combined"]
    sites, duplicate = {}, set()
    for path in set(paths):
        if not path.is_file() or path.is_symlink() or path.suffix != ".conf":
            continue
        trusted(path)
        source = text(path)
        if "log_by_lua" in source or "bls-ops/security" in source:
            continue
        for name, a, b, entries, parents in blocks(source):
            if name != "server" or parents != (["http"] if path == conf else []):
                continue
            names = [s.split()[1] for s in entries if s.startswith("server_name ")]
            direct = [s for s in entries if s.startswith("access_log ")]
            if not names or not re.fullmatch(r"[\w.-]{1,180}", names[0]) or "access_log off" in (direct or logs):
                continue
            if any(s.startswith("include ") for s in entries):
                continue
            if not direct and (not logs or any("'" in s or '"' in s for s in logs)):
                continue
            ports = [s.split()[1] for s in entries if s.startswith("listen ")]
            site = names[0] + " · " + ", ".join(p for p in ports if re.fullmatch(r"[\w.:\[\]-]+", p))
            if site in sites:
                duplicate.add(site)
            preserve = "" if direct else "".join(s + ";\n        " for s in logs)
            sites[site] = (path, a, preserve)
    return {k: v for k, v in sites.items() if k not in duplicate}


def replace(path, data):
    # Copy metadata (including ACLs and security labels where supported).
    info = path.stat()
    fd, temp = tempfile.mkstemp(dir=str(path.parent))
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            os.fchown(f.fileno(), info.st_uid, info.st_gid)
            f.flush()
            os.fsync(f.fileno())
        shutil.copystat(str(path), temp)
        os.replace(temp, str(path))
    finally:
        if os.path.exists(temp):
            os.unlink(temp)


def children(pid):
    return set(Path("/proc/%s/task/%s/children" % (pid, pid)).read_text().split())


def reload_config(pid, binary, conf):
    run = subprocess.run([str(binary), "-t", "-c", str(conf)], capture_output=True, timeout=10)
    need(run.returncode == 0, "网关配置检查未通过")
    need(Path("/proc/%s/exe" % pid).resolve() == binary, "网关进程已变化")
    before = children(pid)
    os.kill(pid, signal.SIGHUP)
    for _ in range(40):
        time.sleep(.15)
        for child in children(pid) - before:
            try:
                if b"worker process" in Path("/proc/%s/cmdline" % child).read_bytes():
                    return
            except OSError:
                pass
    raise ValueError("未确认新工作进程启动")


def apply(pid, binary, conf, files, site, undo, fingerprint):
    lock = os.open(str(conf.parent), os.O_RDONLY | os.O_DIRECTORY)
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    os.umask(0o077)
    before = {p: p.read_bytes() for p in files}
    need(all(digest(before[Path(p)]) == old for p, old, new in fingerprint), "配置刚刚发生变化")
    if not undo:
        trusted(base.parent.parent, True)
        if not base.parent.exists():
            base.parent.mkdir(mode=0o755)
            base.parent.chmod(0o755)
        trusted(base.parent, True)
        trusted(logdir.parent, True)
        logdir.mkdir(exist_ok=True)
        trusted(logdir, True)
        need(not event_file.is_symlink(), "日志目标不能为链接")
        if event_file.exists():
            trusted(event_file)
            need(event_file.stat().st_mode & 0o007 == 0, "日志权限过宽")
        base.mkdir()
    changed = []
    try:
        if not undo:
            saved = dict(config=str(conf), site=site, files=[])
            for key, value in args["assets"].items():
                dest = base / key
                dest.write_bytes(value.encode())
                dest.chmod(0o644)
                saved[key] = digest(dest.read_bytes())
            for idx, (path, data) in enumerate(files.items()):
                backup = "backup-%d" % idx
                (base / backup).write_bytes(before[path])
                saved["files"].append(dict(path=str(path), backup=backup,
                                           before=digest(before[path]), after=digest(data)))
            manifest.write_text(json.dumps(saved))
            base.chmod(0o755)
        for path, data in files.items():
            need(path.read_bytes() == before[path], "配置在操作期间发生变化")
            replace(path, data)
            changed.append(path)
        reload_config(pid, binary, conf)
    except Exception:
        try:
            for path in reversed(changed):
                need(path.read_bytes() == files[path], "配置已变化")
                replace(path, before[path])
            if changed:
                reload_config(pid, binary, conf)
            if not undo:
                cleanup()
        except Exception:
            raise ValueError("恢复未确认，请立即核对网关配置和备份")
        raise ValueError("操作未完成，已恢复原配置")
    if undo:
        cleanup()


def cleanup():
    for name in ("ip-watch.lua", "server.conf", "http.conf", "backup-0", "backup-1", "manifest.json"):
        path = base / name
        if path.is_file() and not path.is_symlink():
            path.unlink()
    base.rmdir()


print(json.dumps(probe()))
