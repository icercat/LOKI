from functools import lru_cache

from pydantic import Field
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    model_config = SettingsConfigDict(
        env_file=".env",
        env_file_encoding="utf-8-sig",
        extra="ignore",
    )

    environment: str = Field(default="development", validation_alias="LOKI_ENV")
    host: str = Field(default="0.0.0.0", validation_alias="LOKI_HOST")
    port: int = Field(default=8765, validation_alias="LOKI_PORT")

    ollama_base_url: str = Field(
        default="http://127.0.0.1:11434",
        validation_alias="OLLAMA_BASE_URL",
    )
    fast_model: str = Field(default="qwen3.5:9b", validation_alias="LOKI_FAST_MODEL")
    reasoning_model: str = Field(
        default="gpt-oss:20b",
        validation_alias="LOKI_REASONING_MODEL",
    )
    database_url: str = Field(validation_alias="LOKI_DATABASE_URL")
    device_token_secret: str = Field(validation_alias="LOKI_DEVICE_TOKEN_SECRET")

    fast_context_length: int = 32768
    ollama_timeout_seconds: float = 180.0


@lru_cache
def get_settings() -> Settings:
    return Settings()
