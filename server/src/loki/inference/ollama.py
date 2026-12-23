from typing import Any

import httpx

from loki.config import Settings


class OllamaGateway:
    def __init__(self, client: httpx.AsyncClient, settings: Settings) -> None:
        self.client = client
        self.settings = settings

    async def health(self) -> dict[str, Any]:
        response = await self.client.get("/api/tags")
        response.raise_for_status()
        payload = response.json()
        models = [item.get("name", "") for item in payload.get("models", [])]
        return {"available": True, "models": models}

    async def chat(
        self,
        *,
        system_prompt: str,
        user_message: str,
        history: list[dict[str, str]],
    ) -> dict[str, Any]:
        messages: list[dict[str, str]] = [
            {"role": "system", "content": system_prompt},
            *history,
            {"role": "user", "content": user_message},
        ]
        response = await self.client.post(
            "/api/chat",
            json={
                "model": self.settings.fast_model,
                "messages": messages,
                "think": False,
                "stream": False,
                "keep_alive": "10m",
                "options": {
                    "num_ctx": self.settings.fast_context_length,
                    "temperature": 0.6,
                },
            },
        )
        response.raise_for_status()
        return response.json()
