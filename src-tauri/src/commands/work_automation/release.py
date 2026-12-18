"""Fixed Linux SSH release operation. No hooks, build commands or app code run here."""
import ctypes
import fcntl
import hashlib
import http.client
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import zipfile
from html.parser import HTMLParser
from urllib.parse import urlsplit, unquote

spec = json.loads(sys.argv[1])
live = Path(spec["target"])
phase = "检查发布环境"
limit = 1024 * 1024 * 1024


def require(ok, message):
    if not ok:
        raise ValueError(message)


def git(directory, *args):
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0", GIT_SSH_COMMAND="ssh -o BatchMode=yes -o StrictHostKeyChecking=yes")
    result = subprocess.run(["git", "-c", "core.hooksPath=/dev/null", "-c", "protocol.file.allow=never",
                             "-c", "credential.interactive=false", *args],
                            cwd=str(directory), env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
    require(result.returncode == 0, "Git 操作失败，请检查分支、仓库权限和服务器密钥。"
            + result.stderr.decode(errors="replace")[-350:])
    return result.stdout.decode().strip()


def prepare(work):
    archive = work / "release.zip"
    if spec["source"] == "git":
        git(work, "clone", "--quiet", "--no-checkout", "--single-branch", "--depth=1",
            "--branch", spec["ref"], "--", spec["repo"], "repo")
        revision = git(work / "repo", "rev-parse", "HEAD")
        git(work / "repo", "archive", "--format=zip", "-o", str(archive), "HEAD")
        return archive, "Git " + revision
    staged = Path(spec["path"])
    root = Path.home() / ".bls-ops" / "staging" / spec["workspace"] / spec["attachment"]
    require(staged.resolve() == staged and root in staged.parents and staged.is_file(),
            "暂存文件不存在或路径已改变，请重新上传")
    require(staged.stat().st_size <= limit, "压缩包超过 1 GiB")
    digest = hashlib.sha256()
    with staged.open("rb") as src, archive.open("xb") as dest:
        for chunk in iter(lambda: src.read(1024 * 1024), b""):
            digest.update(chunk)
            dest.write(chunk)
            require(dest.tell() <= limit, "文件过大")
    require(digest.hexdigest() == spec["sha"], "暂存文件 SHA-256 不符，请重新上传")
    return archive, "SHA-256 " + digest.hexdigest()


def unpack(archive, candidate):
    with zipfile.ZipFile(archive) as z:
        entries = z.infolist()
        require(len(entries) <= 30000 and sum(e.file_size for e in entries) <= limit,
                "解压后超出 1 GiB 或 3 万项限制")
        names = [e.filename for e in entries if not e.is_dir() and not e.filename.startswith("__MACOSX/")]
        prefix = spec["output"].rstrip("/") + "/"
        if prefix == "./":
            prefix = ""
            if "index.html" not in names:
                roots = {n.split("/")[0] for n in names if "/" in n}
                if len(roots) == 1 and next(iter(roots)) + "/index.html" in names:
                    prefix = next(iter(roots)) + "/"
        candidate.mkdir(mode=0o755)
        candidate.chmod(0o755)
        for e in entries:
            if e.is_dir() or not e.filename.startswith(prefix) or e.filename.startswith("__MACOSX/"):
                continue
            name = e.filename[len(prefix):]
            require(name and "\\" not in name and all(part and not part.startswith(".") and part != "node_modules"
                    for part in name.split("/")), "包含隐藏文件、依赖目录或不安全路径：" + name[:100])
            require(stat.S_IFMT(e.external_attr >> 16) in (0, stat.S_IFREG), "不允许链接或特殊文件")
            dest = candidate / name
            require(dest.suffix.lower() not in {".php", ".jsp", ".asp", ".aspx", ".cgi", ".py",
                    ".sh", ".key", ".pem", ".pfx", ".sql", ".ts", ".tsx", ".vue"}
                    and dest.name not in {"package.json", "Dockerfile", "Cargo.toml"},
                    "请选择编译好的静态目录，发现源码或敏感文件：" + name[:100])
            dest.parent.mkdir(parents=True, exist_ok=True)
            with z.open(e) as src, dest.open("xb") as out:
                shutil.copyfileobj(src, out)
            dest.chmod(0o644)


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.assets = set()
        self.html = False

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag in ("html", "body"):
            self.html = True
        asset = attrs.get("src") if tag == "script" else None
        if tag == "link" and attrs.get("rel") in ("stylesheet", "modulepreload"):
            asset = attrs.get("href")
        if asset:
            url = urlsplit(asset)
            if not url.scheme and not url.netloc:
                path = unquote(url.path).lstrip("/")
                require(path and ".." not in path.split("/"), "资源引用越界")
                self.assets.add(path)


def verify(root):
    index = root / "index.html"
    require(index.is_file() and 0 < index.stat().st_size <= 8388608, "缺少有效的 index.html，请检查产物目录")
    page = Page()
    page.feed(index.read_text(encoding="utf-8"))
    page.close()
    require(page.html, "index.html 缺少 HTML 页面结构")
    for asset in page.assets:
        file = root / asset
        require(file.is_file() and file.stat().st_size > 0, "缺少脚本或样式：" + asset[:150])
    return len(page.assets)


def health():
    url = urlsplit(spec["health"])
    require(url.hostname == "127.0.0.1" and url.scheme == "http", "健康地址无效")
    connection = http.client.HTTPConnection("127.0.0.1", url.port or 80, timeout=8)
    try:
        connection.request("GET", url.path or "/")
        response = connection.getresponse()
        require(200 <= response.status < 300, "HTTP " + str(response.status))
    finally:
        connection.close()


def exchange(a, b):
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.renameat2(-100, os.fsencode(a), -100, os.fsencode(b), 2) != 0:
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))


def identity(path):
    info = path.lstat()
    return info.st_dev, info.st_ino


def run():
    global phase
    require(live.resolve() == live and live.is_dir() and (live / "index.html").is_file()
            and not (live / "index.html").is_symlink(), "目标必须是已有的静态站点目录，不能是链接")
    require(not (live / ".git").exists() and not (live / ".env").exists(), "请勿替换项目或配置目录")
    lock = os.open(str(live.parent), os.O_RDONLY | os.O_DIRECTORY)
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    original = identity(live)
    stamp = live.stat().st_mtime_ns
    old_index = (live / "index.html").stat().st_mtime_ns
    phase = "获取并校验部署包"
    os.umask(0o022)
    with tempfile.TemporaryDirectory(prefix=".bls-stage-", dir=str(live.parent)) as tmp:
        archive, version = prepare(Path(tmp))
        phase = "验证候选版本"
        candidate = Path(tmp) / "site"
        unpack(archive, candidate)
        assets = verify(candidate)
        new = identity(candidate)
        phase = "切换前复核"
        if spec["health"]:
            health()
        require(identity(live) == original and live.stat().st_mtime_ns == stamp and
                (live / "index.html").stat().st_mtime_ns == old_index, "线上版本已变化")
        # A separate protected directory keeps the old site out of scratch cleanup.
        backup = Path(tempfile.mkdtemp(prefix=".bls-backup-", dir=str(live.parent))) / "site"
        candidate.rename(backup)
        try:
            exchange(live, backup)
        except Exception:
            if identity(backup) == new:
                shutil.rmtree(str(backup))
                backup.parent.rmdir()
            raise
        phase = "切换后复检"
        try:
            require(identity(live) == new and identity(backup) == original, "版本标识不符")
            verify(live)
            if spec["health"]:
                health()
        except Exception as problem:
            try:
                require(identity(live) == new and identity(backup) == original, "目标再次变化")
                exchange(live, backup)
                require(identity(live) == original, "回退后版本不符")
            except Exception as rollback:
                return "unknown", "复检失败，回退未确认：%s / %s，请立即核对 %s 和 %s" % (problem, rollback, live, backup)
            return "failed", "复检失败，已恢复原目录：%s。候选目录：%s" % (problem, backup)
        return "success", "已发布并复检入口及 %d 个本地脚本和样式。%s\n旧版本保留在 %s" % (assets, version, backup)


try:
    status, detail = run()
except Exception as error:
    status = "unknown" if phase == "切换后复检" else "failed"
    detail = phase + "失败：" + str(error)[:500]
    if status == "failed":
        detail += "。未替换线上目录。"
    try:
        detail += "\n发布目录所在分区剩余 %d MiB" % (shutil.disk_usage(str(live.parent)).free // 1048576)
        if not os.access(str(live.parent), os.W_OK | os.X_OK):
            detail += "，父目录不可写"
        if spec["source"] == "git" and not shutil.which("git"):
            detail += "，未找到 Git"
        if not hasattr(ctypes.CDLL(None), "renameat2"):
            detail += "，系统不支持原子目录交换"
    except OSError:
        pass
print(json.dumps({"status": status, "detail": detail}, ensure_ascii=True))
