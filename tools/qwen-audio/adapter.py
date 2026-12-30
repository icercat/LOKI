"""LOKI's loopback-only OpenAI audio subset. The listener uses only the stdlib."""

import argparse
import base64
import io
import json
import os
import re
import struct
import subprocess
import threading
import time
import wave
from http.client import parse_headers
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


ADDRESS = ("127.0.0.1", 18093)
TTS = "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice"
ASR = "Qwen/Qwen3-ASR-0.6B"
VOICES = ("Vivian", "Serena", "Uncle_Fu", "Dylan", "Eric", "Ryan", "Aiden", "Ono_Anna", "Sohee")
LANGUAGES = {"auto": None, "zh": "Chinese", "zh-tw": "Chinese", "zh-cn": "Chinese",
             "ja": "Japanese", "en": "English", "ko": "Korean"}
LANGUAGES.update({name.lower(): name for name in list(LANGUAGES.values()) if name})
IDLE_SECONDS = 45


def require(condition):
    if not condition:
        raise ValueError("invalid audio request")


def speech(body):
    data = json.loads(body.decode("utf-8"))
    require(isinstance(data, dict) and all(isinstance(v, str) for v in data.values()))
    require(data.keys() <= {"model", "input", "voice", "language", "response_format"})
    require(data.get("model", TTS) == TTS and data.get("response_format", "wav") == "wav")
    text = data["input"].strip()
    require(0 < len(text) <= 512 and all(c.isprintable() or c in "\n\r\t" for c in text))
    voice = data.get("voice", "Vivian").lower()
    speaker = next((v for v in VOICES if v.lower() == voice), None)
    require(speaker is not None)
    language = LANGUAGES[data.get("language", "auto").lower()]
    if not language:
        language = "Japanese" if re.search("[ぁ-ゖァ-ヺｦ-ﾝ]", text) else "Auto"
    return {"text": text, "speaker": speaker, "language": language}


def transcription(content_type, body):
    # Only the four flat form fields sent by reqwest. Never open a supplied filename.
    match = re.fullmatch(r'multipart/form-data;\s*boundary="?([\w.-]{1,70})"?', content_type, re.ASCII)
    require(match)
    boundary = b"--" + match[1].encode("ascii")
    parts = body.split(boundary, 6)
    require(3 <= len(parts) <= 6 and parts[0] == b"" and parts[-1] in (b"--", b"--\r\n"))
    fields = {}
    for part in parts[1:-1]:
        require(part.startswith(b"\r\n") and part.endswith(b"\r\n"))
        head, separator, value = part[2:-2].partition(b"\r\n\r\n")
        require(separator and len(head) <= 1024 and head.count(b"\n") <= 4)
        headers = parse_headers(io.BytesIO(head + b"\r\n\r\n"))
        require(headers.get_content_disposition() == "form-data")
        name = headers.get_param("name", header="content-disposition")
        require(name in ("file", "model", "response_format", "language") and name not in fields)
        if name == "file":
            require(headers.get_content_type() in ("audio/wav", "audio/x-wav", "application/octet-stream"))
            fields[name] = value
        else:
            require(len(value) <= 128)
            fields[name] = value.decode("utf-8")
    require(fields.get("model", "default") in ("default", ASR))
    require(fields.get("response_format", "json") == "json")
    language = LANGUAGES[fields.get("language", "auto").lower()]
    with wave.open(io.BytesIO(fields["file"]), "rb") as wav:
        require((wav.getnchannels(), wav.getsampwidth(), wav.getframerate()) == (1, 2, 16000))
        frames = wav.getnframes()
        require(0 < frames <= 60 * 16000)
        pcm = wav.readframes(frames)
        require(len(pcm) == 2 * frames)
    return {"pcm": base64.b64encode(pcm).decode("ascii"), "language": language}


class Models:
    """One persistent worker at a time. Each SDK pins a different transformers."""

    def __init__(self, device):
        self.device = device
        self.kind = self.process = None

    def start(self, kind):
        root = Path(os.environ["LOCALAPPDATA"]) / "LOKI-Qwen-Audio"
        python = root / kind / "Scripts" / "python.exe"
        model = root / "models" / kind
        if not (model / "model.safetensors").is_file():
            raise FileNotFoundError("missing local model")
        return subprocess.Popen(
            [str(python), "-I", "-B", str(Path(__file__).with_name("worker.py")),
             kind, self.device, str(model)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )

    def unload(self):
        if self.process:
            with self.process as proc:
                proc.kill()
            self.process = self.kind = None

    def expire(self):
        if self.process and (self.process.poll() is not None or time.monotonic() - self.last >= IDLE_SECONDS):
            self.unload()

    def run(self, kind, data):
        if self.kind != kind:
            self.unload()
            self.process = self.start(kind)
            self.kind = kind
        proc = self.process
        # Both Rust providers give us 60 seconds, including cold start.
        timer = threading.Timer(55, proc.kill)
        timer.start()
        try:
            proc.stdin.write(json.dumps(data).encode("ascii") + b"\n")
            proc.stdin.flush()
            line = proc.stdout.readline(8 * 1024 * 1024)
            if not line.endswith(b"\n"):
                raise OSError("worker unavailable")
            result = base64.b64decode(line[:-1], validate=True)
            self.last = time.monotonic()
            return result
        except Exception:
            self.unload()
            raise
        finally:
            timer.cancel()


class Handler(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *args):
        pass

    def reply(self, status, body, mime="application/json"):
        if isinstance(body, dict):
            body = json.dumps(body).encode("ascii")
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def local(self):
        return (self.headers.get_all("Host") == ["127.0.0.1:18093"]
                and "Origin" not in self.headers and "Sec-Fetch-Site" not in self.headers)

    def do_GET(self):
        if not self.local() or self.path != "/health":
            return self.reply(404, {"error": "not found"})
        models = self.server.models
        self.reply(200, {"status": "ok", "device": models.device, "loaded": models.kind})

    def do_POST(self):
        if not self.local():
            return self.reply(403, {"error": "local requests only"})
        if self.path not in ("/v1/audio/speech", "/v1/audio/transcriptions"):
            return self.reply(404, {"error": "not found"})
        tts = self.path == "/v1/audio/speech"
        try:
            require("Transfer-Encoding" not in self.headers and "Content-Encoding" not in self.headers)
            require(len(self.headers.get_all("Content-Type", [])) == 1)
            require(len(self.headers.get_all("Content-Length", [])) == 1)
            require(re.fullmatch("[0-9]{1,10}", self.headers["Content-Length"]))
            size = int(self.headers["Content-Length"])
            if size > (16384 if tts else 2 * 1024 * 1024):
                return self.reply(413, {"error": "request too large"})
            require(not tts or self.headers.get_content_type() == "application/json")
            body = self.rfile.read(size)
            require(size and len(body) == size)
            data = speech(body) if tts else transcription(self.headers["Content-Type"], body)
        except (ValueError, KeyError, EOFError, wave.Error, struct.error, RuntimeError, OSError):
            return self.reply(400, {"error": "invalid audio request"})
        try:
            result = self.server.models.run("tts" if tts else "asr", data)
        except (OSError, ValueError):
            return self.reply(503, {"error": "check local model, device and worker timeout"})
        self.reply(200, result, "audio/wav" if tts else "application/json")


class Server(HTTPServer):
    # Serial by design so a model cannot be evicted mid-inference.
    allow_reuse_address = False

    def service_actions(self):
        self.models.expire()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--cpu", action="store_true")
    models = Models("cpu" if parser.parse_args().cpu else "cuda:0")
    with Server(ADDRESS, Handler) as server:
        server.models = models
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            models.unload()
