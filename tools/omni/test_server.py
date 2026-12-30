import base64
from http.client import HTTPConnection
import io
import json
import threading
import time
import unittest
from unittest.mock import patch, Mock
import wave

from PIL import Image
from server import MODEL, PORT, Server, request_data, tool_response


def wav():
    out = io.BytesIO()
    with wave.open(out, "wb") as stream:
        stream.setparams((1, 2, 16000, 0, "NONE", "NONE"))
        stream.writeframes(b"\x00\x01" * 4000)
    return out.getvalue()


def sample():
    image = io.BytesIO()
    Image.new("RGB", (32, 32), "yellow").save(image, format="PNG")
    return {"model": MODEL, "messages": [{"role": "user", "content": "問題"}],
            "stream": True, "omni": {"turn_id": "A", "speak": True,
            "audio": base64.b64encode(wav()).decode(), "image": base64.b64encode(image.getvalue()).decode()}}


class Fake:
    def generate(self, messages, audio, images, speak, limit, on_text):
        assert len(audio) == 8000 and len(images) == 1
        assert [p["type"] for p in messages[-1]["content"]] == ["audio", "image", "text"]
        on_text("黃色")
        return "黃色", wav() if speak else None, 71, 2


class TestBridge(unittest.TestCase):
    def setUp(self):
        self.host = Server(("127.0.0.1", 0), Fake())
        self.thread = threading.Thread(target=self.host.serve_forever, kwargs={"poll_interval": 0.02})
        self.thread.start()

    def tearDown(self):
        self.host.shutdown()
        self.thread.join()
        self.host.server_close()

    def request(self, payload, path="chat/completions", extra=None):
        client = HTTPConnection(*self.host.server_address, timeout=3)
        try:
            client.request("POST", "/v1/" + path, json.dumps(payload), {
                "Host": f"127.0.0.1:{PORT}", "Content-Type": "application/json", **(extra or {})})
            reply = client.getresponse()
            return reply.status, reply.read()
        finally:
            client.close()

    def test_one_pass_stream_and_ephemeral_audio(self):
        status, events = self.request(sample())
        self.assertEqual(status, 200)
        self.assertIn("黃色", events.decode())
        self.assertIn(b"[DONE]", events)
        self.assertNotIn(b"UklGR", events)
        self.assertEqual(self.request({"turn_id": "A"}, "omni/audio"), (200, wav()))
        self.assertEqual(self.request({"turn_id": "B"}, "omni/audio")[0], 404)
        self.host.playback.items["A"] = (time.monotonic() - 1, wav())
        self.assertEqual(self.request({"turn_id": "A"}, "omni/audio")[0], 404)
        self.assertEqual(self.host.generations, 1)

    def test_idle_release_never_unloads_an_active_model(self):
        with patch.dict("sys.modules", {"torch": Mock()}):
            with self.host.busy:
                self.host.activity -= 601
                self.host.service_actions()
                self.assertIsNotNone(self.host.model)
            self.host.service_actions()
            self.assertIsNone(self.host.model)
            self.assertEqual(self.host.generations, 0)

    def test_respects_silent_mode_and_rejects_browser_requests(self):
        body = sample()
        body["omni"]["speak"] = False
        self.assertEqual(self.request(body, extra={"Origin": "https://example.invalid"})[0], 404)
        self.assertEqual(self.request(body)[0], 200)
        self.assertEqual(self.request({"turn_id": "A"}, "omni/audio")[0], 404)

    def test_no_remote_content_or_forged_model(self):
        for key, value in (("audio", "not audio"), ("image", "file:///tmp/a"), ("speak", "true")):
            body = sample()
            body["omni"][key] = value
            self.assertEqual(self.request(body)[0], 400)
        body = sample()
        body["messages"][0]["content"] = [{"type": "image_url", "image_url": {"url": "https://example.invalid/"}}]
        self.assertEqual(self.request(body)[0], 400)
        body = sample()
        body["model"] = "unknown"
        self.assertEqual(self.request(body)[0], 400)
        self.assertEqual(self.host.generations, 0)

    def test_tool_syntax_only_for_offered_text_calls(self):
        body = sample()
        body["tools"] = [{"function": {"name": "current_time"}}]
        command = '<tool_call>{"name":"current_time","arguments":{}}</tool_call>'
        self.assertIsNone(tool_response(command, request_data(body)[-1]))
        del body["omni"]
        self.assertEqual(tool_response(command, request_data(body)[-1])["function"]["name"], "current_time")
        self.assertIsNone(tool_response(command, {"other"}))
        self.assertIsNone(tool_response("explanation " + command, {"current_time"}))


if __name__ == "__main__":
    unittest.main()
