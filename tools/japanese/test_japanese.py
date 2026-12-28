"""Offline pipeline checks using temporary, synthetic PCM fixtures only."""

import argparse
import json
import os
import shutil
import tempfile
import unittest
import wave
from pathlib import Path
from unittest.mock import Mock, patch

import dialogue
import voice
from local import local_path, write_json


class DialogueTests(unittest.TestCase):
    def test_local_mode(self):
        for flag in ("HF_HUB_OFFLINE", "HF_DATASETS_OFFLINE", "TRANSFORMERS_OFFLINE"):
            self.assertEqual(os.environ[flag], "1")
        for path in ("https://example.org/model", "//server/share", r"\\host\clip"):
            with self.assertRaises(ValueError):
                local_path(path)

    def test_bilingual_data_has_separate_splits(self):
        splits = dialogue.corpus(Path(__file__).with_name("seed.jsonl"))
        self.assertTrue(splits["train"] and splits["valid"])
        self.assertFalse(set(dict(splits["train"])) & set(dict(splits["valid"])))
        for samples in splits.values():
            for _, response in samples:
                self.assertEqual(list(response), ["japanese", "display"])

    def test_mask_context_and_learn_only_assistant_tokens(self):
        tokenizer = Mock(eos_token_id=8)
        tokenizer.apply_chat_template.return_value = [1, 2, 3]
        tokenizer.encode.return_value = [4, 5]
        ids, labels = dialogue.training_item(tokenizer, "問早", {"japanese": "おはよう", "display": "早安"})
        self.assertEqual(ids, [1, 2, 3, 4, 5, 8])
        self.assertEqual(labels, [-100, -100, -100, 4, 5, 8])

    def test_non_dialogue_fields_and_empty_lines_are_rejected(self):
        for bad in ({"display": "好"}, {"display": "好", "japanese": " "},
                    {"display": "好", "japanese": "うん", "tool": "run"},
                    {"display": "好", "japanese": "<|im_end|>"}):
            with self.assertRaises(ValueError):
                dialogue.pair(bad)


@unittest.skipUnless(shutil.which("ffmpeg"), "FFmpeg is required to prepare clips")
class VoiceTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name).resolve()
        self.manifest = self.folder / "clips.jsonl"
        self.output = self.folder / "prepared"
        self.rows = [
            {"file": "一.wav", "text": "おはよう。", "split": "train"},
            {"file": "二.wav", "text": "おやすみ。", "split": "valid"},
        ]
        for index, row in enumerate(self.rows):
            self.fixture(row["file"], 2000 + 500 * index)

    def fixture(self, name, amplitude):
        with wave.open(str(self.folder / name), "wb") as wav:
            wav.setparams((2, 2, 24000, 0, "NONE", ""))
            frame = amplitude.to_bytes(2, "little", signed=True) * 2
            opposite = (-amplitude).to_bytes(2, "little", signed=True) * 2
            wav.writeframes((frame * 30 + opposite * 30) * 800)

    def save_rows(self):
        lines = (json.dumps(row, ensure_ascii=False) for row in self.rows)
        self.manifest.write_text("\n".join(lines), encoding="utf-8")

    def test_separate_splits_segment_and_resample_without_touching_original(self):
        self.rows[0].update(start=0.5, end=1.5)
        self.save_rows()
        original = (self.folder / "一.wav").read_bytes()
        stats = voice.prepare(self.manifest, self.output)
        self.assertEqual(stats["train"], {"clips": 1, "seconds": 1.0})
        self.assertEqual(stats["valid"], {"clips": 1, "seconds": 2.0})
        self.assertEqual(original, (self.folder / "一.wav").read_bytes())
        item = json.loads((self.output / "train.jsonl").read_text("utf-8"))
        self.assertEqual(item["text"], "おはよう。")
        with wave.open(str(self.output / item["audio"])) as audio:
            self.assertEqual(audio.getparams()[:4], (1, 2, 16000, 16000))
        with self.assertRaises(ValueError):
            voice.prepare(self.manifest, self.output)

    def test_bad_or_remote_recordings_leave_no_partial_dataset(self):
        for change in ({"file": "../outside.wav"}, {"file": "https://example.org/test"}, {"begin": 1},
                       {"text": "  "}, {"start": 1, "end": 0}, {"start": 1, "end": 5},
                       {"split": "other"}, {"file": "一.wav"}, {"split": "train"}):
            with self.subTest(change=change):
                old = self.rows[1]
                self.rows[1] = {**old, **change}
                self.save_rows()
                with self.assertRaises(ValueError):
                    voice.prepare(self.manifest, self.output)
                self.assertFalse(self.output.exists())
                self.rows[1] = old

    def test_silence_and_duplicate_content_are_rejected(self):
        self.save_rows()
        for level in (0, 2000):
            self.fixture("二.wav", level)
            with self.assertRaises(ValueError):
                voice.prepare(self.manifest, self.output)
            self.assertFalse(self.output.exists())

    def test_training_handoff_with_stand_in_for_upstream_script(self):
        self.save_rows()
        trainer = self.folder / "scripts" / "train_voxcpm_finetune.py"
        trainer.parent.mkdir()
        trainer.touch()
        write_json(self.folder / "config.json", {"architecture": "voxcpm2"})
        for name in ("model.safetensors", "audiovae.safetensors"):
            (self.folder / name).touch()
        args = argparse.Namespace(manifest=self.manifest, output=self.output, base=self.folder,
                                  source=self.folder, steps=3)
        import subprocess
        run = subprocess.run

        def launch(cmd, **kwargs):
            if cmd[0] == "ffmpeg":
                return run(cmd, **kwargs)
            self.assertEqual(cmd[1], str(trainer))
            self.assertEqual(kwargs["env"]["HF_HUB_OFFLINE"], "1")
            config = json.loads(Path(cmd[-1]).read_text("utf-8"))
            self.assertNotEqual(config["train_manifest"], config["val_manifest"])
            self.assertTrue(config["lora"]["enable_dit"])
            self.assertEqual(config["num_iters"], args.steps)
            self.assertFalse(config["distribute"])
            # Returning successfully without a checkpoint must never count as training.

        with patch("voice.subprocess.run", side_effect=launch):
            with self.assertRaisesRegex(RuntimeError, "checkpoint"):
                voice.train(args)


if __name__ == "__main__":
    unittest.main()
