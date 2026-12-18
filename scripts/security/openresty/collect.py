"""Bounded, passive file reader. Only allowlisted, typed fields leave the host."""
import ipaddress
import json
import os
import re
import stat
import sys
import time
from pathlib import Path

SIGNALS = {"sqli_blocked", "sqli_suspected", "waf_blocked", "rate_limit_rejected",
           "authentication_required", "access_denied", "too_many_requests", "server_error",
           "collection_pressure", "collection_sampled", "collection_error"}
HTTP = {401: "authentication_required", 403: "access_denied", 429: "too_many_requests"}
ROOTS = ("/var/log/", "/usr/local/openresty/nginx/logs/", "/usr/local/nginx/logs/", "/www/wwwlogs/")


def address(value):
    try:
        if not isinstance(value, str) or "%" in value:
            return ""
        return str(ipaddress.ip_address(value))
    except ValueError:
        return ""


def parse(line, source, now):
    site, route, basis, ip, ref = "", "other", "unverified", "", ""
    slot, count = now // 60 * 60, 1
    if source == "lua":
        obj = json.loads(line)
        if not isinstance(obj, dict) or obj.get("schema") != "bls.ip.v1" or obj.get("signal") not in SIGNALS:
            raise ValueError()
        signal = obj["signal"]
        if signal.startswith("collection_"):
            return [signal, "", basis, "", route, "", slot, 1]
        ip = address(obj["source_ip"])
        if not ip:
            raise ValueError()
        site, route = obj["site"], obj["route_group"]
        if not re.fullmatch(r"[a-zA-Z0-9._*:-]{0,255}", site):
            site = "other"
        if not re.fullmatch(r"[a-zA-Z0-9_.-]{1,48}", route):
            route = "other"
        if obj.get("source_basis") in ("direct", "trusted_proxy"):
            basis = obj["source_basis"]
        if re.fullmatch("[a-fA-F0-9]{32}", obj.get("request_id", "")):
            ref = obj["request_id"]
        count = int(obj["count_at_least"])
        slot = int(obj["window_start"])
        if count < 1 or count > 1000000000 or slot < 1 or slot > now + 120:
            raise ValueError()
    elif source == "waf":
        # ModSecurity v3 JSON Lines. Use detector tags, never forward message
        # text, matched values, query strings, request headers or bodies.
        tx = json.loads(line)["transaction"]
        if not isinstance(tx, dict) or not isinstance(tx.get("messages"), list):
            raise ValueError()
        tags = set()
        for msg in tx["messages"]:
            if not isinstance(msg, dict) or not isinstance(msg.get("details"), dict):
                continue
            values = msg["details"].get("tags", [])
            if isinstance(values, list):
                tags.update(tag for tag in values if isinstance(tag, str) and tag.startswith("attack-"))
        if not tags:
            return
        ip = address(tx.get("client_ip"))
        signal = "sqli_suspected" if "attack-sqli" in tags else "waf_suspected"
    elif source == "access":
        m = re.match(r'^(\S+)\s+\S+\s+\S+\s+\[[^]]+\]\s+"[^"]*"\s+(\d{3})\s', line)
        if not m or not address(m[1]):
            raise ValueError()
        ip = address(m[1])
        code = int(m[2])
        signal = "server_error" if 500 <= code < 600 else HTTP.get(code)
        if not signal:
            return
    elif source == "auth":
        m = re.search(r'\bsshd(?:-session)?\[\d+\]: Failed (?:password|publickey|keyboard-interactive).*? from (\S+) port \d+', line)
        if not m or not address(m[1]):
            return
        ip, signal = address(m[1]), "ssh_failure"
    elif source == "service":
        if not re.search(r'\b(?:emerg|alert|critical|fatal|panic|out of memory|oom-kill|segfault|upstream timed out)\b', line, re.I):
            return
        signal = "service_failure"
    else:
        raise ValueError()
    return [signal, ip, basis, site, route, ref, slot, count]


def poll(path, source, cursor, once=False):
    resolved = str(Path(path).resolve(strict=True))
    if resolved != path or not path.startswith(ROOTS) or not re.fullmatch(r"[/A-Za-z0-9_.+-]+", path):
        raise ValueError()
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as file:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise ValueError()
        inode = str(info.st_dev) + ":" + str(info.st_ino)
        size, now = info.st_size, int(time.time())
        offset = int(cursor.get("offset", size))
        gap = ""
        if once:
            offset = max(0, size - 262144)
        elif cursor and (cursor.get("inode") != inode or offset > size):
            offset, gap = 0, "rotated"
        elif not cursor:
            # Start a new watch at EOF. Historical reads are explicit.
            offset = size
        if size - offset > 2097152:
            offset, gap = size - 262144, "backlog"
        if offset and offset < size:
            file.seek(offset - 1)
            if file.read(1) != b"\n":
                file.readline(65536)
        else:
            file.seek(offset)
        groups = {}
        invalid = 0
        stop = min(size, file.tell() + 262144)
        while file.tell() < stop:
            pos = file.tell()
            data = file.readline(65537)
            if not data.endswith(b"\n"):
                if len(data) <= 65536:
                    file.seek(pos)
                    break
                gap = "oversized"
                continue
            try:
                event = parse(data.decode("utf-8", "replace"), source, now)
            except (ValueError, TypeError, KeyError, IndexError, RecursionError, OverflowError):
                invalid += 1
                continue
            if not event:
                continue
            key = tuple(event[:5] + [event[6]])
            if key in groups:
                previous = groups[key][7]
                event[7] = max(previous, event[7]) if source == "lua" else previous + 1
            elif len(groups) >= 150:
                if not once:
                    file.seek(pos)
                    break
                gap = "sampled"
                continue
            groups[key] = event
        return dict(cursor=dict(inode=inode, offset=file.tell()), events=list(groups.values()),
                    gap=gap, invalid=invalid, behind=file.tell() < size, mtime=int(info.st_mtime))


if __name__ == "__main__":
    try:
        args = json.loads(sys.argv[1])
        print(json.dumps(poll(args["path"], args["source"], args["cursor"], args["once"])))
    except Exception:
        print('{"error":"log_unavailable"}')
