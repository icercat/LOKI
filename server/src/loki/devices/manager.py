import asyncio
from dataclasses import dataclass, field
from datetime import datetime, timezone
from typing import Any

from fastapi import WebSocket


@dataclass(slots=True)
class ConnectedDevice:
    device_id: str
    platform: str
    capabilities: dict[str, Any]
    websocket: WebSocket
    connected_at: datetime = field(default_factory=lambda: datetime.now(timezone.utc))


class DeviceManager:
    def __init__(self) -> None:
        self._devices: dict[str, ConnectedDevice] = {}
        self._lock = asyncio.Lock()

    async def register(self, device: ConnectedDevice) -> None:
        async with self._lock:
            previous = self._devices.get(device.device_id)
            self._devices[device.device_id] = device
        if previous and previous.websocket is not device.websocket:
            try:
                await previous.websocket.close(code=4001, reason="Device reconnected")
            except RuntimeError:
                pass

    async def unregister(self, device_id: str, websocket: WebSocket) -> None:
        async with self._lock:
            current = self._devices.get(device_id)
            if current and current.websocket is websocket:
                self._devices.pop(device_id, None)

    async def snapshot(self) -> list[dict[str, Any]]:
        async with self._lock:
            devices = list(self._devices.values())
        return [
            {
                "device_id": item.device_id,
                "platform": item.platform,
                "capabilities": item.capabilities,
                "connected_at": item.connected_at.isoformat(),
            }
            for item in devices
        ]
