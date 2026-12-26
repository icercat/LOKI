"""Local SmolVLM2 evaluation. No microphone, desktop capture or network.

Run python tools/video_probe.py PATH_TO_MODEL on a CUDA machine.
Dependencies: torch, torchvision, transformers 4.57.6, num2words, numpy,
OpenCV and Pillow. Use the official HuggingFaceTB/SmolVLM2-256M-Video-Instruct
safetensors, revision 9cda5c165b28c68a52e9bb542d2b89f0f6963709.
"""
import argparse
import json
from pathlib import Path
from statistics import median
from time import perf_counter

import cv2
import numpy as np
from PIL import Image
import torch
from transformers import AutoModelForImageTextToText, AutoProcessor


def arena():
    image = np.full((450, 800, 3), (28, 79, 65), dtype=np.uint8)
    cv2.rectangle(image, (20, 20), (780, 430), (215, 225, 230), 5)
    cv2.line(image, (400, 20), (400, 430), (190, 215, 180), 3)
    return image


def trials():
    # 27 frames at 20 fps, including exactly 0, 650 and 1300 ms.
    for axis, directions in enumerate([("right", "left"), ("down", "up")]):
        for reverse, answer in enumerate(directions):
            frames = []
            for index in range(27):
                t = (26 - index if reverse else index) / 26
                image = arena()
                xy = [400, 225]
                xy[axis] = round(100 + t * (600 if axis == 0 else 250))
                cv2.circle(image, tuple(xy), 48, (252, 34, 42), -1)
                frames.append(image)
            yield answer, frames, "Which direction is the red ball moving? Answer with only one word: left, right, up or down."
    # A brief event deliberately between captures. Both strips are identical.
    for present in [False, True]:
        frames = []
        for index in range(27):
            image = arena()
            cv2.circle(image, (120 + index * 20, 275), 35, (255, 255, 255), -1)
            if present and 4 <= index <= 10:
                cv2.rectangle(image, (222, 55), (578, 202), (248, 15, 15), -1)
            frames.append(image)
        yield "yes" if present else "no", frames, "Did a red rectangle appear at any time? Answer only yes or no."


def inputs(processor, frames, mode, question):
    if mode in {"strip", "adaptive"}:
        middle = 13
        if mode == "adaptive":
            indices = np.linspace(0, 26, 7).round().astype(int)
            tiny = [cv2.resize(frames[i], (64, 36), interpolation=cv2.INTER_AREA).astype(int) for i in indices]
            def score(i):
                change = min(np.abs(tiny[i] - side).sum() for side in (tiny[0], tiny[-1]))
                return change, -abs(i - 3)
            middle = indices[max(range(1, 6), key=score)]
        sheet = np.vstack([frames[0], frames[middle], frames[-1]])
        jpeg = cv2.imencode(".jpg", sheet[:, :, ::-1], [cv2.IMWRITE_JPEG_QUALITY, 78])[1]
        img = Image.fromarray(cv2.imdecode(jpeg, cv2.IMREAD_COLOR)[:, :, ::-1])
        data = {"images": [img]}
        question = "Three frames from top to bottom, oldest to newest. " + question
        kind = "image"
    else:
        count = int(mode)
        indices = np.linspace(0, 26, count).round().astype(int)
        data = dict(videos=[[np.stack([frames[i] for i in indices])]],
                    do_sample_frames=False,
                    video_metadata=[dict(total_num_frames=27, fps=20, duration=1.35,
                                         frames_indices=indices.tolist())])
        kind = "video"
    chat = [{"role": "user", "content": [{"type": kind}, {"type": "text", "text": question}]}]
    prompt = processor.apply_chat_template(chat, tokenize=False, add_generation_prompt=True)
    assert "<" + kind + ">" in prompt
    return processor(text=[prompt], return_tensors="pt", **data)


def clip_sample(file, start):
    """Resample a user-selected clip only, with no screen capture or audio."""
    clip = cv2.VideoCapture(str(file.resolve(strict=True)))
    try:
        fps = clip.get(cv2.CAP_PROP_FPS)
        if not clip.isOpened() or not 0 < fps <= 1000 or start < 0:
            raise ValueError("Invalid video or start time")
        first = round(fps * start)
        clip.set(cv2.CAP_PROP_POS_FRAMES, first)
        frames = []
        for index in range(round(fps * 1.3) + 1):
            ok, frame = clip.read()
            if not ok:
                raise ValueError("Need 1.3 seconds of video starting at --start")
            while len(frames) < 27 and round(len(frames) * fps / 20) == index:
                scale = min(1.0, 800 / max(frame.shape[:2]))
                small = cv2.resize(frame, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
                frames.append(cv2.cvtColor(small, cv2.COLOR_BGR2RGB))
        return frames
    finally:
        clip.release()


def run(folder, remarks=False, clip=None, start_at=0, question=None, adaptive=False):
    tests = list(trials()) if clip is None else [
        ("unscored", clip_sample(clip, start_at), question or "Describe the main visible change in one sentence.")
    ]

    if not torch.cuda.is_available():
        raise RuntimeError("This benchmark measures CUDA memory and requires a local GPU.")
    start = perf_counter()
    processor = AutoProcessor.from_pretrained(folder, local_files_only=True)
    model = AutoModelForImageTextToText.from_pretrained(
        folder, local_files_only=True, dtype=torch.bfloat16, attn_implementation="sdpa"
    ).to("cuda").eval()
    torch.cuda.synchronize()
    print(torch.cuda.get_device_name(), "load_s", round(perf_counter() - start, 2), flush=True)
    modes = ["adaptive"] if adaptive else (["7"] if remarks else ["strip", "3", "7"])
    for mode in modes:
        elapsed = []
        results = []
        torch.cuda.reset_peak_memory_stats()
        for index, (expected, frames, question) in enumerate(tests):
            if remarks:
                question = "請用繁體中文當遊戲實況搭檔，根據這段畫面吐槽一句話。看不清楚就說「略過」。"
            for _ in range(2 if index == 0 else 1):
                start = perf_counter()
                batch = inputs(processor, frames, mode, question).to("cuda", torch.bfloat16)
                with torch.inference_mode():
                    result = model.generate(**batch, do_sample=False, max_new_tokens=48 if remarks or clip else 8)
                text = processor.decode(result[0, batch.input_ids.size(1):], skip_special_tokens=True).strip()
                ms = (perf_counter() - start) * 1000
                del result, batch
            results.append([expected, text])
            elapsed.append(round(ms, 1))
        hits = [expected == text.lower().strip(" .!?") for expected, text in results]
        print(json.dumps(dict(mode=mode, answers=results,
              hits=None if remarks or clip else sum(hits), median_ms=median(elapsed),
              peak_mib=round(torch.cuda.max_memory_allocated() / 2**20),
              samples_ms=elapsed), ensure_ascii=False), flush=True)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("model", type=Path)
    cli.add_argument("--remarks", action="store_true")
    cli.add_argument("--clip", type=Path, help="Optional local recording. Uses only RGB frames.")
    cli.add_argument("--start", type=float, default=0.0, help="Start time in seconds")
    cli.add_argument("--question", help="A specific question about --clip")
    cli.add_argument("--adaptive", action="store_true", help="Choose an intermediate frame by visual change")
    args = cli.parse_args()
    run(args.model, args.remarks, args.clip, args.start, args.question, args.adaptive)
