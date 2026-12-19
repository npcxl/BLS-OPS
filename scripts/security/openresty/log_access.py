"""Prepare a known audit log or allow the connected account to read one log.
Only run through a session-bound, reviewed security_log_access request.
"""
import errno
import hashlib
import json
import os
from pathlib import Path
import pwd
import re
import stat
import subprocess
import sys

WAF = {
    "/var/log/modsec_audit.log", "/var/log/nginx/modsec_audit.log",
    "/var/log/apache2/modsec_audit.log", "/var/log/httpd/modsec_audit.log",
    "/var/log/modsecurity/audit.log", "/usr/local/openresty/nginx/logs/modsec_audit.log",
}
KNOWN = {
    "waf": WAF,
    "auth": {"/var/log/auth.log", "/var/log/secure"},
    "firewall": {"/var/log/kern.log", "/var/log/ufw.log"},
    "audit": {"/var/log/audit/audit.log"},
    "access": {"/var/log/nginx/access.log", "/usr/local/openresty/nginx/logs/access.log"},
    "service": {"/var/log/nginx/error.log"},
}


def need(condition, message):
    if not condition:
        raise ValueError(message)


def config_hint(path):
    # These are hints only. A snippet on disk cannot prove that a running
    # process loaded it or that it is currently emitting usable audit data.
    paths = set()
    for name in ("/etc/modsecurity/modsecurity.conf", "/etc/nginx/modsec/modsecurity.conf",
                 "/etc/nginx/modsecurity/modsecurity.conf", "/etc/httpd/conf.d/mod_security.conf",
                 "/etc/modsecurity.d/modsecurity.conf", "/etc/nginx/modsecurity.conf"):
        try:
            p = Path(name)
            if p.resolve(strict=True) != p or not p.is_file() or p.stat().st_uid != 0:
                continue
            with p.open("r", errors="replace") as f:
                text = f.read(524288)
            paths.update(re.findall(r"""(?im)^\s*SecAuditLog\s+["']?(/[^\s"'#]+)""", text))
        except (OSError, RuntimeError):
            continue
    if paths and path not in paths:
        raise ValueError("检测到其他 SecAuditLog 路径，请核对实际配置后再创建。")
    return bool(paths)


def verify_parent(path):
    chain = []
    for p in reversed(path.parents):
        info = p.lstat()
        need(stat.S_ISDIR(info.st_mode) and info.st_uid == 0 and not info.st_mode & 0o022,
             "上级目录含链接或可被其他账号修改，无法安全授权。")
        chain.append((info.st_dev, info.st_ino))
    return chain


def fingerprint(st):
    return [st.st_dev, st.st_ino, st.st_uid, st.st_gid, st.st_mode, st.st_nlink]


def plan(source, name):
    need(name in KNOWN.get(source, ()), "仅支持已识别的系统日志路径。")
    path = Path(name)
    uid = os.geteuid()
    user = pwd.getpwuid(uid).pw_name
    chain = verify_parent(path)
    matched = False
    try:
        info = path.lstat()
    except FileNotFoundError:
        need(source == "waf", "请先启用相应的系统日志，避免创建没有数据来源的空日志。")
        matched = config_hint(name)
        need(os.access(str(path.parent), os.W_OK | os.X_OK), "当前 SSH 账号不能在日志目录中创建文件，请切换到可管理此目录的账号。")
        action = "create"
        identity = None
    else:
        need(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "只支持无链接的普通日志文件。")
        need(not os.access(name, os.R_OK), "当前账号已有读取权限，请重新检测。")
        need(uid != 0, "管理员会话仍无法读取，请核对系统访问控制和挂载权限。")
        identity = fingerprint(info)
        if info.st_uid == uid:
            action = "owner"
        else:
            # Never recalculate an existing extended mask or replace a
            # previous named ACL. This could change unrelated permissions.
            try:
                os.getxattr(name, "system.posix_acl_access", follow_symlinks=False)
            except OSError as exc:
                need(exc.errno == errno.ENODATA, "无法核实 ACL，请由管理员检查该文件权限。")
            else:
                raise ValueError("已有自定义 ACL，请由管理员核对，避免改变其他账号权限。")
            need(os.path.isfile("/usr/bin/setfacl"), "服务器缺少 setfacl，请先由管理员安装 ACL 工具。")
            action = "acl"
    data = [name, source, uid, user, chain, identity, action, matched]
    token = hashlib.sha256(json.dumps(data).encode()).hexdigest()
    return dict(action=action, user=user, uid=uid, token=token, matched=matched, identity=identity)


def execute(args):
    path, source = args["path"], args["source"]
    preview = plan(source, path)
    token = args.get("token")
    if not token:
        return preview
    need(preview["token"] == token, "文件或权限已变化，请重新检查。")
    action = preview["action"]
    if action == "create":
        # Never truncate, follow or replace a file created after the preview.
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        try:
            os.fchmod(fd, 0o600)
        finally:
            os.close(fd)
    elif action == "owner":
        st = os.lstat(path)
        need(fingerprint(st) == preview["identity"], "文件已变化，请重新检查。")
        os.chmod(path, stat.S_IMODE(st.st_mode) | stat.S_IRUSR)
    else:
        # The only elevated operation is this fixed ACL edit. No shell,
        # password prompt, group membership change or recursive grant.
        need(fingerprint(os.lstat(path)) == preview["identity"], "文件已变化，请重新检查。")
        cmd = ["/usr/bin/sudo", "-n", "--", "/usr/bin/setfacl", "-P", "-m",
               "u:%d:r--" % preview["uid"], "--", path]
        result = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL, timeout=6)
        need(result.returncode == 0, "未能授予读取权限，请核对该账号的非交互 sudo 授权和文件系统 ACL 支持。")
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        checked = os.fstat(fd)
        need(stat.S_ISREG(checked.st_mode) and (not preview["identity"] or
             fingerprint(checked)[:2] == preview["identity"][:2]), "复查时文件发生变化，请重新检测。")
    finally:
        os.close(fd)
    return dict(done=True, action=action)


if __name__ == "__main__":
    try:
        result = execute(json.loads(sys.argv[1]))
    except ValueError as error:
        result = dict(note=str(error))
    except FileExistsError:
        result = dict(note="文件已存在，未覆盖。请重新检测。")
    except FileNotFoundError:
        result = dict(note="日志目录或授权工具不存在，请检查日志服务和系统工具。")
    except PermissionError:
        result = dict(note="当前 SSH 账号无权创建文件或访问目录，请使用有权限的管理会话。")
    except (OSError, subprocess.SubprocessError, KeyError):
        result = dict(note="无法确认权限变更结果，请重新检测。")
    print(json.dumps(result))
