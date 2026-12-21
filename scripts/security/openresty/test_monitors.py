"""Offline fixtures only; no SSH, Docker socket or cluster is contacted."""
import io
import json
import runpy
import sys
from contextlib import redirect_stdout
from pathlib import Path, PurePosixPath
import os
import tempfile
import unittest
from unittest.mock import MagicMock, patch

import collect
import service_watch as health


class LogAccess(unittest.TestCase):
    def test_errors_do_not_conflate_access_and_missing_paths_or_expose_exception_text(self):
        args = dict(path="/var/log/modsec_audit.log", source="waf", cursor={}, once=False)
        cases = [(FileNotFoundError, "log_missing"), (NotADirectoryError, "log_missing"),
                 (PermissionError, "log_denied"), (IsADirectoryError, "log_not_file"),
                 (collect.NotLogFile, "log_not_file"), (collect.UnsafeLogPath, "log_unsafe"),
                 (OSError, "log_unavailable")]
        for exception, code in cases:
            with self.subTest(code=code), patch.object(collect, "poll", side_effect=exception("private")):
                self.assertEqual(collect.collect(args), {"error": code})

    def test_log_probe_reports_individual_failures_and_never_runs_gateway_tools(self):
        class LogPath(PurePosixPath):
            def resolve(self, strict=False):
                if str(self) == "/var/log/modsec_audit.log":
                    raise FileNotFoundError()
                if str(self) == "/var/log/auth.log":
                    raise PermissionError()
                return self if self.name != "secure" else LogPath("/var/log/auth.log")

            def is_file(self):
                return self.name != "kern.log"

        script = Path(__file__).with_name("manage.py")
        output = io.StringIO()
        with tempfile.TemporaryFile() as log, patch.dict(sys.modules, {"fcntl": object()}), \
                patch.object(sys, "argv", ["manage.py", '{"logsOnly":true}']), \
                patch("pathlib.Path", LogPath), patch("subprocess.run") as command, \
                patch.object(os, "O_NOFOLLOW", 0, create=True), patch.object(os, "O_NONBLOCK", 0, create=True), \
                patch.object(os, "open", side_effect=lambda *_: os.dup(log.fileno())), redirect_stdout(output):
            runpy.run_path(str(script))
            command.assert_not_called()
        result = json.loads(output.getvalue())
        self.assertEqual(result["issues"]["/var/log/modsec_audit.log"], "missing")
        self.assertEqual(result["issues"]["/var/log/auth.log"], "denied")
        self.assertEqual(result["issues"]["/var/log/secure"], "unsafe")
        self.assertEqual(result["issues"]["/var/log/kern.log"], "not_file")
        self.assertIn("/var/log/nginx/modsec_audit.log", result["paths"])
        self.assertNotIn("config", result)


class AccessRepair(unittest.TestCase):
    def setUp(self):
        # The target platform is Linux. Stub its user database on Windows.
        module = runpy.run_path(str(Path(__file__).with_name("log_access.py"))) if sys.platform != "win32" else None
        if module is None:
            with patch.dict(sys.modules, {"pwd": MagicMock()}):
                module = runpy.run_path(str(Path(__file__).with_name("log_access.py")))
        self.execute = module["execute"]
        self.items = self.execute.__globals__
        self.args = dict(path="/var/log/modsec_audit.log", source="waf")

    def test_rejects_unrelated_paths_and_changed_target(self):
        for path in ("/etc/shadow", "/var/log/../etc/shadow", "/var/log/auth.log"):
            with self.assertRaises(ValueError):
                self.execute(dict(self.args, path=path))
        with patch.dict(self.items, {"plan": lambda *_: dict(token="changed")}), patch.object(os, "open") as create:
            with self.assertRaises(ValueError):
                self.execute(dict(self.args, token="old"))
            create.assert_not_called()

    def test_exclusive_creation_never_overwrites_existing_contents(self):
        with tempfile.TemporaryDirectory() as folder:
            path = str(Path(folder) / "audit.log")
            args = dict(self.args, path=path, token="ok")
            preview = dict(action="create", token="ok", identity=None)
            with patch.dict(self.items, {"plan": lambda *_: preview}), \
                    patch.object(os, "O_NOFOLLOW", getattr(os, "O_NOFOLLOW", 0), create=True), \
                    patch.object(os, "O_NONBLOCK", getattr(os, "O_NONBLOCK", 0), create=True), \
                    patch.object(os, "fchmod", create=True) as chmod:
                self.assertTrue(self.execute(args)["done"])
                self.assertEqual(chmod.call_args.args[1], 0o600)
                Path(path).write_bytes(b"keep")
                with self.assertRaises(FileExistsError):
                    self.execute(args)
                self.assertEqual(Path(path).read_bytes(), b"keep")

    def test_acl_is_fixed_to_one_file_and_current_uid(self):
        with tempfile.NamedTemporaryFile() as log:
            info = os.fstat(log.fileno())
            preview = dict(action="acl", uid=123, token="ok", identity=self.items["fingerprint"](info))
            with patch.dict(self.items, {"plan": lambda *_: preview}), patch.object(os, "lstat", return_value=info), \
                    patch.object(os, "open", side_effect=lambda *_: os.dup(log.fileno())), \
                    patch.object(os, "O_NOFOLLOW", 0, create=True), patch.object(os, "O_NONBLOCK", 0, create=True), \
                    patch("subprocess.run") as run:
                run.return_value.returncode = 0
                self.assertTrue(self.execute(dict(self.args, token="ok"))["done"])
                self.assertEqual(run.call_args.args[0], ["/usr/bin/sudo", "-n", "--", "/usr/bin/setfacl",
                                 "-P", "-m", "u:123:r--", "--", self.args["path"]])

    def test_empty_log_waits_for_a_valid_audit_record(self):
        path = self.args["path"]
        with tempfile.TemporaryFile() as log, patch.object(collect, "Path") as fake_path, \
                patch.object(os, "open", side_effect=lambda *_: os.dup(log.fileno())), \
                patch.object(os, "O_NOFOLLOW", 0, create=True), patch.object(os, "O_NONBLOCK", 0, create=True):
            fake_path.return_value.resolve.return_value = path
            cursor = collect.poll(path, "waf", {})["cursor"]
            self.assertFalse(cursor["wafReady"])
            log.write(b"bad json\n")
            log.flush()
            cursor = collect.poll(path, "waf", cursor)["cursor"]
            self.assertFalse(cursor["wafReady"])
            log.seek(0, 2)
            log.write(b'{"transaction":{"messages":[]}}\n')
            log.flush()
            cursor = collect.poll(path, "waf", cursor)["cursor"]
            self.assertTrue(cursor["wafReady"])
            self.assertTrue(collect.poll(path, "waf", cursor)["cursor"]["wafReady"])


class Signals(unittest.TestCase):
    def test_cursor_keeps_rate_counts_across_polls_without_replaying_history(self):
        path = "/var/log/nginx/access.log"
        def line(code):
            return f'192.0.2.4 - - [19/Dec/2026:00:11:33 +0800] "GET /hidden HTTP/1.1" {code} 24\n'.encode()
        # Only substitute the host filesystem, preserving the actual read,
        # offsets, parser, grouping and JSON round-trip.
        with tempfile.TemporaryFile() as log, patch.object(collect, "Path") as fake_path, \
                patch.object(collect.os, "open", side_effect=lambda *_: os.dup(log.fileno())), \
                patch.object(collect.os, "O_NOFOLLOW", 0, create=True), \
                patch.object(collect.os, "O_NONBLOCK", 0, create=True):
            fake_path.return_value.resolve.return_value = path
            log.write(line(429) * 120)
            log.flush()
            first = collect.poll(path, "access", {})
            self.assertEqual(first["processed"], 0)
            self.assertFalse(first["events"])
            log.seek(0, 2)
            log.write(line(200) * 90)
            log.flush()
            second = collect.poll(path, "access", first["cursor"])
            self.assertEqual(second["processed"], 90)
            self.assertEqual(collect.poll(path, "access", second["cursor"])["processed"], 0)
            self.assertFalse(second["events"])
            self.assertNotIn("hidden", json.dumps(second))
            log.seek(0, 2)
            log.write(line(429) * 30)
            log.flush()
            third = collect.poll(path, "access", json.loads(json.dumps(second["cursor"])))
            self.assertEqual({v[0]: v[-1] for v in third["events"]}, {"too_many_requests": 30, "http_flood": 120})
            self.assertFalse(collect.poll(path, "access", third["cursor"])["events"])

    def test_http_requires_rate_and_pressure_in_same_window(self):
        counters = {}
        def req(code, ip="192.0.2.1", minute=10):
            line = f'{ip} - - [19/Dec/2026:00:{minute}:30 +0800] "GET /redacted HTTP/1.1" {code} 42'
            return collect.observe(line, "access", 1, counters)
        for _ in range(300):
            self.assertIsNone(req(200))
        for _ in range(29):
            self.assertIsNone(req(429))
        self.assertEqual(req(503)[0], "http_flood")
        self.assertIsNone(req(503))
        self.assertIsNone(req(503, minute=11))
        self.assertNotIn("192.0.", json.dumps(counters))
        self.assertNotIn("redacted", json.dumps(counters))
        hits = [req(503, f"192.0.2.{i % 15 + 1}", 12) for i in range(320)]
        self.assertEqual([v[0] for v in hits if v], ["distributed_flood"])

    def test_ssh_needs_matching_account_source_and_time(self):
        counters = {}
        def login(result, user, minute):
            line = f"2026-12-19T00:{minute}:30+08:00 host sshd[12]: {result} password for {user} from 192.0.2.5 port 42"
            return collect.observe(line, "auth", 1, counters)
        for _ in range(5):
            self.assertIsNone(login("Failed", "tester", 10))
        self.assertNotIn("tester", json.dumps(counters))
        self.assertIsNone(login("Accepted", "different", 11))
        self.assertEqual(login("Accepted", "tester", 11)[0], "ssh_after_failures")
        self.assertIsNone(login("Accepted", "tester", 11))
        for _ in range(5):
            login("Failed", "tester", 12)
        self.assertIsNone(login("Accepted", "tester", 20))

    def test_kernel_audit_and_waf(self):
        counters = {}
        line = "2026-12-19T00:02:10Z demo kernel: [UFW BLOCK] SRC=192.0.2.4 DPT="
        for port in range(9):
            self.assertIsNone(collect.observe(line + str(port), "firewall", 1, counters))
        self.assertIsNone(collect.observe(line + "8", "firewall", 1, counters))
        self.assertEqual(collect.observe(line + "9", "firewall", 1, counters)[0], "port_scan")
        self.assertEqual(collect.observe("kernel: TCP: Possible SYN flooding", "firewall", 60, {})[0], "syn_flood")
        self.assertIsNone(collect.parse("type=ADD_USER res=failed", "audit", 120))
        self.assertEqual(collect.parse("type=ADD_USER res=success", "audit", 120)[0], "account_change")
        for tag, expected in [("rce","waf_rce"),("xss","waf_xss"),("lfi","waf_file"),("ssrf","waf_ssrf"),("sqli","sqli_suspected")]:
            data = {"transaction": {"messages": [{"details": {"tags": ["attack-" + tag]}, "message":"hidden"}]}}
            result = collect.parse(json.dumps(data), "waf", 120)
            self.assertEqual(result[0], expected)
            self.assertNotIn("hidden", str(result))


class Services(unittest.TestCase):
    @patch.object(health, "run")
    def test_nginx_confirmation_and_recovery(self, run):
        run.return_value = ["ActiveState=inactive", "LoadState=loaded"]
        check = lambda at, cursor: health.check("nginx", "nginx:nginx.service", cursor, False, at)
        first = check(100, {})
        self.assertFalse(first["events"])
        self.assertFalse(check(105,first["cursor"])["events"])
        self.assertFalse(check(200,first["cursor"])["events"])
        second = check(116,first["cursor"])
        self.assertEqual(second["events"][0][0], "nginx_inactive")
        run.return_value = ["ActiveState=active","LoadState=loaded"]
        third = check(132,second["cursor"])
        self.assertFalse(third["clean"])
        self.assertTrue(check(148,third["cursor"])["clean"])
        run.return_value = ["ActiveState=inactive", "LoadState=not-found"]
        with self.assertRaises(LookupError):
            check(164, {})

    @patch.object(health, "run")
    def test_old_exits_are_ignored_but_new_failures_confirmed(self, run):
        run.return_value = ["old\texited\tExited (1) 3 days ago", "web\trunning\tUp 6 hours"]
        first = health.check("docker", "docker:*", {}, False, 100)
        self.assertEqual(first["cursor"]["faults"], 0)
        run.return_value = ["old\texited\tExited (1) 3 days ago", "web\texited\tExited (1) 2 seconds ago"]
        second = health.check("docker", "docker:*", first["cursor"], False, 116)
        self.assertFalse(second["events"])
        third = health.check("docker", "docker:*", second["cursor"], False, 132)
        self.assertEqual([event[3] for event in third["events"]], ["web"])

    @patch.object(health, "run")
    def test_service_faults(self, run):
        run.return_value = ["web\trunning\tUp 3 hours (unhealthy)", "job\texited\tExited (0) 3 days ago"]
        result = health.check("docker","docker:*",{},True,120)
        self.assertEqual([v[0] for v in result["events"]], ["container_unhealthy"])
        run.return_value = ["prod web Running CrashLoopBackOff <none> <none>",
                            "prod done Succeeded <none> <none> <none>",
                            "prod db Pending <none> ErrImagePull <none>"]
        result = health.check("kubernetes","kubernetes:prod",{},True,120)
        self.assertEqual([v[0] for v in result["events"]], ["pod_crashloop","pod_image_pull"])
        run.return_value = ["one True", "two False"]
        self.assertEqual(health.check("nodes","nodes:*",{},True,120)["events"][0][3],"two")
        with self.assertRaises(ValueError):
            health.check("systemd","systemd:--bad",{},True,120)


if __name__ == "__main__":
    unittest.main()
