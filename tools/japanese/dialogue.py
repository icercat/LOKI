"""Train or preview Loki's Japanese-first dialogue adapter on a local Qwen3-VL base."""

import argparse
import hashlib
import json
import math
import random
from pathlib import Path

from local import local_path, read_rows, words, write_json

SYSTEM = (
    "你是日文台詞編劇。說話者是狐狸洛基，聽者是她的搭檔冰霜。"
    "輸入是洛基這一句要表達的意思。不要回答輸入的問題，不要添加新事實。"
    "先把指定意思寫成自然的日語口語台詞，再譯成自然的臺灣繁體中文。"
    "兩種語言的人稱、數字、否定、語氣與意思都必須與原意一致。"
    "只輸出這個格式的 JSON："
    '{"japanese":"日本語の台詞","display":"繁體中文台詞"}'
)


def pair(data):
    if not isinstance(data, dict) or set(data) != {"japanese", "display"}:
        raise ValueError("Expected a Japanese line and a display line")
    result = {key: words(data[key]) for key in ("japanese", "display")}
    if any("\n" in text or len(text) > 120 for text in result.values()):
        raise ValueError("Expected one short line in each language")
    return result


def corpus(path):
    splits = {"train": [], "valid": []}
    seen = set()
    for row in read_rows(path):
        split = row.pop("split")
        prompt = words(row.pop("intent", None))
        if prompt in seen:
            raise ValueError("Duplicate situation in dialogue data")
        seen.add(prompt)
        splits[split].append((prompt, pair(row)))
    if not all(splits.values()):
        raise ValueError("Both training and held-out situations are required")
    return splits


def prefix(tokenizer, prompt):
    messages = [{"role": "system", "content": SYSTEM}, {"role": "user", "content": words(prompt)}]
    return tokenizer.apply_chat_template(messages, add_generation_prompt=True, tokenize=True)


def training_item(tokenizer, prompt, target):
    source = prefix(tokenizer, prompt)
    reply = json.dumps(target, ensure_ascii=False, separators=(",", ":"))
    answer = tokenizer.encode(reply, add_special_tokens=False) + [tokenizer.eos_token_id]
    if len(source) + len(answer) > 512:
        raise ValueError("Training item exceeds the 512-token limit")
    return source + answer, [-100] * len(source) + answer


def load_base(path):
    import torch
    from transformers import AutoTokenizer, Qwen3VLForConditionalGeneration

    if not path.is_dir():
        raise ValueError("A local Qwen3-VL model directory is required")
    tokenizer = AutoTokenizer.from_pretrained(path, local_files_only=True, trust_remote_code=False)
    if not tokenizer.chat_template:
        tokenizer.chat_template = json.loads((path / "chat_template.json").read_text("utf-8"))["chat_template"]
    device = "cuda" if torch.cuda.is_available() else "cpu"
    dtype = torch.bfloat16 if device == "cuda" and torch.cuda.is_bf16_supported() else torch.float32
    model = Qwen3VLForConditionalGeneration.from_pretrained(
        path, local_files_only=True, use_safetensors=True, dtype=dtype, attn_implementation="sdpa"
    ).to(device)
    return tokenizer, model


def train(args):
    import torch
    from peft import LoraConfig, get_peft_model

    data = corpus(args.data)
    if args.epochs < 1 or args.output.exists():
        raise ValueError("Choose a positive epoch count and a new output directory")
    rng = random.Random(args.seed)
    torch.manual_seed(args.seed)
    tokenizer, base = load_base(args.base)
    model = get_peft_model(base, LoraConfig(
        task_type="CAUSAL_LM", r=8, lora_alpha=16, lora_dropout=0.05,
        target_modules=r"model\.language_model\.layers\.\d+\.self_attn\.[qv]_proj",
    ))
    params = [p for p in model.parameters() if p.requires_grad]
    model.print_trainable_parameters()
    optimizer = torch.optim.AdamW(params, lr=5e-5)
    examples = {key: [training_item(tokenizer, *item) for item in rows] for key, rows in data.items()}

    def loss(item):
        ids, labels = (torch.tensor([values], device=model.device) for values in item)
        return model(input_ids=ids, attention_mask=torch.ones_like(ids), labels=labels, use_cache=False).loss

    @torch.no_grad()
    def evaluate():
        model.eval()
        losses = [loss(item).item() for item in examples["valid"]]
        if not all(map(math.isfinite, losses)):
            raise ValueError("Non-finite validation loss")
        return sum(losses) / len(losses)

    report = {
        "seed": args.seed, "train": len(data["train"]), "valid": len(data["valid"]),
        "corpus_sha256": hashlib.sha256(args.data.read_bytes()).hexdigest(),
        "prompt_sha256": hashlib.sha256(SYSTEM.encode()).hexdigest(),
        "base_loss": evaluate(), "valid_loss": [],
    }
    args.output.mkdir(parents=True)
    print("base", report, flush=True)
    for epoch in range(1, args.epochs + 1):
        model.train()
        rng.shuffle(examples["train"])
        for item in examples["train"]:
            optimizer.zero_grad(set_to_none=True)
            loss(item).backward()
            torch.nn.utils.clip_grad_norm_(params, 1.0, error_if_nonfinite=True)
            optimizer.step()
        current = evaluate()
        if not report["valid_loss"] or current < min(report["valid_loss"]):
            model.save_pretrained(args.output, safe_serialization=True, save_embedding_layers=False)
            report["best_epoch"] = epoch
        report["valid_loss"].append(current)
        write_json(args.output / "evaluation.json", report)
        print(f"epoch {epoch}: valid loss {current:.4f}", flush=True)


def preview(args):
    import torch
    from peft import PeftModel

    if not (args.adapter / "adapter_model.safetensors").is_file():
        raise ValueError("Missing local dialogue adapter")
    report = json.loads((args.adapter / "evaluation.json").read_text("utf-8"))
    if report.get("prompt_sha256") != hashlib.sha256(SYSTEM.encode()).hexdigest():
        raise ValueError("This adapter was trained with a different prompt")
    tokenizer, base = load_base(args.base)
    model = PeftModel.from_pretrained(base, args.adapter, local_files_only=True).eval()
    for prompt in args.intent:
        tokens = prefix(tokenizer, prompt)
        if len(tokens) > 512:
            raise ValueError("Situation exceeds the 512-token limit")
        ids = torch.tensor([tokens], device=model.device)
        with torch.inference_mode():
            out = model.generate(
                input_ids=ids, attention_mask=torch.ones_like(ids), max_new_tokens=128,
                do_sample=False, temperature=None, top_p=None, top_k=None,
                pad_token_id=tokenizer.eos_token_id,
            )
        raw = tokenizer.decode(out[0, len(tokens):], skip_special_tokens=True)
        print(json.dumps(pair(json.loads(raw)), ensure_ascii=False), flush=True)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--base", type=local_path, required=True)
    commands = cli.add_subparsers(required=True)
    fit = commands.add_parser("train")
    fit.set_defaults(run=train)
    fit.add_argument("--data", type=local_path, default=Path(__file__).with_name("seed.jsonl"))
    fit.add_argument("--output", type=local_path, required=True)
    fit.add_argument("--epochs", type=int, default=3)
    fit.add_argument("--seed", type=int, default=42)
    test = commands.add_parser("preview")
    test.set_defaults(run=preview)
    test.add_argument("--adapter", type=local_path, required=True)
    test.add_argument("intent", nargs="+", help="Approved meaning to express, not a chat request")
    options = cli.parse_args()
    options.run(options)
