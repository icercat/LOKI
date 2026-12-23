from datetime import datetime, timedelta, timezone
from typing import Any

import jwt


JWT_ALGORITHM = "HS256"
JWT_ISSUER = "loki-server"
JWT_AUDIENCE = "loki-edge"


def create_device_token(device_id: str, secret: str, days: int = 365) -> str:
    now = datetime.now(timezone.utc)
    payload: dict[str, Any] = {
        "sub": device_id,
        "iss": JWT_ISSUER,
        "aud": JWT_AUDIENCE,
        "iat": now,
        "exp": now + timedelta(days=days),
        "type": "device",
    }
    return jwt.encode(payload, secret, algorithm=JWT_ALGORITHM)


def verify_device_token(token: str, secret: str) -> str:
    payload = jwt.decode(
        token,
        secret,
        algorithms=[JWT_ALGORITHM],
        issuer=JWT_ISSUER,
        audience=JWT_AUDIENCE,
        options={"require": ["sub", "iss", "aud", "exp", "type"]},
    )
    if payload.get("type") != "device":
        raise jwt.InvalidTokenError("Incorrect token type")
    device_id = str(payload["sub"]).strip()
    if not device_id:
        raise jwt.InvalidTokenError("Missing device id")
    return device_id
