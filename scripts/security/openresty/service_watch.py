"""Bounded read-only service observations over an already authorized SSH session."""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time

PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
MAX_ITEMS = 1000


def run(name, args):
    exe = shutil.which(name, path=PATH)
    if not exe:
        raise FileNotFoundError(name)
    # Never accept a command or a shell expression from a watch.
    env = dict(os.environ, PATH=PATH, LC_ALL="C", SYSTEMD_PAGER="cat")
    result = subprocess.run([exe] + args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.DEVNULL, timeout=8, env=env, check=True)
    if len(result.stdout) > 524288:
        raise OverflowError()
    return result.stdout.decode("utf8", "strict").splitlines()


def unit(name, target):
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.@-]{0,110}\.service", target):
        raise ValueError()
    if name == "nginx" and target not in ("nginx.service", "openresty.service"):
        raise ValueError()
    rows = run("systemctl", ["show", "--no-pager", "--property=LoadState,ActiveState", "--", target])
    data = dict(line.split("=", 1) for line in rows)
    if data.get("LoadState") != "loaded":
        raise LookupError()
    state = data.get("ActiveState")
    if state in ("active", "reloading"):
        return 1, []
    if state not in ("inactive", "failed"):
        raise ValueError()
    return 1, [(name + "_inactive", target, state)]


def containers(target, cursor):
    if target != "*" and not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,127}", target):
        raise ValueError()
    rows = run("docker", ["--host", "unix:///var/run/docker.sock", "ps", "-a",
                           "--format", "{{.Names}}\t{{.State}}\t{{.Status}}"])
    faults, checked = [], 0
    tracked = set(cursor.get("running", []))
    running = []
    for row in rows:
        name, state, status = row.split("\t")
        if target not in ("*", name):
            continue
        checked += 1
        # Wildcard watches ignore already-finished jobs. Keep following an
        # unexpected exit only if we observed this container running first.
        identity = hashlib.sha256(name.encode()).hexdigest()[:20]
        if state in ("running", "restarting"):
            running.append(identity)
        if state in ("restarting", "dead"):
            faults.append(("container_unstable", name, state))
        elif state == "running" and "(unhealthy)" in status:
            faults.append(("container_unhealthy", name, "unhealthy"))
        elif target != "*" and state in ("exited", "paused", "created"):
            faults.append(("container_stopped", name, state))
        elif state == "exited" and identity in tracked and re.match(r"Exited \([1-9]\d*\)", status):
            running.append(identity)
            faults.append(("container_exit", name, "nonzero"))
    if target != "*" and not checked:
        raise LookupError()
    return checked, faults, running


def cluster(kind, target):
    # Only project names and status fields. Never return manifests or credentials.
    if target != "*" and not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,61}[a-z0-9]|[a-z0-9]", target):
        raise ValueError()
    binary, prefix = ("kubectl", []) if shutil.which("kubectl", path=PATH) else ("k3s", ["kubectl"])
    if kind == "nodes":
        columns = 'NAME:.metadata.name,READY:.status.conditions[?(@.type=="Ready")].status'
        args = ["nodes"]
    else:
        columns = ("NS:.metadata.namespace,NAME:.metadata.name,PHASE:.status.phase,"
                   "WAIT:.status.containerStatuses[*].state.waiting.reason,"
                   "INIT:.status.initContainerStatuses[*].state.waiting.reason,END:.metadata.deletionTimestamp")
        args = ["pods"] + (["-A"] if target == "*" else ["--namespace", target])
    rows = run(binary, prefix + ["get"] + args + ["--request-timeout=6s", "--no-headers", "-o", "custom-columns=" + columns])
    faults = []
    for line in rows:
        if kind == "nodes":
            name, ready = line.split()
            if ready in ("False", "Unknown"):
                faults.append(("node_not_ready", name, ready))
            elif ready != "True":
                raise ValueError()
        else:
            namespace, pod, phase, waiting, init, deleting = line.split()
            if deleting != "<none>" or phase == "Succeeded":
                continue
            reasons = set(waiting.split(",") + init.split(","))
            name = namespace + ":" + pod
            if "CrashLoopBackOff" in reasons:
                faults.append(("pod_crashloop", name, "CrashLoopBackOff"))
            elif reasons.intersection(("ErrImagePull", "ImagePullBackOff")):
                faults.append(("pod_image_pull", name, "ImagePullBackOff"))
            elif phase in ("Failed", "Unknown"):
                faults.append(("pod_failed", name, phase))
    if not rows:
        raise LookupError()
    return len(rows), faults


def check(kind, path, cursor, once, now):
    prefix, target = path.split(":", 1)
    running = []
    if kind != prefix:
        raise ValueError()
    if kind in ("systemd", "nginx"):
        checked, faults = unit(kind, target)
    elif kind == "docker":
        checked, faults, running = containers(target, cursor)
    elif kind in ("kubernetes", "nodes"):
        checked, faults = cluster(kind, target)
    else:
        raise ValueError()
    if checked > MAX_ITEMS or len(faults) > 100:
        raise OverflowError()
    if any(not re.fullmatch(r"[a-zA-Z0-9._:-]{1,255}", name) for _, name, _ in faults):
        raise ValueError()
    events = [[signal, "", "unverified", name, reason, "", now, 1] for signal, name, reason in faults]
    # A failed read never counts as an observation. Two distinct snapshots
    # separated by at least ten seconds must agree on the same object.
    seen = [event[0] + "/" + event[3] for event in events]
    elapsed = now - cursor.get("stamp", 0)
    previous = set(cursor.get("seen", []))
    next_cursor = dict(inode=kind, offset=0, checked=checked, faults=len(events), stamp=now, seen=seen)
    if kind == "docker" and target == "*":
        next_cursor["running"] = running
    confirmed = 10 <= elapsed <= 90
    if not once:
        events = [e for e in events if confirmed and e[0] + "/" + e[3] in previous]
    return dict(cursor=next_cursor, events=events, gap="", invalid=0, checked=checked,
                clean=confirmed and not previous and not seen, comparable=confirmed)


if __name__ == "__main__":
    try:
        args = json.loads(sys.argv[1])
        result = check(args["source"], args["path"], args["cursor"], args["once"], int(time.time()))
    except FileNotFoundError:
        result = {"error": "missing_tool"}
    except OverflowError:
        result = {"error": "too_many_objects"}
    except LookupError:
        result = {"error": "missing_target"}
    except (ValueError, OSError, subprocess.SubprocessError):
        result = {"error": "service_unavailable"}
    print(json.dumps(result))
