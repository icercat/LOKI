from typing import Literal

import httpx
from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from loki.personality import load_system_prompt

router = APIRouter(prefix="/api/v1", tags=["chat"])


class HistoryMessage(BaseModel):
    role: Literal["user", "assistant"]
    content: str = Field(min_length=1, max_length=32000)


class ChatRequest(BaseModel):
    message: str = Field(min_length=1, max_length=32000)
    history: list[HistoryMessage] = Field(default_factory=list, max_length=40)


class ChatResponse(BaseModel):
    agent: str
    model: str
    response: str
    prompt_tokens: int | None = None
    response_tokens: int | None = None
    total_duration_ms: float | None = None


@router.post("/chat", response_model=ChatResponse)
async def chat(payload: ChatRequest, request: Request) -> ChatResponse:
    try:
        result = await request.app.state.ollama.chat(
            system_prompt=load_system_prompt(),
            user_message=payload.message,
            history=[message.model_dump() for message in payload.history],
        )
    except httpx.TimeoutException as error:
        raise HTTPException(status_code=504, detail="Ollama timed out") from error
    except httpx.HTTPError as error:
        raise HTTPException(status_code=502, detail="Ollama request failed") from error

    content = result.get("message", {}).get("content", "").strip()
    if not content:
        raise HTTPException(status_code=502, detail="Ollama returned an empty response")

    duration = result.get("total_duration")
    return ChatResponse(
        agent="Loki",
        model=result.get("model", request.app.state.settings.fast_model),
        response=content,
        prompt_tokens=result.get("prompt_eval_count"),
        response_tokens=result.get("eval_count"),
        total_duration_ms=(duration / 1_000_000) if duration is not None else None,
    )
