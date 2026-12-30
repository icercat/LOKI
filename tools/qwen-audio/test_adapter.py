import base64
import io
import json
import sys
import unittest
import wave
from unittest.mock import MagicMock, Mock, patch

import adapter
import worker


def recording(frames=160):
    output = io.BytesIO()
    with wave.open(output, "wb") as wav:
        wav.setparams((1, 2, 16000, 0, "NONE", ""))
        wav.writeframes(b"\x01\x00" * frames)
    return output.getvalue()


def multipart(audio, language=None):
    body = (b'--abc\r\nContent-Disposition: form-data; name="file"; filename="speech.wav"\r\n'
            b'Content-Type: audio/wav\r\n\r\n' + audio + b'\r\n')
    fields = {"model": adapter.ASR, "response_format": "json"}
    if language:
        fields["language"] = language
    for key, value in fields.items():
        body += f'--abc\r\nContent-Disposition: form-data; name="{key}"\r\n\r\n{value}\r\n'.encode()
    return body + b"--abc--\r\n"


class Requests(unittest.TestCase):
    def setUp(self):
        self.server = Mock()
        self.models = self.server.models
        self.models.device = "cpu"
        self.models.kind = None

    def request(self, body=b"", headers="", asr=False, health=False):
        path = "GET /health" if health else "POST /v1/audio/" + ("transcriptions" if asr else "speech")
        mime = "multipart/form-data; boundary=abc" if asr else "application/json"
        raw = (f"{path} HTTP/1.1\r\nHost: 127.0.0.1:18093\r\nContent-Type: {mime}\r\n"
               f"Content-Length: {len(body)}\r\n{headers}\r\n").encode() + body
        connection = Mock()
        connection.makefile.return_value = io.BytesIO(raw)
        adapter.Handler(connection, ("127.0.0.1", 1), self.server)
        response = b"".join(call.args[0] for call in connection.sendall.call_args_list)
        head, _, data = response.partition(b"\r\n\r\n")
        return int(head.split()[1]), head, data

    def test_speech(self):
        wav = recording()
        self.models.run.return_value = wav
        body = dict(input="こんにちは", model=adapter.TTS, response_format="wav")
        status, headers, data = self.request(json.dumps(body).encode())
        self.assertEqual((status, data), (200, wav))
        self.assertIn(b"Content-Type: audio/wav", headers)
        self.models.run.assert_called_with("tts", dict(text="こんにちは", speaker="Vivian", language="Japanese"))
        body.update(input="您好", voice="ono_anna", language="Auto")
        self.request(json.dumps(body).encode())
        self.models.run.assert_called_with("tts", dict(text="您好", speaker="Ono_Anna", language="Auto"))

    def test_transcription(self):
        self.models.run.return_value = b'{"text":"hello"}'
        for hint, language in [(None, None), ("zh", "Chinese"), ("ja", "Japanese")]:
            status, _, result = self.request(multipart(recording(), hint), asr=True)
            self.assertEqual((status, json.loads(result)), (200, {"text": "hello"}))
            self.models.run.assert_called_with("asr", dict(language=language,
                pcm=base64.b64encode(b"\x01\x00" * 160).decode()))

    def test_invalid_requests_never_load_a_model(self):
        for fields in [dict(model="../other"), dict(voice="unknown"), dict(input="x" * 513),
                       dict(response_format="mp3"), dict(ref_audio="https://invalid/"), dict(input="")]:
            self.assertEqual(self.request(json.dumps({"input": "ok", **fields}).encode())[0], 400)
        for audio in [b"https://invalid/", recording(0), recording()[:-1], recording(960001)]:
            self.assertEqual(self.request(multipart(audio), asr=True)[0], 400)
        self.assertEqual(self.request(b"x" * 16385)[0], 413)
        self.assertEqual(self.request(b'{"input":"ok"}', "Origin: https://invalid\r\n")[0], 403)
        self.assertEqual(self.request(b'{"input":"ok"}', "Transfer-Encoding: chunked\r\n")[0], 400)
        self.assertEqual(self.request(health=True)[0], 200)
        self.models.run.assert_not_called()

    def test_unavailable(self):
        self.models.run.side_effect = OSError("private path")
        status, _, data = self.request(b'{"input":"ok"}')
        self.assertEqual(status, 503)
        self.assertNotIn(b"private", data)


class SdkCalls(unittest.TestCase):
    def test_local_only_loaders(self):
        modules = {name: Mock() for name in ("torch", "qwen_tts", "qwen_asr")}
        with patch.dict(sys.modules, modules):
            for kind, name in (("tts", "Qwen3TTSModel"), ("asr", "Qwen3ASRModel")):
                worker.load(kind, "cpu", "local")
                loader = getattr(modules["qwen_" + kind], name).from_pretrained
                args, options = loader.call_args
                self.assertEqual(args, ("local",))
                self.assertEqual(options["device_map"], "cpu")
                self.assertTrue(options["local_files_only"])
                self.assertTrue(options["use_safetensors"])
                self.assertFalse(options["trust_remote_code"])

    def test_in_memory_audio(self):
        model, numpy = Mock(), MagicMock()
        model.generate_custom_voice.return_value = ([object()], 24000)
        numpy.asarray.return_value.reshape.return_value.size = 160
        numpy.clip.return_value.__mul__.return_value.astype.return_value.tobytes.return_value = bytes(320)
        model.transcribe.return_value = [Mock(text="你好")]
        with patch.dict(sys.modules, {"numpy": numpy}):
            data = dict(text="おはよう", speaker="Vivian", language="Japanese")
            sound = worker.synthesize(model, data)
            model.generate_custom_voice.assert_called_once_with(**data, max_new_tokens=1024)
            with wave.open(io.BytesIO(sound)) as wav:
                self.assertEqual((wav.getframerate(), wav.getnframes()), (24000, 160))
            result = worker.transcribe(model, dict(pcm="AAA=", language=None))
            self.assertEqual(json.loads(result), {"text": "你好"})
            self.assertEqual(model.transcribe.call_args.kwargs["audio"][1], 16000)
            self.assertIsNone(model.transcribe.call_args.kwargs["language"])


class Residency(unittest.TestCase):
    def test_reuse_switch_and_idle(self):
        models = adapter.Models("cpu")
        events = []

        def start(kind):
            events.append(kind)
            proc = Mock()
            proc.__enter__ = Mock(return_value=proc)
            proc.__exit__ = Mock()
            proc.kill.side_effect = lambda: events.append("stop")
            proc.poll.return_value = None
            proc.stdout.readline.return_value = b"b2s=\n"
            return proc

        models.start = start
        with patch("adapter.time.monotonic", return_value=100):
            for kind in ["tts", "tts", "asr"]:
                self.assertEqual(models.run(kind, {}), b"ok")
            models.expire()
        self.assertEqual(events, ["tts", "stop", "asr"])
        with patch("adapter.time.monotonic", return_value=100 + adapter.IDLE_SECONDS):
            models.expire()
        self.assertEqual(events[-1], "stop")
        self.assertIsNone(models.kind)


if __name__ == "__main__":
    unittest.main()
