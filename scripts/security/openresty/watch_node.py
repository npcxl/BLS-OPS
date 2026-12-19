"""Independent, foreground read-only monitor for a trusted Linux log mirror."""
import hashlib
from html import escape
import json
import os
from pathlib import Path
import runpy
import smtplib
import sqlite3
import ssl
import sys
import time
from email.message import EmailMessage
from email.utils import make_msgid, formatdate
from uuid import uuid4

directory = Path(__file__).resolve().parent
poll = runpy.run_path(str(directory / "collect.py"))["poll"]
os.umask(0o077)
settings = json.loads((directory / "node.json").read_text(encoding="utf-8"))
source, path = settings["source"], settings["path"]
assert source in {"lua", "access", "auth", "service", "waf", "audit", "firewall"}
threshold = max(1, int(settings["threshold"]))
level = int(settings["mail"])
state = Path(os.environ.get("BLS_STATE", str(directory / "state")))
state.mkdir(mode=0o700, parents=True, exist_ok=True)
key = hashlib.sha256((source + ":" + path).encode()).hexdigest()[:24]
db = sqlite3.connect(str(state / (key + ".db")), timeout=8)
db.executescript("""
CREATE TABLE IF NOT EXISTS progress(id INTEGER PRIMARY KEY, cursor TEXT, last_ok INTEGER);
INSERT OR IGNORE INTO progress VALUES(1,'{}',0);
CREATE TABLE IF NOT EXISTS incidents(id TEXT PRIMARY KEY, scope TEXT, signal TEXT, stamp INTEGER, total INTEGER,
    slot INTEGER, amount INTEGER, priority INTEGER);
CREATE INDEX IF NOT EXISTS by_scope ON incidents(scope,stamp);
CREATE TABLE IF NOT EXISTS mail(id TEXT PRIMARY KEY, bucket TEXT, at INTEGER, phase TEXT, body TEXT,
    status TEXT, tries INTEGER DEFAULT 0);
UPDATE mail SET status='unknown' WHERE status='sending';
""")
if level and not all(os.environ.get(k) for k in ("BLS_SMTP_HOST", "BLS_SMTP_FROM", "BLS_SMTP_TO")):
    sys.exit("Missing BLS_SMTP_HOST, BLS_SMTP_FROM or BLS_SMTP_TO")
secret = Path(os.environ.get("BLS_SMTP_SECRET", str(directory / "smtp.secret")))
if level and (not secret.is_file() or secret.is_symlink() or secret.stat().st_mode & 0o077):
    sys.exit("Use a private, regular file for BLS_SMTP_SECRET")

def record(event, now):
    signal, ip, basis, site, route, reference, slot, amount = event
    # Raw addresses and request IDs do not go into the notification database.
    bucket = json.dumps([site, route, signal])
    scope = hashlib.sha256((bucket + "|" + ip).encode()).hexdigest()
    last = db.execute("SELECT id,total,slot,amount,priority FROM incidents WHERE scope=? AND stamp>=? ORDER BY stamp DESC LIMIT 1",
                      (scope, now-600)).fetchone()
    ident, count, old_slot, previous, old_priority = last or (str(uuid4()), 0, -1, 0, 4)
    if source == "lua" and slot == old_slot and not signal.startswith("collection_"):
        count += max(0, amount - previous)
    else:
        count += amount
    priority = 3
    if count >= threshold or signal in ("service_failure", "sqli_suspected", "ssh_after_failures", "http_flood", "distributed_flood", "syn_flood", "port_scan", "account_change") or signal.startswith(("collection_", "waf_")):
        priority = 2
    if count >= threshold * 5 and signal in ("service_failure", "server_error"):
        priority = 1
    priority = min(old_priority, priority)
    db.execute("INSERT OR REPLACE INTO incidents VALUES(?,?,?,?,?,?,?,?)",
               (ident, scope, signal, now, count, slot, amount, priority))
    if old_priority <= priority:
        return
    summary = "P%d %s / %s / >= %d / %s" % (priority, signal, settings["alias"], count, ident)
    print(time.strftime("%Y-%m-%d %H:%M:%S"), summary, flush=True)
    if level < priority:
        return
    phase = "P%d" % priority
    if db.execute("SELECT 1 FROM mail WHERE bucket=? AND phase=? AND at>?", (bucket, phase, now-600)).fetchone():
        return
    db.execute("INSERT INTO mail VALUES(?,?,?,?,?,'queued',0)", (str(uuid4()), bucket, now, phase, summary))


def compose(body, phase, timestamp):
    # Reuse the desktop layout and static icon. No source IP or request data
    # is stored in the node's mail queue, including after retries.
    msg = EmailMessage()
    msg["From"] = "OPS Works <" + os.environ["BLS_SMTP_FROM"] + ">"
    msg["To"] = os.environ["BLS_SMTP_TO"]
    msg["Date"] = formatdate(localtime=True)
    msg["Message-ID"] = make_msgid()
    labels = json.loads((directory / "mail_signals.json").read_text(encoding="utf-8"))
    signal = body.partition(" / ")[0].partition(" ")[2]
    title = labels.get(signal, "安全事件提醒")
    badge, tone, tint = {
        "P1": ("P1 · 紧急", "#b42318", "#fff0ee"),
        "P2": ("P2 · 重要", "#984709", "#fff3df"),
        "P3": ("P3 · 提醒", "#1756aa", "#eaf3ff"),
    }[phase]
    msg["Subject"] = "[OPS Works] " + badge + " · " + title
    count, ident = body.rsplit(" / ", 2)[-2:]
    fields = [("值守节点", settings["alias"]), ("发生次数", count.replace(">= ", "至少 ") + " 次"),
              ("发送时间", time.strftime("%Y-%m-%d %H:%M:%S %z", time.localtime(timestamp))), ("事件编号", ident)]
    cid = make_msgid()
    tokens = {"area": "安全中心", "title": title, "badge": badge, "tone": tone, "tint": tint,
              "logo": "cid:" + cid[1:-1], "summary": "独立值守节点检测到异常，请核对事件详情。",
              "note": "请结合原始日志判断影响范围，单条告警无法证明入侵成功。"}
    msg.set_content("\n".join([badge + " · " + title, tokens["summary"], ""] +
                             [k + "  " + v for k, v in fields] + ["", tokens["note"]]))
    layout = (directory / "mail.html").read_text(encoding="utf-8")
    before, rest = layout.split("<!--row-->")
    row, after = rest.split("<!--/row-->")
    for k, v in tokens.items():
        before = before.replace("{{" + k + "}}", escape(v))
        after = after.replace("{{" + k + "}}", escape(v))
    rows = "".join(row.replace("{{key}}", k).replace("{{value}}", escape(v)) for k, v in fields)
    logo = directory / "ops-works.png"
    if not logo.exists():
        logo = directory.parents[2] / "src-tauri" / "icons" / "128x128.png"
    msg.add_alternative(before + rows + after, subtype="html")
    msg.get_payload()[-1].add_related(logo.read_bytes(), maintype="image", subtype="png",
                                     cid=cid, disposition="inline", filename="ops-works.png")
    return msg


def deliver(now):
    row = db.execute("SELECT id,body,phase,tries FROM mail WHERE status='queued' AND at<=? ORDER BY phase,at LIMIT 1", (now,)).fetchone()
    if not level or not row:
        return
    ident, body, phase, tries = row
    msg = compose(body, phase, now)
    submitted = False
    with db:
        db.execute("UPDATE mail SET status='sending' WHERE id=?", (ident,))
    try:
        with smtplib.SMTP_SSL(os.environ["BLS_SMTP_HOST"], 465, timeout=12, context=ssl.create_default_context()) as smtp:
            smtp.login(os.environ["BLS_SMTP_FROM"], secret.read_text().strip())
            submitted = True
            smtp.send_message(msg)
        status = "accepted"
    except (OSError, smtplib.SMTPException, ValueError):
        status = "unknown" if submitted else ("failed" if tries >= 2 else "queued")
        print("Mail", ident, status, file=sys.stderr, flush=True)
    with db:
        db.execute("UPDATE mail SET status=?, tries=tries+1, at=? WHERE id=?", (status, now + (60 if status=="queued" else 0), ident))


while True:
    now = int(time.time())
    cursor, last_ok = db.execute("SELECT cursor,last_ok FROM progress WHERE id=1").fetchone()
    try:
        report = poll(path, source, json.loads(cursor))
        heartbeat = settings.get("heartbeat")
        if heartbeat and now - Path(heartbeat).stat().st_mtime > 120:
            raise OSError("stale heartbeat")
    except (OSError, ValueError):
        if now - last_ok > 120:
            with db:
                record(["collection_disconnected", "", "", "", "", "", now, 1], now)
    else:
        with db:
            for event in report["events"]:
                record(event, now)
            if report["gap"] or report["invalid"]:
                record(["collection_gap", "", "", "", "", "", now, 1], now)
            db.execute("UPDATE progress SET cursor=?,last_ok=? WHERE id=1", (json.dumps(report["cursor"]), now))
    with db:
        db.execute("DELETE FROM incidents WHERE stamp<?", (now-2592000,))
        db.execute("DELETE FROM mail WHERE at<?", (now-2592000,))
    deliver(now)
    time.sleep(15)
