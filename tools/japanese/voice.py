"""Prepare private clips, train a VoxCPM2 adapter or audition a trained checkpoint."""

import argparse
import hashlib
import json
import math
import os
import subprocess
import sys
import tempfile
import wave
from array import array
from pathlib import Path

from local import local_path, read_rows, words, write_json

RATE = 16_000
MAX_SECONDS = 30


def decode(clip, row):
    # Limit output, but reject long recordings instead of silently truncating a transcript.
    options = []
    if "start" in row or "end" in row:
        start, end = row.get("start"), row.get("end")
        if not all(type(n) in (int, float) and math.isfinite(n) for n in (start, end)):
            raise ValueError("Segment boundaries must both be finite seconds")
        if not (0 <= start < end and end - start <= MAX_SECONDS):
            raise ValueError("Invalid clip boundaries")
        options = ["-ss", str(start), "-t", str(end - start)]
    result = subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-xerror", "-protocol_whitelist", "file",
        "-i", str(clip), "-map", "0:a:0", "-vn", *(options or ["-t", str(MAX_SECONDS + 1)]),
        "-ac", "1", "-ar", str(RATE), "-f", "s16le", "pipe:1",
    ], stdout=subprocess.PIPE, check=True, timeout=90)
    pcm = result.stdout
    seconds = len(pcm) / (RATE * 2)
    if not 0.5 <= seconds <= MAX_SECONDS:
        raise ValueError(f"Expected 0.5–{MAX_SECONDS} seconds per line")
    if options and abs(seconds - (end - start)) > 0.05:
        raise ValueError("Segment runs past the end of the audio")
    samples = array("h", pcm)
    if sys.byteorder != "little":
        samples.byteswap()
    if max(map(abs, samples)) < 100:
        raise ValueError("Silent or nearly silent clip")
    return pcm


def prepare(manifest, output):
    if output.exists():
        raise ValueError("Choose a new dataset directory")
    output.parent.mkdir(parents=True, exist_ok=True)
    seen, source_splits = set(), {}
    splits = {"train": [], "valid": []}
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp) / "dataset"
        stage.mkdir()
        for i, row in enumerate(read_rows(manifest), 1):
            if set(row) - {"file", "split", "text", "start", "end"}:
                raise ValueError(f"Row {i}: unexpected clip field")
            split = row["split"]
            text = words(row.get("text"))
            name = words(row.get("file"))
            if Path(name).name != name or "/" in name or "\\" in name or ":" in name:
                raise ValueError(f"Row {i}: expected a file beside the manifest")
            clip = local_path(manifest.parent / name)
            if clip.parent != manifest.parent or not clip.is_file():
                raise ValueError(f"Row {i}: missing or nonlocal recording")
            if source_splits.setdefault(clip, split) != split:
                raise ValueError(f"Row {i}: a recording cannot span both splits")
            pcm = decode(clip, row)
            digest = hashlib.sha256(pcm).digest()
            if digest in seen:
                raise ValueError(f"Row {i}: duplicate audio")
            seen.add(digest)
            filename = f"line-{i:05}.wav"
            with wave.open(str(stage / filename), "wb") as wav:
                wav.setparams((1, 2, RATE, 0, "NONE", ""))
                wav.writeframes(pcm)
            splits[split].append({"audio": filename, "text": text, "duration": len(pcm) / (RATE * 2)})
        if not all(splits.values()):
            raise ValueError("Keep separate recordings for training and validation")
        for split, rows in splits.items():
            with (stage / f"{split}.jsonl").open("w", encoding="utf-8") as file:
                for row in rows:
                    print(json.dumps(row, ensure_ascii=False), file=file)
        stage.rename(output)
    return {s: {"clips": len(rows), "seconds": sum(r["duration"] for r in rows)}
            for s, rows in splits.items()}


def check_base(base):
    config = json.loads((base / "config.json").read_text("utf-8"))
    if config.get("architecture") != "voxcpm2":
        raise ValueError("Expected a local VoxCPM2 training model")
    for stem, fallback in (("model", "pytorch_model.bin"), ("audiovae", "audiovae.pth")):
        if not (base / f"{stem}.safetensors").is_file() and not (base / fallback).is_file():
            raise ValueError(f"Missing {stem} weights")


def train(args):
    check_base(args.base)
    trainer = args.source / "scripts" / "train_voxcpm_finetune.py"
    if not trainer.is_file() or args.steps < 1 or args.output.exists():
        raise ValueError("Need a VoxCPM source tree, positive step count and a new run directory")
    dataset = args.output / "dataset"
    stats = prepare(args.manifest, dataset)
    write_json(args.output / "summary.json", stats)
    config = {
        "pretrained_path": str(args.base),
        "train_manifest": str(dataset / "train.jsonl"),
        "val_manifest": str(dataset / "valid.jsonl"),
        "save_path": str(args.output / "checkpoints"),
        "tensorboard": str(args.output / "logs"),
        "sample_rate": RATE, "out_sample_rate": 48_000,
        "batch_size": 1, "grad_accum_steps": 4, "num_workers": 0,
        "preprocessing_num_workers": 1, "learning_rate": 1e-4,
        "num_iters": args.steps, "max_steps": args.steps, "warmup_steps": args.steps // 10,
        "valid_interval": min(50, args.steps), "save_interval": min(50, args.steps),
        "max_grad_norm": 1.0, "distribute": False,
        "lora": {"enable_lm": True, "enable_dit": True, "enable_proj": False,
                 "r": 8, "alpha": 8, "dropout": 0.0},
    }
    # The official trainer uses yaml.safe_load, which also accepts JSON.
    path = args.output / "training.yaml"
    write_json(path, config)
    env = dict(os.environ, HF_HOME=str(args.output / "cache"),
               HF_DATASETS_CACHE=str(args.output / "cache" / "datasets"), PYTHONUTF8="1")
    subprocess.run([sys.executable, str(trainer), "--config_path", str(path)],
                   cwd=args.output, env=env, check=True)
    checkpoint = args.output / "checkpoints" / f"step_{args.steps:07}"
    if not all((checkpoint / name).is_file() and (checkpoint / name).stat().st_size
               for name in ("lora_weights.safetensors", "lora_config.json")):
        raise RuntimeError("Trainer did not produce the expected voice checkpoint")
    print(checkpoint)


def preview(args):
    check_base(args.base)
    if args.output.exists() or args.output.suffix.lower() != ".wav":
        raise ValueError("Choose a new WAV file")
    weights = args.adapter / "lora_weights.safetensors"
    if not weights.is_file():
        raise ValueError("Expected a trained voice checkpoint")
    config = json.loads((args.adapter / "lora_config.json").read_text("utf-8"))
    import soundfile
    from voxcpm import VoxCPM
    from voxcpm.model.voxcpm2 import LoRAConfig

    speaker = VoxCPM.from_pretrained(
        str(args.base), local_files_only=True, load_denoiser=False, optimize=False,
        lora_config=LoRAConfig(**config["lora_config"]),
    )
    loaded, skipped = speaker.tts_model.load_lora_weights(str(weights))
    if not loaded or skipped:
        raise ValueError("Voice adapter does not match this model")
    audio = speaker.generate(text=words(args.japanese), normalize=False, denoise=False)
    soundfile.write(str(args.output), audio, speaker.tts_model.sample_rate, subtype="PCM_16")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(required=True)
    prep = commands.add_parser("prepare")
    prep.set_defaults(run=lambda args: print(prepare(args.manifest, args.output)))
    fit = commands.add_parser("train")
    fit.set_defaults(run=train)
    fit.add_argument("--source", type=local_path, required=True)
    fit.add_argument("--steps", type=int, required=True)
    listen = commands.add_parser("preview")
    listen.set_defaults(run=preview)
    listen.add_argument("--adapter", type=local_path, required=True)
    listen.add_argument("--japanese", required=True)
    for command in (prep, fit, listen):
        command.add_argument("--output", type=local_path, required=True)
    for command in (prep, fit):
        command.add_argument("--manifest", type=local_path, required=True)
    for command in (fit, listen):
        command.add_argument("--base", type=local_path, required=True)
    options = cli.parse_args()
    options.run(options)
