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
from local import local_path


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
            {"file": "一.wav", "kind": "singing", "split": "train"},
            {"file": "二.wav", "kind": "speech", "split": "valid"},
        ]
        for index, row in enumerate(self.rows):
            self.fixture(row["file"], 2000 + 500 * index)

    def fixture(self, name, amplitude, seconds=2):
        with wave.open(str(self.folder / name), "wb") as wav:
            wav.setparams((2, 2, 24000, 0, "NONE", ""))
            frame = amplitude.to_bytes(2, "little", signed=True) * 2
            opposite = (-amplitude).to_bytes(2, "little", signed=True) * 2
            wav.writeframes((frame * 30 + opposite * 30) * (400 * seconds))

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
        self.assertEqual(json.loads((self.output / "summary.json").read_text("utf-8")), stats)
        self.assertEqual([p.name for p in (self.output / "train").iterdir()], ["singing-00001.wav"])
        self.assertTrue((self.output / "valid/speech-00002.wav").is_file())
        with wave.open(str(self.output / "train/singing-00001.wav")) as audio:
            self.assertEqual(audio.getparams()[:4], (1, 2, 40000, 40000))
        with self.assertRaises(ValueError):
            voice.prepare(self.manifest, self.output)

    def test_bad_or_remote_recordings_leave_no_partial_dataset(self):
        for change in ({"file": "../outside.wav"}, {"file": "https://example.org/test"}, {"begin": 1},
                       {"kind": "unknown"}, {"start": 1, "end": 0}, {"start": 1, "end": 5},
                       {"split": "other"}, {"file": "一.wav"}, {"file": "一.wav", "split": "train", "start": 1, "end": 2}):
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

    def test_two_minute_solo_needs_no_transcript_or_artificial_split(self):
        self.fixture("solo.wav", 1200, seconds=120)
        report = voice.prepare(None, self.output, clip=self.folder / "solo.wav")
        self.assertEqual(report["train"], {"clips": 1, "seconds": 120.0})
        self.assertEqual(report["valid"]["clips"], 0)
        self.assertFalse(any((self.output / "valid").iterdir()))

    def engine(self):
        files = ["core.py", "models/predictors/rmvpe.pt", "models/embedders/contentvec/config.json",
                 "models/embedders/contentvec/pytorch_model.bin", "backend/lib/user_config.py",
                 voice.GENERATOR, voice.DISCRIMINATOR]
        source = self.folder / "applio"
        for file in files:
            path = source / file
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("APPLIO_LOGS_DIR", encoding="utf-8")
        return source

    def test_training_requires_local_weights_and_checks_for_export(self):
        args = argparse.Namespace(manifest=self.manifest, clip=None, output=self.output,
                                  source=self.engine(), epochs=3)
        self.save_rows()
        with patch("voice.applio") as engine:
            with self.assertRaisesRegex(RuntimeError, "No RVC inference"):
                voice.train(args)
            commands = [call.args[2:] for call in engine.call_args_list]
            self.assertEqual([cmd[0] for cmd in commands], ["preprocess", "extract", "train"])
            self.assertIn(str(self.output / "dataset/train"), commands[0])
            self.assertIn("rmvpe", commands[1])
            self.assertIn("--custom-pretrained", commands[2])
            self.assertIn(str(args.source / voice.GENERATOR), commands[2])
            self.assertIn("RVC", commands[2])
            self.assertTrue(all("40000" in cmd for cmd in commands))
            args.output = self.folder / "run2"
            (args.source / voice.GENERATOR).write_bytes(b"")
            with self.assertRaisesRegex(ValueError, "Missing local file"):
                voice.train(args)
            self.assertFalse(args.output.exists())
            self.assertEqual(engine.call_count, 3)

    def test_offline_run_has_its_own_logs_and_no_tts_service(self):
        source = self.engine()
        with patch("voice.subprocess.run") as run:
            voice.applio(source, self.output, "extract")
        self.assertEqual(run.call_args.args[0][1:], [str(source / "core.py"), "extract"])
        env = run.call_args.kwargs["env"]
        self.assertEqual(env["HF_HUB_OFFLINE"], "1")
        self.assertEqual(env["APPLIO_LOGS_DIR"], str(self.output / "logs"))

    def test_open_jtalk_generates_speech_before_local_conversion(self):
        source = self.engine()
        model = self.folder / "LokiJP_3e_20s.pth"
        base = self.folder / "local.htsvoice"
        for path in [model, base]:
            path.write_bytes(b"fixture")
        args = argparse.Namespace(source=source, output=self.folder / "result.wav",
                                  model=model, index=None, speech=None, japanese="おはよう。",
                                  dictionary=self.folder, htsvoice=base)

        def run(cmd, **kwargs):
            if cmd[0] == "open_jtalk":
                self.assertEqual(Path(cmd[-1]).read_text("utf-8"), args.japanese)
                shutil.copyfile(self.folder / "一.wav", cmd[cmd.index("-ow") + 1])
            else:
                self.assertEqual(cmd[2], "infer")
                self.assertNotIn(args.japanese, cmd)
                shutil.copyfile(cmd[cmd.index("--input-path") + 1], cmd[cmd.index("--output-path") + 1])

        with patch("voice.subprocess.run", side_effect=run) as process:
            voice.preview(args)
        self.assertEqual(process.call_count, 2)
        self.assertTrue(args.output.is_file())

    def test_preview_converts_a_spoken_wav_and_rejects_training_checkpoint(self):
        model = self.folder / "LokiJP.pth"
        model.write_bytes(b"fixture")
        speech = self.folder / "二.wav"
        args = argparse.Namespace(source=self.engine(), output=self.folder / "result.wav",
                                  model=model, index=None, speech=speech)

        def convert(source, root, *cmd):
            self.assertEqual(cmd[0], "infer")
            self.assertIn(str(speech), cmd)
            self.assertIn(str(model), cmd)
            shutil.copyfile(speech, cmd[cmd.index("--output-path") + 1])

        with patch("voice.applio", side_effect=convert):
            voice.preview(args)
        self.assertEqual(args.output.read_bytes(), speech.read_bytes())
        args.model = self.folder / "G_10.pth"
        args.output = self.folder / "other.wav"
        with self.assertRaisesRegex(ValueError, "training checkpoint"):
            voice.preview(args)


if __name__ == "__main__":
    unittest.main()
