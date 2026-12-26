# Windows Work adds a dry run and pins the checked revision before calling
# the existing Linux static release operation. The input arrives as JSON.
def ssh_options():
    options = "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes"
    if spec.get("key"):
        import shlex
        key = Path(spec["key"])
        require(key.resolve() == key and key.is_file() and key.parent.name == ".ssh"
                and key.stat().st_uid == os.geteuid() and not key.stat().st_mode & 0o077,
                "请检查授权密钥路径、所有者和权限")
        options += " -o IdentitiesOnly=yes -i " + shlex.quote(str(key))
    return options


def fingerprint(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for data in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(data)
    return value.hexdigest()


def current_site():
    index = live / "index.html"
    require(live.resolve() == live and live.is_dir() and index.is_file()
            and not index.is_symlink() and index.stat().st_size <= 8388608,
            "目标必须是已有的静态网站目录，并包含 index.html")
    require(not (live / ".git").exists() and not (live / ".env").exists(),
            "不能替换代码仓库或配置目录")
    require(hasattr(ctypes.CDLL(None), "renameat2"), "系统不支持原子目录交换")
    header = (identity(live), live.stat().st_mtime_ns, fingerprint(index))
    return hashlib.sha256(repr(header).encode()).hexdigest()


def zip_path():
    source = Path(spec["path"])
    require(source.resolve() == source and source.is_file() and source.stat().st_size <= limit,
            "压缩包必须是服务器上的普通文件，大小不超过 1 GiB")
    return source


def read_versions():
    old = current_site()
    if spec["source"] == "git":
        ref = "refs/heads/" + spec["ref"]
        found = git(live.parent, "ls-remote", "--exit-code", "--heads", "--", spec["repo"], ref).split()
        require(len(found) == 2 and found[1] == ref, "远端分支不存在或无法确定版本")
        revision = found[0]
    else:
        revision = fingerprint(zip_path())
    return old, revision


original_prepare = prepare
original_run = run


def prepare(work):
    require(current_site() == spec["previous"], "线上目录已经改变，请重新核对")
    if spec["source"] == "git":
        archive, label = original_prepare(work)
        require(label == "Git " + spec["version"], "分支版本与计划不同，请重新核对")
        return archive, label
    archive = work / "checked.zip"
    with zip_path().open("rb") as src, archive.open("xb") as out:
        for chunk in iter(lambda: src.read(1024 * 1024), b""):
            out.write(chunk)
            require(out.tell() <= limit, "压缩包超过限制")
    require(fingerprint(archive) == spec["version"], "压缩包已变更，请重新核对")
    return archive, "SHA-256 " + spec["version"]


def run():
    if spec["preview"]:
        old, revision = read_versions()
        return "preview", old + ":" + revision
    return original_run()
