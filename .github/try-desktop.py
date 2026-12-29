"""GitHub-hosted desktop smoke test. Run with Python 3.11+ and the installed/built executable."""

import csv
import ctypes
import http.client
import json
import os
from pathlib import Path
import re
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
import tomllib
from contextlib import closing, contextmanager


ROOT = Path(__file__).resolve().parents[1]
GUI_TIMEOUT = 90
STABLE_SECONDS = 3


class Failure(Exception):
    """Only fixed diagnostics go to the workflow log, never child output."""


def runner_temp():
    temp = Path(os.environ.get("RUNNER_TEMP", ""))
    expected_os = {"win32": "Windows", "darwin": "macOS", "linux": "Linux"}.get(sys.platform)
    if not (
        os.environ.get("GITHUB_ACTIONS") == "true"
        and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and expected_os and os.environ.get("RUNNER_OS") == expected_os
        and temp.is_absolute() and temp.is_dir()
    ):
        raise Failure("Refusing to launch outside a GitHub-hosted runner.")
    return temp.resolve()


def project_version():
    package = json.loads((ROOT / "apps/desktop/package.json").read_text(encoding="utf-8"))
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    if version != package["version"] or not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise Failure("Desktop package and Cargo workspace versions must agree.")
    return version


def profile(root):
    data, helpers = root / "data", root / "helpers"
    data.mkdir(parents=True)
    helpers.mkdir()
    (data / "app.json").write_text(json.dumps({
        "mode": "embedded", "sharing": False, "shortcut": "", "avatar": {"shown": False},
    }), encoding="utf-8")
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("LOKI_")}
    env.update(LOKI_DATA_DIR=str(data), LOKI_HELPERS_DIR=str(helpers))
    if sys.platform == "win32":
        env["WEBVIEW2_USER_DATA_FOLDER"] = str(root / "webview")
    else:
        home = root / "home"
        home.mkdir()
        env["HOME"] = str(home)
        for kind in ("DATA", "CONFIG", "CACHE", "STATE"):
            env[f"XDG_{kind}_HOME"] = str(home / kind.lower())
    return env


def tool(*args, empty_ok=False):
    try:
        result = subprocess.run(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, timeout=8)
    except subprocess.TimeoutExpired:
        raise Failure(f"{args[0]} timed out after 8 seconds.") from None
    except OSError:
        raise Failure(f"Cannot start the required runner utility {args[0]}.") from None
    if result.returncode and not (empty_ok and result.returncode == 1):
        raise Failure(f"{args[0]} failed while inspecting the test process.")
    return result.stdout.decode("utf-8", errors="replace")


def check_no_desktop(exe):
    # Tauri's single-instance plugin can otherwise activate an existing window.
    if sys.platform == "win32":
        rows = csv.reader(tool("tasklist.exe", "/FO", "CSV", "/NH").splitlines())
        names = [row[0].casefold() for row in rows if row]
    else:
        names = [Path(line.strip()).name.casefold() for line in tool("ps", "-A", "-o", "comm=").splitlines()]
    if not names or set(names) & {exe.name.casefold(), "loki-desktop", "loki-desktop.exe", "loki", "loki.exe"}:
        raise Failure("Cannot confirm an unused desktop. No existing process will be touched.")


def stop_owned(child):
    if child.poll() is not None:
        return
    if sys.platform == "win32":
        # The child handle stays open. Never select an application by image name.
        try:
            tool("taskkill.exe", "/PID", str(child.pid), "/T", "/F")
        except Failure:
            if child.poll() is None:
                child.kill()
    else:
        try:
            os.killpg(child.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    try:
        child.wait(timeout=5)
    except subprocess.TimeoutExpired:
        if sys.platform == "win32":
            child.kill()
        else:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        child.wait(timeout=5)


@contextmanager
def launched(exe, env, *args):
    try:
        child = subprocess.Popen(
            [str(exe), *args], env=env, cwd=env["LOKI_DATA_DIR"],
            start_new_session=sys.platform != "win32",
            stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            stdout=subprocess.PIPE if args else subprocess.DEVNULL,
        )
    except OSError as error:
        raise Failure(f"Cannot start the desktop executable (OS error {error.errno}).") from None
    try:
        yield child
    finally:
        try:
            stop_owned(child)
        finally:
            if child.stdout is not None:
                child.stdout.close()


def cli(exe, env, *args):
    with launched(exe, env, *args) as child:
        try:
            output, _ = child.communicate(timeout=45)
        except subprocess.TimeoutExpired:
            raise Failure(f"Desktop CLI {args[0]} timed out after 45 seconds.") from None
        if child.returncode:
            raise Failure(f"Desktop CLI {args[0]} failed (exit {child.returncode}).")
        return output.strip()


def check_versions(exe, env, version):
    if cli(exe, env, "--version") != f"Loki {version}".encode():
        raise Failure("Unexpected desktop --version response.")
    try:
        status = json.loads(cli(exe, env, "status", "--versions"))
    except ValueError:
        raise Failure("Desktop status --versions did not return JSON.") from None
    if not isinstance(status, dict) or any(status.get(key) != version for key in ("client", "server")):
        raise Failure("Desktop and embedded server must both match the project version.")


def netstat_rows(output, pid):
    for line in output.splitlines():
        fields = line.split()
        if len(fields) == 5 and fields[0] == "TCP" and fields[4] == str(pid):
            _, local, peer, state, _ = fields
            yield local, peer, "LISTEN" if state == "LISTENING" else state


def lsof_rows(output, pid):
    # Machine format: p = process, f = file descriptor, n = endpoints, TST = TCP state.
    owner = name = state = ""
    for field in [*output.splitlines(), "f"]:
        if field.startswith(("p", "f")):
            if owner == str(pid) and name and state:
                local, _, peer = name.partition("->")
                yield local, peer, state
            name = state = ""
            if field.startswith("p"):
                owner = field[1:]
        elif field.startswith("n"):
            name = field[1:]
        elif field.startswith("TST="):
            state = field[4:]


def incoming(rows):
    """Match the server side of a loopback connection to this PID's own listener."""
    listeners = set()
    established = set()
    for local, peer, state in rows:
        host, _, port = local.rpartition(":")
        if state == "LISTEN" and host not in ("127.0.0.1", "[::1]"):
            raise Failure("The desktop exposed a non-loopback TCP listener.")
        if host != "127.0.0.1" or not port.isdecimal():
            continue
        if state == "LISTEN" and 1024 <= int(port) <= 65535 and port != "25654":
            listeners.add(int(port))
        elif state == "ESTABLISHED" and re.fullmatch(r"127\.0\.0\.1:\d+", peer):
            established.add((int(port), peer))
    return {(port, peer) for port, peer in established if port in listeners}


def connections(pid):
    if sys.platform == "win32":
        return incoming(netstat_rows(tool("netstat.exe", "-ano"), pid))
    output = tool("lsof", "-nP", "-a", "-p", str(pid), "-iTCP", "-FpfnT", empty_ok=True)
    return incoming(lsof_rows(output, pid))


def healthy(port):
    # No proxy, redirect, authorization header or WebSocket handshake from the test.
    try:
        with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=2)) as conn:
            conn.request("GET", "/health", headers={"Connection": "close"})
            response = conn.getresponse()
            return response.status == 200 and response.read(3) == b"ok"
    except (OSError, http.client.HTTPException):
        return False


def welcomed(database):
    # On a fresh profile only Main creates the first conversation after 'welcome'.
    # Read a constant, never message content. Keep WAL visibility (no immutable=1).
    if not database.is_file():
        return False
    try:
        with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True, timeout=0.2)) as db:
            return db.execute("SELECT 1 FROM conversations LIMIT 1").fetchone() is not None
    except sqlite3.OperationalError:
        return False  # Startup or migration still in progress.


def windows_visible(pid):
    from ctypes import wintypes as wt

    user32 = ctypes.WinDLL("user32")
    callback = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    user32.EnumWindows.argtypes = [callback, wt.LPARAM]
    user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
    user32.IsWindowVisible.argtypes = [wt.HWND]
    user32.IsIconic.argtypes = [wt.HWND]
    user32.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
    found = False

    @callback
    def visit(hwnd, _):
        nonlocal found
        owner = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd) and not user32.IsIconic(hwnd):
            title = ctypes.create_unicode_buffer(128)
            user32.GetWindowTextW(hwnd, title, len(title))
            found = title.value == "Loki"
        return not found

    user32.EnumWindows(visit, 0)
    return found


def mac_visible(pid):
    # WindowServer metadata only. No screenshots, Accessibility or Apple Events.
    from ctypes import c_int, c_ssize_t, c_void_p

    cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    cg.CGWindowListCopyWindowInfo.argtypes = [ctypes.c_uint32, ctypes.c_uint32]
    cg.CGWindowListCopyWindowInfo.restype = c_void_p
    cf.CFArrayGetCount.argtypes = [c_void_p]
    cf.CFArrayGetCount.restype = c_ssize_t
    cf.CFArrayGetValueAtIndex.argtypes = [c_void_p, c_ssize_t]
    cf.CFArrayGetValueAtIndex.restype = c_void_p
    cf.CFDictionaryGetValue.argtypes = [c_void_p, c_void_p]
    cf.CFDictionaryGetValue.restype = c_void_p
    cf.CFNumberGetValue.argtypes = [c_void_p, c_ssize_t, c_void_p]
    cf.CFNumberGetValue.restype = ctypes.c_bool
    cf.CFRelease.argtypes = [c_void_p]
    cf.CFRelease.restype = None
    owner = c_void_p.in_dll(cg, "kCGWindowOwnerPID")
    layer = c_void_p.in_dll(cg, "kCGWindowLayer")

    def number(window, key):
        value = cf.CFDictionaryGetValue(window, key)
        result = c_int()
        if value and cf.CFNumberGetValue(value, 3, ctypes.byref(result)):  # kCFNumberSInt32Type
            return result.value
        return None

    windows = cg.CGWindowListCopyWindowInfo(1 | 16, 0)  # on-screen only, exclude desktop elements
    if not windows:
        return False
    try:
        for index in range(cf.CFArrayGetCount(windows)):
            window = cf.CFArrayGetValueAtIndex(windows, index)
            if number(window, owner) == pid and number(window, layer) == 0:
                return True
        return False
    finally:
        cf.CFRelease(windows)


def visible(pid):
    if sys.platform == "win32":
        return windows_visible(pid)
    if sys.platform == "darwin":
        return mac_visible(pid)
    return bool(tool("xdotool", "search", "--all", "--onlyvisible", "--pid", str(pid),
                     "--name", "^Loki$", empty_ok=True).strip())


def require_alive(child):
    code = child.poll()
    if code is not None:
        raise Failure(f"Desktop exited during startup (exit {code}).")


def check_gui(child, database):
    deadline = time.monotonic() + GUI_TIMEOUT
    since = {}
    waiting = "loki.db"
    while time.monotonic() < deadline:
        require_alive(child)
        pairs = set()
        if not database.is_file():
            waiting = "loki.db"
        elif not welcomed(database):
            waiting = "the first conversation after WebSocket welcome"
        elif not visible(child.pid):
            waiting = "a visible main window owned by the desktop PID"
        else:
            pairs = connections(child.pid)
            waiting = "a persistent inbound connection on the desktop's private ephemeral port"
        now = time.monotonic()
        since = {pair: since.get(pair, now) for pair in pairs}
        stable = {pair for pair, started in since.items() if now - started >= STABLE_SECONDS}
        if len({port for port, _ in stable}) > 1:
            raise Failure("More than one stable loopback listener. Cannot identify the embedded host.")
        if stable:
            # All candidates predate the probe. Match an original peer again
            # after the probe closes, never count our own HTTP connection.
            require_alive(child)
            waiting = "HTTP 200 /health with body 'ok' and the original WebView connection"
            port = next(iter(stable))[0]
            if healthy(port) and stable.intersection(connections(child.pid)) and visible(child.pid):
                require_alive(child)
                return port
        time.sleep(0.5)
    raise Failure(f"Desktop startup timed out waiting for {waiting}.")


def smoke(executable):
    temp = runner_temp()
    exe = Path(executable).resolve(strict=True)
    if not exe.is_file():
        raise Failure("Expected a desktop executable, not a bundle directory.")
    version = project_version()
    check_no_desktop(exe)
    with tempfile.TemporaryDirectory(prefix="loki-smoke-", dir=temp) as directory:
        root = Path(directory)
        check_versions(exe, profile(root / "cli"), version)
        print(f"Desktop and embedded host versions match {version}.", flush=True)
        gui = profile(root / "gui")
        check_no_desktop(exe)
        with launched(exe, gui) as child:
            port = check_gui(child, Path(gui["LOKI_DATA_DIR"]) / "loki.db")
    print(f"Desktop ready: main window, fresh conversation, stable TCP and /health on 127.0.0.1:{port}.")


def interrupted(_signum, _frame):
    raise KeyboardInterrupt


def main():
    if len(sys.argv) != 2:
        print("Usage: python .github/try-desktop.py <exe>", file=sys.stderr)
        return 2
    signal.signal(signal.SIGTERM, interrupted)
    try:
        smoke(sys.argv[1])
    except Failure as error:
        print(f"Desktop smoke failed: {error}", file=sys.stderr)
        return 1
    except (Exception, KeyboardInterrupt) as error:
        # Child diagnostics and exception payloads can contain private data.
        print(f"Desktop smoke failed: {type(error).__name__}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
