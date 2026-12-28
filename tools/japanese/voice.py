"""Prepare local vocals, train Applio RVC and convert local Japanese speech."""

import argparse
import hashlib
import math
import os
import subprocess
import sys
import tempfile
import wave
from array import array
from pathlib import Path

from local import local_path, read_rows, words, write_json

RATE = 40_000
MAX_SECONDS = 600


def decode(clip, row):
    # Decode one extra second so an overlong recording is rejected, never truncated.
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
        raise ValueError(f"Expected 0.5–{MAX_SECONDS} seconds per recording or segment")
    if options and abs(seconds - (end - start)) > 0.05:
        raise ValueError("Segment runs past the end of the audio")
    samples = array("h", pcm)
    if sys.byteorder != "little":
        samples.byteswap()
    if max(map(abs, samples)) < 100:
        raise ValueError("Silent or nearly silent clip")
    return pcm


def prepare(manifest, output, *, clip=None):
    """Keep evaluation audio out of the WAV directory passed to Applio."""
    if output.exists():
        raise ValueError("Choose a new dataset directory")
    if (manifest is None) == (clip is None):
        raise ValueError("Choose a clip or a manifest")
    if clip is not None:
        rows = [{"file": clip.name, "split": "train", "kind": "singing"}]
        folder = clip.parent
    else:
        rows = read_rows(manifest)
        folder = manifest.parent

    output.parent.mkdir(parents=True, exist_ok=True)
    seen, source_splits, ranges = set(), {}, {}
    stats = {s: {"clips": 0, "seconds": 0.0} for s in ("train", "valid")}
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp) / "dataset"
        for split in stats:
            (stage / split).mkdir(parents=True)
        for i, row in enumerate(rows, 1):
            # Old manifests may include text. Do not copy lyrics or transcripts.
            if set(row) - {"file", "split", "kind", "text", "start", "end"}:
                raise ValueError(f"Row {i}: unexpected clip field")
            split = row["split"]
            kind = row.get("kind", "speech")
            if kind not in ("speech", "singing"):
                raise ValueError(f"Row {i}: expected speech or singing")
            name = words(row.get("file"))
            if Path(name).name != name or "/" in name or "\\" in name or ":" in name:
                raise ValueError(f"Row {i}: expected a local filename")
            recording = local_path(folder / name)
            if recording.parent != folder or not recording.is_file():
                raise ValueError(f"Row {i}: missing or nonlocal recording")
            if source_splits.setdefault(recording, split) != split:
                raise ValueError(f"Row {i}: a recording cannot span both splits")
            pcm = decode(recording, row)
            start, end = row.get("start", 0), row.get("end", math.inf)
            previous = ranges.setdefault(recording, [])
            if any(start < b and a < end for a, b in previous):
                raise ValueError(f"Row {i}: overlapping audio")
            previous.append((start, end))
            digest = hashlib.sha256(pcm).digest()
            if digest in seen:
                raise ValueError(f"Row {i}: duplicate audio")
            seen.add(digest)
            with wave.open(str(stage / split / f"{kind}-{i:05}.wav"), "wb") as wav:
                wav.setparams((1, 2, RATE, 0, "NONE", ""))
                wav.writeframes(pcm)
            stats[split]["clips"] += 1
            stats[split]["seconds"] += len(pcm) / (RATE * 2)
        if not stats["train"]["clips"]:
            raise ValueError("No training audio")
        write_json(stage / "summary.json", stats)
        stage.rename(output)
    return stats


# Applio standalone engine. Use one 40 kHz HiFi-GAN setup for the whole run.
NAME = "LokiJP"
FEATURES = ["--f0-method", "rmvpe", "--embedder-model", "contentvec"]
PRETRAINED = Path("models/pretraineds/rvc/hifi-gan")
GENERATOR = PRETRAINED / "f0G40k.pth"
DISCRIMINATOR = PRETRAINED / "f0D40k.pth"


def require_files(paths):
    for path in paths:
        if not path.is_file() or path.stat().st_size == 0:
            raise ValueError(f"Missing local file: {path}")


def check_engine(source, *, training):
    required = ["core.py", "models/predictors/rmvpe.pt",
                "models/embedders/contentvec/config.json",
                "models/embedders/contentvec/pytorch_model.bin"]
    if training:
        required.extend([GENERATOR, DISCRIMINATOR, "backend/lib/user_config.py"])
    require_files(source / name for name in required)
    if training and "APPLIO_LOGS_DIR" not in (source / "backend/lib/user_config.py").read_text("utf-8"):
        raise ValueError("Applio must support an isolated APPLIO_LOGS_DIR")


def applio(source, root, *command):
    env = dict(os.environ, APPLIO_ROOT=str(source), APPLIO_CODE_ROOT=str(source),
               APPLIO_LOGS_DIR=str(root / "logs"), APPLIO_CONFIG_FILE=str(root / "config.json"),
               GRADIO_ANALYTICS_ENABLED="False", PYTHONUTF8="1")
    subprocess.run([sys.executable, str(source / "core.py"), *command],
                   cwd=source, env=env, check=True)


def train(args):
    if not 1 <= args.epochs <= 10000 or args.output.exists():
        raise ValueError("Choose 1–10000 epochs and a new run directory")
    check_engine(args.source, training=True)
    dataset = args.output / "dataset"
    print(prepare(args.manifest, dataset, clip=args.clip), flush=True)
    logs = args.output / "logs"
    logs.mkdir()
    common = ["--model-name", NAME, "--sample-rate", str(RATE)]
    applio(args.source, args.output, "preprocess", *common, "--dataset-path", str(dataset / "train"),
           "--cut-preprocess", "Automatic", "--cpu-cores", "4")
    applio(args.source, args.output, "extract", *common, *FEATURES, "--cpu-cores", "4", "--gpu", "0")
    applio(args.source, args.output, "train", *common, "--architecture", "RVC",
           "--vocoder", "HiFi-GAN", "--gpu", "0", "--batch-size", "4",
           "--save-every-epoch", str(min(10, args.epochs)), "--total-epoch", str(args.epochs),
           "--custom-pretrained", "--g-pretrained-path", str(args.source / GENERATOR),
           "--d-pretrained-path", str(args.source / DISCRIMINATOR))
    # The standalone command builds its own retrieval index after training.
    exports = sorted((logs / NAME).glob(f"{NAME}_{args.epochs}e_*s.pth"))
    if not exports:
        raise RuntimeError("No RVC inference weights for the final epoch. Inspect the training logs.")
    require_files(exports)
    for path in exports:
        print(path)


def preview(args):
    if args.output.exists() or args.output.suffix.lower() != ".wav":
        raise ValueError("Choose a new WAV file")
    if args.model.suffix.lower() != ".pth" or args.model.name.startswith(("G_", "D_")):
        raise ValueError("Expected exported RVC weights, not a training checkpoint")
    check_engine(args.source, training=False)
    require_files([args.model] + ([args.index] if args.index else []))
    with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
        folder = Path(tmp)
        speech = args.speech
        if speech is None:
            if not args.dictionary or not args.dictionary.is_dir() or not args.htsvoice:
                raise ValueError("Open JTalk needs a local dictionary and .htsvoice")
            require_files([args.htsvoice])
            speech = folder / "speech.wav"
            script = folder / "line.txt"
            script.write_text(words(args.japanese), encoding="utf-8")
            subprocess.run(["open_jtalk", "-x", str(args.dictionary), "-m", str(args.htsvoice),
                            "-ow", str(speech), str(script)], check=True)
        require_files([speech])
        converted = folder / "converted.wav"
        applio(args.source, folder, "infer", *FEATURES, "--input-path", str(speech),
               "--output-path", str(converted), "--export-format", "WAV",
               "--pth-path", str(args.model), "--index-path", str(args.index or ""),
               "--index-rate", "0.3" if args.index else "0")
        require_files([converted])
        converted.rename(args.output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(required=True)
    prep = commands.add_parser("prepare")
    prep.set_defaults(run=lambda a: print(prepare(a.manifest, a.output, clip=a.clip)))
    fit = commands.add_parser("train")
    fit.set_defaults(run=train)
    fit.add_argument("--epochs", type=int, required=True)
    listen = commands.add_parser("preview")
    listen.set_defaults(run=preview)
    listen.add_argument("--model", type=local_path, required=True)
    listen.add_argument("--index", type=local_path)
    line = listen.add_mutually_exclusive_group(required=True)
    line.add_argument("--speech", type=local_path, help="Local dry speech WAV")
    line.add_argument("--japanese", help="Spoken Japanese for local Open JTalk")
    listen.add_argument("--dictionary", type=local_path)
    listen.add_argument("--htsvoice", type=local_path)
    for command in (prep, fit, listen):
        command.add_argument("--output", type=local_path, required=True)
    for command in (prep, fit):
        audio = command.add_mutually_exclusive_group(required=True)
        audio.add_argument("--manifest", type=local_path)
        audio.add_argument("--clip", type=local_path, help="One unaccompanied solo recording")
    for command in (fit, listen):
        command.add_argument("--source", type=local_path, required=True, help="Local Applio engine")
    options = cli.parse_args()
    options.run(options)
