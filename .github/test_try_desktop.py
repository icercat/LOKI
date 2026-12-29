"""Offline tests for try-desktop.py. No desktop executable or live socket needed."""

import importlib.util
import io
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch


spec = importlib.util.spec_from_file_location("desktop_smoke", Path(__file__).with_name("try-desktop.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)

LSOF = """p412
f18
n127.0.0.1:53480
TST=LISTEN
TQR=0
f20
n127.0.0.1:53480->127.0.0.1:54221
TST=ESTABLISHED
p413
f19
n*:8888
TST=LISTEN
"""
NETSTAT = """
  TCP    127.0.0.1:53480    0.0.0.0:0          LISTENING     412
  TCP    127.0.0.1:53480    127.0.0.1:54221    ESTABLISHED   412
  TCP    127.0.0.1:54221    127.0.0.1:53480    ESTABLISHED   413
  TCP    [::]:8888          [::]:0             LISTENING     413
  UDP    0.0.0.0:34567      *:*                              412
"""
PAIR = (53480, "127.0.0.1:54221")


class DesktopSmokeTests(unittest.TestCase):
    def test_rejects_local_and_shared_runners_before_inspecting_processes(self):
        for actions, runner in [("false", "github-hosted"), ("true", "self-hosted")]:
            with patch.dict(os.environ, GITHUB_ACTIONS=actions, RUNNER_ENVIRONMENT=runner), \
                    patch.object(smoke, "tool") as tool, patch.object(smoke, "launched") as start:
                with self.assertRaisesRegex(smoke.Failure, "GitHub-hosted"):
                    smoke.smoke("not-an-executable")
                tool.assert_not_called()
                start.assert_not_called()

    def test_refuses_an_existing_instance(self):
        for system, processes in [("darwin", "/Apps/Loki.app/Contents/MacOS/loki-desktop\n"),
                                  ("linux", "loki-desktop\n"),
                                  ("win32", '"loki-desktop.exe","123","Console"\r\n')]:
            with patch.object(smoke.sys, "platform", system), patch.object(smoke, "tool", return_value=processes):
                with self.assertRaisesRegex(smoke.Failure, "existing process"):
                    smoke.check_no_desktop(Path("loki-desktop"))

    def test_cli_and_gui_get_disjoint_fresh_profiles(self):
        with tempfile.TemporaryDirectory() as folder, patch.dict(
            os.environ, LOKI_CLIENT_TOKEN="private", LOKI_CLIENT_URL="unused",
            LOKI_DATA_DIR="old", LOKI_HELPERS_DIR="old", loki_listen="unused",
        ):
            envs = [smoke.profile(Path(folder) / name) for name in ("cli", "gui")]
            for key in ("LOKI_DATA_DIR", "LOKI_HELPERS_DIR"):
                self.assertNotEqual(envs[0][key], envs[1][key])
            for env in envs:
                self.assertEqual({k for k in env if k.upper().startswith("LOKI_")},
                                 {"LOKI_DATA_DIR", "LOKI_HELPERS_DIR"})
                data = Path(env["LOKI_DATA_DIR"])
                self.assertEqual([p.name for p in data.iterdir()], ["app.json"])
                self.assertEqual(json.loads((data / "app.json").read_text()), {
                    "mode": "embedded", "sharing": False, "shortcut": "", "avatar": {"shown": False},
                })
                self.assertFalse(list(Path(env["LOKI_HELPERS_DIR"]).iterdir()))

    def test_version_requires_both_cli_fields_without_echoing_errors(self):
        with patch.object(smoke, "cli", side_effect=[b"Loki 1.2.3", b'{"client":"1.2.3","server":"1.2.3"}']):
            smoke.check_versions(None, {}, "1.2.3")
        for reply in (b'{"client":"1.2.3","server":"private"}', b'{"server":"1.2.3"}', b"private"):
            with patch.object(smoke, "cli", side_effect=[b"Loki 1.2.3", reply]):
                with self.assertRaises(smoke.Failure) as caught:
                    smoke.check_versions(None, {}, "1.2.3")
                self.assertNotIn("private", str(caught.exception))

    def test_only_owner_inbound_established_connection_counts(self):
        self.assertEqual(smoke.incoming(smoke.netstat_rows(NETSTAT, 412)), {PAIR})
        self.assertEqual(smoke.incoming(smoke.lsof_rows(LSOF, 412)), {PAIR})
        for bad in (LSOF.replace("ESTABLISHED", "CLOSE_WAIT"),
                    LSOF.replace("53480->", "53481->"),
                    LSOF.replace("53480", "25654"),
                    LSOF.replace("->127.0.0.1", "->192.0.2.1")):
            self.assertFalse(smoke.incoming(smoke.lsof_rows(bad, 412)))
        with self.assertRaisesRegex(smoke.Failure, "non-loopback"):
            smoke.incoming(smoke.netstat_rows(NETSTAT, 413))
        with self.assertRaisesRegex(smoke.Failure, "non-loopback"):
            smoke.incoming(smoke.lsof_rows(LSOF, 413))

    def test_empty_database_is_not_a_webview_handshake(self):
        with tempfile.TemporaryDirectory() as folder:
            database = Path(folder).resolve() / "loki.db"
            self.assertFalse(smoke.welcomed(database))
            self.assertFalse(database.exists())
            with smoke.closing(sqlite3.connect(database)) as db:
                db.execute("PRAGMA journal_mode=WAL")
                db.execute("CREATE TABLE conversations(id INTEGER)")
                self.assertFalse(smoke.welcomed(database))
                db.execute("INSERT INTO conversations VALUES (1)")
                db.commit()
                self.assertTrue(smoke.welcomed(database))

    def test_health_only_after_the_same_connection_persists_and_is_rechecked(self):
        other = (53480, "127.0.0.1:54222")
        child = Mock(pid=412, poll=Mock(return_value=None))
        clock = Mock(now=0)
        database = Mock(is_file=Mock(return_value=True))
        samples = iter([{PAIR}, {other}, {PAIR}, {PAIR}, {PAIR}, {PAIR}, {PAIR}])
        with patch.object(smoke.time, "monotonic", side_effect=lambda: clock.now), \
                patch.object(smoke.time, "sleep", side_effect=lambda _: setattr(clock, "now", clock.now + 1)), \
                patch.object(smoke, "welcomed", return_value=True), \
                patch.object(smoke, "visible", return_value=True), \
                patch.object(smoke, "connections", side_effect=samples) as sockets, \
                patch.object(smoke, "healthy", return_value=True) as health:
            self.assertEqual(smoke.check_gui(child, database), 53480)
            self.assertEqual(clock.now, 5)
            health.assert_called_once_with(53480)
            self.assertEqual(sockets.call_count, 7)

    def test_hidden_window_times_out_without_http_probe(self):
        child = Mock(pid=412, poll=Mock(return_value=None))
        with patch.object(smoke.time, "monotonic", side_effect=[0, 1, 1, 999]), \
                patch.object(smoke.time, "sleep"), patch.object(smoke, "welcomed", return_value=True), \
                patch.object(smoke, "visible", return_value=False), patch.object(smoke, "healthy") as probe:
            with self.assertRaisesRegex(smoke.Failure, "visible main window"):
                smoke.check_gui(child, Mock())
            probe.assert_not_called()

    def test_http_probe_cannot_replace_the_prior_webview_connection(self):
        child = Mock(pid=412, poll=Mock(return_value=None))
        samples = [{PAIR}, {PAIR}, {(PAIR[0], "127.0.0.1:61000")}]
        with patch.object(smoke.time, "monotonic", side_effect=[0, 1, 1, 5, 5, 999]), \
                patch.object(smoke.time, "sleep"), patch.object(smoke, "welcomed", return_value=True), \
                patch.object(smoke, "visible", return_value=True), \
                patch.object(smoke, "connections", side_effect=samples), \
                patch.object(smoke, "healthy", return_value=True):
            with self.assertRaisesRegex(smoke.Failure, "original WebView connection"):
                smoke.check_gui(child, Mock())

    def test_health_is_local_and_requires_the_expected_response(self):
        with patch.object(smoke.http.client, "HTTPConnection") as http:
            conn = http.return_value
            response = conn.getresponse.return_value
            for status, body, ok in [(302, b"ok", False), (200, b"bad", False), (200, b"ok", True)]:
                response.status = status
                response.read.return_value = body
                self.assertEqual(smoke.healthy(54321), ok)
                http.assert_called_with("127.0.0.1", 54321, timeout=2)
                conn.request.assert_called_with("GET", "/health", headers={"Connection": "close"})
            self.assertEqual(conn.close.call_count, 3)

    def test_timeout_cleans_up_only_the_launched_child_and_never_logs_output(self):
        child = Mock(pid=412, poll=Mock(return_value=None), stdout=io.BytesIO())
        child.communicate.side_effect = subprocess.TimeoutExpired("private", 1, output=b"private")
        with patch.object(smoke.sys, "platform", "win32"), \
                patch.object(subprocess, "Popen", return_value=child), patch.object(smoke, "tool") as tool:
            with self.assertRaisesRegex(smoke.Failure, "timed out") as caught:
                smoke.cli("fixture", {"LOKI_DATA_DIR": "unused"}, "--version")
            self.assertNotIn("private", str(caught.exception))
            tool.assert_called_once_with("taskkill.exe", "/PID", "412", "/T", "/F")
            child.wait.assert_called_once_with(timeout=5)
            self.assertTrue(child.stdout.closed)

    def test_unix_failure_targets_only_the_new_session_and_skips_exited_children(self):
        child = Mock(pid=412, poll=Mock(return_value=None), stdout=None)
        with patch.object(smoke.sys, "platform", "linux"), \
                patch.object(subprocess, "Popen", return_value=child) as start, \
                patch.object(os, "killpg", create=True) as stop:
            with self.assertRaisesRegex(smoke.Failure, "test failure"):
                with smoke.launched("fixture", {"LOKI_DATA_DIR": "unused"}):
                    raise smoke.Failure("test failure")
            self.assertTrue(start.call_args.kwargs["start_new_session"])
            child.poll.return_value = 1
            smoke.stop_owned(child)
            stop.assert_called_once_with(child.pid, smoke.signal.SIGTERM)


if __name__ == "__main__":
    unittest.main()
