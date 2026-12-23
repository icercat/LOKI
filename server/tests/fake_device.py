import asyncio
import json
import sys
from pathlib import Path
from urllib.parse import quote
from uuid import uuid4

import websockets

SERVER_ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SERVER_ROOT / "src"))

from loki.config import get_settings
from loki.gateway.auth import create_device_token


DEVICE_ID = "frostey-pc-test"


def make_event(event_type: str, data: dict) -> dict:
    return {
        "type": event_type,
        "event_id": str(uuid4()),
        "request_id": str(uuid4()),
        "data": data,
    }


async def main() -> None:
    settings = get_settings()
    token = create_device_token(DEVICE_ID, settings.device_token_secret)
    uri = f"ws://127.0.0.1:{settings.port}/ws/device?token={quote(token)}"

    print(f"Connecting fake device: {DEVICE_ID}")
    async with websockets.connect(uri, open_timeout=10) as websocket:
        hello = make_event(
            "device.hello",
            {
                "device_id": DEVICE_ID,
                "platform": "windows-test",
                "capabilities": {
                    "stt": True,
                    "tts": True,
                    "screen.capture": False,
                },
            },
        )
        await websocket.send(json.dumps(hello))
        welcome = json.loads(await websocket.recv())
        print(json.dumps(welcome, ensure_ascii=False, indent=2))
        if welcome.get("type") != "device.welcome":
            raise RuntimeError("Expected device.welcome")

        ping = make_event("ping", {})
        await websocket.send(json.dumps(ping))
        pong = json.loads(await websocket.recv())
        print(json.dumps(pong, ensure_ascii=False, indent=2))
        if pong.get("type") != "pong":
            raise RuntimeError("Expected pong")

        speech = make_event(
            "speech.final",
            {"speaker": "frostey", "text": "Reply with exactly: Loki Edge v0.2 OK"},
        )
        await websocket.send(json.dumps(speech))
        reply = json.loads(await websocket.recv())
        print(json.dumps(reply, ensure_ascii=False, indent=2))
        if reply.get("type") != "speech.say":
            raise RuntimeError("Expected speech.say")

        print("Fake Edge test completed successfully.")


if __name__ == "__main__":
    asyncio.run(main())
