"""Private pipe worker. Only the parent chooses the model, directory and device."""

import base64
import io
import json
import os
import sys
import wave


def load(kind, device, path):
    import torch

    if device == "cpu":
        dtype = torch.float32
    else:
        if not torch.cuda.is_available():
            raise RuntimeError("CUDA unavailable, use --cpu to explicitly opt in to CPU")
        dtype = torch.bfloat16 if torch.cuda.is_bf16_supported() else torch.float16
    options = dict(device_map=device, dtype=dtype, local_files_only=True,
                   use_safetensors=True, trust_remote_code=False)
    if kind == "tts":
        from qwen_tts import Qwen3TTSModel

        return Qwen3TTSModel.from_pretrained(path, **options)
    from qwen_asr import Qwen3ASRModel

    return Qwen3ASRModel.from_pretrained(path, max_inference_batch_size=1,
                                         max_new_tokens=512, **options)


def synthesize(model, data):
    import numpy as np

    waves, rate = model.generate_custom_voice(text=data["text"], speaker=data["speaker"],
                                              language=data["language"], max_new_tokens=1024)
    samples = np.asarray(waves[0]).reshape(-1)
    if not 0 < samples.size <= 24000 * 100 or not np.isfinite(samples).all():
        raise ValueError("invalid audio output")
    output = io.BytesIO()
    with wave.open(output, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(rate)
        wav.writeframes((np.clip(samples, -1, 1) * 32767).astype("<i2").tobytes())
    return output.getvalue()


def transcribe(model, data):
    import numpy as np

    pcm = base64.b64decode(data["pcm"], validate=True)
    samples = np.frombuffer(pcm, dtype="<i2").astype(np.float32) / 32768.0
    results = model.transcribe(audio=(samples, 16000), language=data["language"])
    return json.dumps({"text": results[0].text}).encode("ascii")


def main(kind, device, path):
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1",
                      DO_NOT_TRACK="1", GRADIO_ANALYTICS_ENABLED="False")
    # Keep library startup messages (including native stdout) off the response pipe.
    with os.fdopen(os.dup(1), "wb") as replies:
        os.dup2(2, 1)
        model = load(kind, device, path)
        infer = synthesize if kind == "tts" else transcribe
        for line in sys.stdin.buffer:
            result = infer(model, json.loads(line))
            replies.write(base64.b64encode(result) + b"\n")
            replies.flush()


if __name__ == "__main__":
    main(*sys.argv[1:])
