"""Optional read-only audience feed and manual OBS controls. See docs/stream.md."""
import argparse
import collections
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import ssl
import sys
import tempfile
import threading
import time
from urllib.parse import urlencode
from urllib.request import Request, urlopen


class Audience:
    def __init__(self):
        self.messages = collections.deque(maxlen=500)
        self.lock = threading.Lock()

    def add(self, service, message):
        # No raw chat, account names or instructions leave this process.
        tags = ("cheers" if re.search("GG|好球|漂亮|太神|贏了|讚", message, re.I) else
                "laughs" if re.search("哈哈|笑死|lol|lmao|www|XD|草", message, re.I) else
                "questions" if "?" in message or "？" in message else "other")
        with self.lock:
            self.messages.append((time.monotonic(), service, tags))

    def counts(self):
        counts = collections.Counter()
        cutoff = time.monotonic() - 60
        with self.lock:
            for at, service, tag in self.messages:
                if at >= cutoff:
                    counts[service] += 1
                    counts[tag] += 1
        return {name: counts[name] for name in ["twitch", "youtube", "cheers", "laughs", "questions"]}


def twitch(channel, audience, stop):
    import socket

    user = os.environ["LOKI_TWITCH_NAME"]
    token = os.environ["LOKI_TWITCH_OAUTH"].removeprefix("oauth:")
    if not all(re.fullmatch(r"[A-Za-z0-9_]+", s) for s in (channel, user, token)):
        raise ValueError("invalid Twitch parameters")
    host = "irc.chat.twitch.tv"
    with socket.create_connection((host, 6697), timeout=20) as plain:
        with ssl.create_default_context().wrap_socket(plain, server_hostname=host) as irc:
            def send(line):
                irc.sendall((line + "\r\n").encode())

            send("PASS oauth:" + token)
            send("NICK " + user.lower())
            send("JOIN #" + channel.lower())
            irc.settimeout(2)
            pending = b""
            while not stop.is_set():
                try:
                    part = irc.recv(4096)
                except socket.timeout:
                    continue
                if not part:
                    return
                pending += part
                if len(pending) > 32768:
                    return
                while b"\r\n" in pending:
                    raw, pending = pending.split(b"\r\n", 1)
                    line = raw.decode("utf-8", errors="replace")
                    if line.startswith("PING "):
                        send("PONG " + line[5:])
                    if " NOTICE * :Login authentication failed" in line:
                        raise ValueError("Twitch sign-in failed")
                    marker = " PRIVMSG #" + channel.lower() + " :"
                    if marker in line:
                        audience.add("twitch", line.partition(marker)[2])


def youtube(chat, audience, stop):
    token = os.environ["LOKI_YOUTUBE_TOKEN"]
    params = dict(liveChatId=chat, part="snippet", maxResults=200)
    while not stop.is_set():
        url = "https://www.googleapis.com/youtube/v3/liveChat/messages?" + urlencode(params)
        req = Request(url, headers={"Authorization": "Bearer " + token})
        with urlopen(req, timeout=20) as response:
            page = json.load(response)
        if "pageToken" in params:
            for message in page.get("items", []):
                value = message["snippet"].get("displayMessage")
                if value:
                    audience.add("youtube", value)
        if not page.get("nextPageToken") or page.get("offlineAt"):
            return
        params["pageToken"] = page["nextPageToken"]
        stop.wait(max(1, page.get("pollingIntervalMillis", 5000) / 1000))


def monitor(adapter, name, audience, stop):
    while not stop.is_set():
        try:
            adapter(name, audience, stop)
        except (OSError, ValueError, KeyError) as problem:
            print(adapter.__name__, type(problem).__name__, file=sys.stderr)
        if stop.wait(30):
            break


def stream(args):
    audience = Audience()
    stop = threading.Event()
    active = []
    for source, adapter in [(args.twitch, twitch), (args.youtube, youtube)]:
        if source:
            thread = threading.Thread(target=monitor, args=(adapter, source, audience, stop), daemon=True)
            active.append(thread)
            thread.start()
    if not active:
        raise ValueError("Specify --youtube LIVE_CHAT_ID or --twitch CHANNEL")
    path = args.summary.absolute()
    if path.is_symlink():
        raise ValueError("Use a regular file for the summary")
    if path.exists() and (not path.is_file() or path.stat().st_size > 1024 or
                          not set(json.loads(path.read_text(encoding="utf-8"))) == set(audience.counts()) | {"time"}):
        raise ValueError("Use a dedicated summary file")
    try:
        while not stop.is_set():
            update = audience.counts()
            update["time"] = int(datetime.now(timezone.utc).timestamp())
            with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, delete=False) as out:
                json.dump(update, out)
            scratch = Path(out.name)
            try:
                scratch.replace(path)
            finally:
                scratch.unlink(missing_ok=True)
            stop.wait(3)
    except KeyboardInterrupt:
        pass
    finally:
        stop.set()


def obs(args):
    import obsws_python
    client = obsws_python.ReqClient(host="127.0.0.1", port=args.port, password=os.environ["LOKI_OBS_PASSWORD"], timeout=5)
    try:
        names = [scene["sceneName"] for scene in client.get_scene_list().scenes]
        if args.scene is None:
            print("\n".join(names))
        elif args.scene in names:
            client.set_current_program_scene(args.scene)
        else:
            raise ValueError("Unknown scene")
    finally:
        client.disconnect()


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(required=True)
    watch = commands.add_parser("chat")
    watch.add_argument("--summary", type=Path, required=True)
    watch.add_argument("--twitch")
    watch.add_argument("--youtube")
    watch.set_defaults(run=stream)
    control = commands.add_parser("obs")
    control.add_argument("--port", type=int, default=4455)
    control.add_argument("--scene")
    control.set_defaults(run=obs)
    parsed = cli.parse_args()
    parsed.run(parsed)
