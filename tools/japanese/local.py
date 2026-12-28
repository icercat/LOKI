"""Local files only. Import before loading any model libraries."""

import json
import os
from pathlib import Path

os.environ.update(
    HF_HUB_OFFLINE="1",
    HF_DATASETS_OFFLINE="1",
    TRANSFORMERS_OFFLINE="1",
    HF_HUB_DISABLE_TELEMETRY="1",
    WANDB_MODE="disabled",
    TOKENIZERS_PARALLELISM="false",
)


def local_path(value):
    raw = str(value)
    if not raw.strip() or "://" in raw or raw.startswith(("//", "\\\\")):
        raise ValueError("Expected a local path")
    path = Path(value).expanduser().resolve()
    if str(path).startswith(("//", "\\\\")):
        raise ValueError("Network paths are not supported")
    return path


def read_rows(path):
    with local_path(path).open(encoding="utf-8-sig") as file:
        for number, line in enumerate(file, 1):
            if not line.strip():
                continue
            row = json.loads(line)
            if not isinstance(row, dict) or row.get("split") not in ("train", "valid"):
                raise ValueError(f"Row {number} needs a train or valid split")
            yield row


def words(value):
    if not isinstance(value, str) or not value.strip() or "<|" in value or "|>" in value:
        raise ValueError("Expected nonempty, plain text without model control tokens")
    return value.strip()


def write_json(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
