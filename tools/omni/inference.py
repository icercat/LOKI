"""One persistent, offline Qwen2.5-Omni model for audio, vision and replies."""
import hashlib
import io
import os
from pathlib import Path
import wave

os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1",
                  TOKENIZERS_PARALLELISM="false", DO_NOT_TRACK="1")

MODEL = "Qwen/Qwen2.5-Omni-3B"
SYSTEM = ("You are Qwen, a virtual human developed by the Qwen Team, Alibaba Group, "
          "capable of perceiving auditory and visual inputs, as well as generating text and speech.")
VOICE_HASH = "6a05609b28f5d42b7b748f0f07592545c8f1f6885b9ae8fff64baf56e86b2a18"
RATE = 24000


def wav_bytes(samples):
    import numpy as np
    pcm = samples.detach().float().cpu().numpy().reshape(-1)
    if not 0 < pcm.size <= RATE * 42 or not np.isfinite(pcm).all() or np.max(np.abs(pcm)) < 0.0001:
        raise RuntimeError("invalid generated audio")
    out = io.BytesIO()
    with wave.open(out, "wb") as stream:
        stream.setparams((1, 2, RATE, 0, "NONE", "NONE"))
        stream.writeframes((np.clip(pcm, -1, 1) * 32767).astype("<i2").tobytes())
    return out.getvalue()


class Omni:
    def __init__(self, path=None):
        import torch
        from transformers import Qwen2_5OmniForConditionalGeneration, Qwen2_5OmniProcessor
        if not torch.cuda.is_available():
            raise RuntimeError("CUDA is required for this preview")
        path = Path(path or Path(os.environ["LOCALAPPDATA"]) / "LOKI-Omni" / "models" / "3B")
        if hashlib.sha256((path / "spk_dict.pt").read_bytes()).hexdigest() != VOICE_HASH:
            raise RuntimeError("unexpected voice dictionary")
        self.dtype = torch.bfloat16 if torch.cuda.is_bf16_supported() else torch.float16
        self.processor = Qwen2_5OmniProcessor.from_pretrained(
            str(path), local_files_only=True, trust_remote_code=False, use_fast=False)
        self.processor.image_processor.max_pixels = 768 * 28 * 28
        self.model = Qwen2_5OmniForConditionalGeneration.from_pretrained(
            str(path), local_files_only=True, trust_remote_code=False, use_safetensors=True,
            dtype=self.dtype, device_map={"": "cuda:0"}, attn_implementation="sdpa").eval()
        # Avoid padding every short utterance to five minutes of silence.
        self.processor.feature_extractor.n_samples = 16000 * 60
        self.calls = 0

    def generate(self, messages, audio=None, images=None, speak=False, limit=512, read=None, on_text=None):
        import numpy as np
        import torch
        processor = self.processor
        prompt = processor.apply_chat_template(
            [{"role": "system", "content": [{"type": "text", "text": SYSTEM}]}, *messages],
            add_generation_prompt=True, tokenize=False)
        samples = None if audio is None else [np.frombuffer(audio, dtype="<i2").astype(np.float32)/32768]
        inputs = processor(text=[prompt], audio=samples, images=images or None, padding=True,
                           return_tensors="pt", use_audio_in_video=False).to("cuda:0", self.dtype)
        n = inputs.input_ids.shape[-1]
        if n > 16384:
            raise ValueError("input exceeds the Omni preview budget")
        options = {}
        if on_text is not None:
            # Transformers finishes the thinker before entering the talker.
            # Display the text immediately while this same generate() produces audio.
            options["thinker_streamer"] = TextReady(processor.tokenizer, on_text)
        if read is not None:
            # Manual read-back is constrained to the user's already visible text.
            tokens = processor.tokenizer.encode(read, add_special_tokens=False)
            if not 0 < len(tokens) <= 512:
                raise ValueError("invalid read-back size")
            eos = processor.tokenizer.eos_token_id
            tokens.append(eos)
            limit = len(tokens)
            options["thinker_prefix_allowed_tokens_fn"] = lambda _, ids: [tokens[min(len(ids) - n, limit - 1)]]
        self.calls += 1
        with torch.inference_mode():
            result = self.model.generate(**inputs, speaker="Chelsie", return_audio=speak,
                thinker_do_sample=False, thinker_max_new_tokens=limit, talker_max_new_tokens=900,
                use_audio_in_video=False, **options)
        ids, sound = result if speak else (result, None)
        reply = ids[0, n:]
        text = processor.tokenizer.decode(reply, skip_special_tokens=True).strip()
        if not text:
            raise RuntimeError("no text from Omni")
        return text, wav_bytes(sound) if sound is not None else None, n, len(reply)


class TextReady:
    def __init__(self, tokenizer, notify):
        self.tokenizer, self.notify = tokenizer, notify
        self.prompt = True
        self.tokens = []

    def put(self, value):
        if self.prompt:
            self.prompt = False
        else:
            self.tokens.extend(value.reshape(-1).tolist())

    def end(self):
        text = self.tokenizer.decode(self.tokens, skip_special_tokens=True).strip()
        if text:
            self.notify(text)
