"""Bounded, passive file reader. Only allowlisted, typed fields leave the host."""
from datetime import datetime
import hashlib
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
        rules = (("attack-rce", "waf_rce"), ("attack-rfi", "waf_file"),
                 ("attack-lfi", "waf_file"), ("attack-sqli", "sqli_suspected"),
                 ("attack-xss", "waf_xss"), ("attack-ssrf", "waf_ssrf"))
        signal = next((value for key, value in rules if key in tags), "waf_suspected")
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
    elif source == "firewall":
        return
    elif source == "audit":
        match = re.search(r"\btype=(ADD_USER|DEL_USER|ADD_GROUP|DEL_GROUP|GRP_MGMT|USER_MGMT)\b", line)
        if not match or not re.search(r"\bres=success\b", line):
            return
        signal, route = "account_change", match[1]
    elif source == "service":
        if not re.search(r'\b(?:emerg|alert|critical|fatal|panic|out of memory|oom-kill|segfault|upstream timed out)\b', line, re.I):
            return
        signal = "service_failure"
    else:
        raise ValueError()
    return [signal, ip, basis, site, route, ref, slot, count]


# Keep only bounded, per-window counters in the cursor. Do not return raw
# requests, usernames, ports or the IP addresses of ordinary visitors.
def marker(text):
    return hashlib.sha256(text.encode()).hexdigest()[:24]


def log_time(line, now):
    # ISO syslog, traditional local syslog, or combined HTTP date with zone.
    try:
        if line[:1].isdigit():
            return int(datetime.fromisoformat(line.split()[0].replace("Z", "+00:00")).timestamp())
        stamp = time.strptime(line[:15] + " " + str(time.localtime(now).tm_year), "%b %d %H:%M:%S %Y")
        return int(time.mktime(stamp))
    except (ValueError, OverflowError, IndexError):
        return None


def observe(line, source, now, counters):
    if source == "access":
        match = re.match(r'^(\S+)\s+\S+\s+\S+\s+\[([^\]]+)\]\s+"[^"]*"\s+(\d{3})\s', line)
        if not match or not address(match[1]):
            return
        try:
            stamp = int(datetime.strptime(match[2], "%d/%b/%Y:%H:%M:%S %z").timestamp())
        except (ValueError, OverflowError):
            return
        ip, code = address(match[1]), int(match[3])
        minute = stamp // 60 * 60
        window = counters.setdefault("http", {})
        if window.get("at", 0) > minute:
            return
        if window.get("at") != minute:
            window.clear()
            window.update(at=minute, total=0, limited=0, clients={})
        window["total"] += 1
        rejected = code in (429, 503)
        window["limited"] += int(rejected)
        clients = window["clients"]
        key = marker(ip)
        if key in clients or len(clients) < 256:
            row = clients.setdefault(key, [0, 0])
            row[0] += 1
            row[1] += int(rejected)
            if row[0] >= 120 and row[1] >= 30 and len(row) == 2:
                row.append(True)
                return ["http_flood", ip, "unverified", "", "HTTP", "", minute, row[0]]
        if (window["total"] >= 300 and window["limited"] >= 100 and
                sum(v[1] > 0 for v in clients.values()) >= 12 and not window.get("alert")):
            window["alert"] = True
            return ["distributed_flood", "", "unverified", "", "HTTP", "", minute, window["total"]]
    elif source == "auth" and "sshd" in line:
        match = re.search(r"\bsshd(?:-session)?\[\d+\]: (Failed|Accepted) (?:password|publickey|keyboard-interactive\S*) for (\S+) from (\S+) port \d+", line)
        stamp = log_time(line, now)
        if not match or not address(match[3]) or not stamp:
            return
        ip = address(match[3])
        key = marker(ip + "\0" + match[2])
        attempts = counters.setdefault("auth", {})
        if match[1] == "Accepted":
            times = attempts.pop(key, [])
            if len(times) >= 5 and 0 <= stamp - times[0] <= 300 and stamp >= times[-1]:
                return ["ssh_after_failures", ip, "direct", "", "SSH", "", stamp, 1]
        else:
            if key not in attempts and len(attempts) >= 256:
                attempts.pop(next(iter(attempts)))
            attempts[key] = (attempts.get(key, []) + [stamp])[-5:]
    elif source == "firewall":
        if re.search(r"kernel(?:\[\d+\])?:.*\b(?:Possible SYN flooding|SYN flood detected)\b", line, re.I):
            return ["syn_flood", "", "unverified", "", "TCP", "", now // 60 * 60, 1]
        if not re.search(r"\[(?:UFW BLOCK|UFW REJECT)\]", line):
            return
        host, port = re.search(r"\bSRC=(\S+)", line), re.search(r"\bDPT=(\d+)\b", line)
        stamp = log_time(line, now)
        if not host or not address(host[1]) or not port or not stamp:
            return
        ip = address(host[1])
        key = marker(ip)
        sources = counters.setdefault("firewall", {})
        if key not in sources and len(sources) >= 128:
            sources.pop(next(iter(sources)))
        ports = sources.setdefault(key, [stamp, []])
        if not 0 <= stamp - ports[0] < 60:
            ports = sources[key] = [stamp, []]
        item = marker(port[1])
        if len(ports[1]) < 10 and item not in ports[1]:
            ports[1].append(item)
            if len(ports[1]) == 10:
                return ["port_scan", ip, "unverified", "", "UFW", "", stamp, 10]


class UnsafeLogPath(ValueError):
    pass


class NotLogFile(ValueError):
    pass


def poll(path, source, cursor, once=False):
    if not path.startswith(ROOTS) or not re.fullmatch(r"[/A-Za-z0-9_.+-]+", path) or ".." in Path(path).parts:
        raise UnsafeLogPath()
    if str(Path(path).resolve(strict=True)) != path:
        raise UnsafeLogPath()
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as file:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise NotLogFile()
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
        counters = {} if once or gap else cursor.get("counters", {})
        invalid = 0
        processed = 0
        waf_ready = cursor.get("wafReady", False) and cursor.get("inode") == inode and not gap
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
                line = data.decode("utf-8", "replace")
                event = parse(line, source, now)
                if source == "waf":
                    waf_ready = True
                extra = observe(line, source, now, counters)
            except (ValueError, TypeError, KeyError, IndexError, RecursionError, OverflowError):
                invalid += 1
                continue
            if line.strip():
                processed += 1
            for entry in (extra, event):
                if not entry:
                    continue
                key = tuple(entry[:5] + [entry[6]])
                if key in groups:
                    previous = groups[key][7]
                    entry[7] = max(previous, entry[7]) if source == "lua" else previous + entry[7]
                elif len(groups) >= 150:
                    gap = "sampled"
                    continue
                groups[key] = entry
            # Stop before the next line can overflow the batch, so counters
            # and the byte offset always describe exactly the same input.
            if len(groups) >= 149 and not once:
                break
        position = dict(inode=inode, offset=file.tell(), counters=counters)
        if source == "waf":
            position["wafReady"] = bool(waf_ready)
        return dict(cursor=position, events=list(groups.values()), processed=processed,
                    gap=gap, invalid=invalid, behind=file.tell() < size, mtime=int(info.st_mtime))


def collect(args):
    try:
        return poll(args["path"], args["source"], args["cursor"], args["once"])
    except (FileNotFoundError, NotADirectoryError):
        return {"error": "log_missing"}
    except PermissionError:
        return {"error": "log_denied"}
    except (NotLogFile, IsADirectoryError):
        return {"error": "log_not_file"}
    except (UnsafeLogPath, RuntimeError):
        return {"error": "log_unsafe"}
    except Exception:
        return {"error": "log_unavailable"}


if __name__ == "__main__":
    print(json.dumps(collect(json.loads(sys.argv[1]))))
