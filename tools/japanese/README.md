# Loki 4.0 本機日語台詞與聲線

兩次訓練各存一份 LoRA 權重。台詞模型學習如何表達已知意思，聲音模型學習如何念出指定的日文。兩者都需要對應的本機基礎模型。現階段只做離線預覽，桌面、Server 和 EMCA 都不載入這些權重。

| 項目 | 現況 | 還要驗證 |
| --- | --- | --- |
| [日語台詞](dialogue.py) | 用本機 Qwen3-VL 2B 的語言層試訓，能重載權重並輸出 `japanese`、`display` | 有漏譯、語法與立場錯誤，須先人工校對。模型不得決定是否已經執行操作 |
| [聲音](voice.py) | 已測試切片、轉檔、資料分組和訓練程式的呼叫參數 | 等指定的原始 clips、逐字稿及本機 VoxCPM2 訓練環境。尚未執行語音微調或試聽 |

## 資料放哪裡

以下 PowerShell 範例從 4.0 工作區根目錄執行。把私人資料與輸出放在兩個 Git 工作區之外。每輪選用新的輸出目錄以保留先前結果。命令不會自動下載模型、上傳音檔或連到 Loki Server。

```powershell
$lab = '..\Loki-4.0-local\japanese'
$textBase = '..\.build\vision-test\qwen3-vl-2b'
python -B -m unittest discover -s tools/japanese -v
```

單元測試用臨時合成波形，不讀取私人錄音。聲音測試需要 FFmpeg。日語台詞試訓使用 Python 3.13、PyTorch 2.9.0、Transformers 4.57.6、PEFT 0.18.1、Accelerate 1.13.0 及 safetensors 0.7.0。

## 台詞

[種子資料](seed.jsonl)是專為 Loki 撰寫的短句。每列的 `intent` 指定這句要傳達的意思，`japanese` 是自然日文，`display` 是對應的繁中。驗證資料與訓練資料分開。只有回覆部分計算損失，只更新語言層注意力的 Q 與 V 投影上的 LoRA 參數。參見 [Qwen3-VL 的載入介面](https://huggingface.co/Qwen/Qwen3-VL-2B-Instruct)和 [PEFT LoRA](https://huggingface.co/docs/peft/en/package_reference/lora)。

```powershell
python tools/japanese/dialogue.py --base $textBase train --output "$lab\dialogue-new" --epochs 3
python tools/japanese/dialogue.py --base $textBase preview --adapter "$lab\dialogue-new" '我沒收到檔案，不知道裡面的內容。'
```

2026-12-28 的第三輪試訓用了 60 組訓練、6 組驗證資料，固定種子 42，訓練 3 輪，共更新 1,605,632 個參數。驗證集每筆平均損失從 2.0414 降至 1.0006。這項指標也包含 JSON 格式，無法代表日語自然度或翻譯正確率。

重載後另試 8 種情境。「未收到檔案」保留了否定，但「建議選第一個，因為可以還原」被改寫成已經選過，且漏掉可還原的理由。後續先補對照語料和獨立測試集，逐句檢查人稱、動作是否已發生、否定、數字和玩笑的收尾。接入桌面前還要驗證 [speechCues](../../apps/desktop/src/lib/narration.ts) 的斷句與退回原文行為。

## 聲音

先保留原始錄音或影片，優先使用已獲准訓練、同一位說話者、背景乾淨的片段。若有音樂、其他人插話或爆音，先挑乾淨段落。逐字稿用錄音裡實際說的語言和字句，不能拿模型翻譯代替。日文樣本方便驗收日文語調與專有名詞。

把音檔和 UTF-8 的 `clips.jsonl` 放在 `$lab\clips`。下列兩行只示範欄位。每段可以直接用整個短檔，或指定以秒計的 `start` 和 `end`。同一錄音切出的段落放在同一組，另留錄音給驗證組。切片長度 0.5 至 30 秒是這個準備工具的設定。

```jsonl
{"file":"session-a.mp4","start":3.2,"end":6.8,"text":"今日は何をして遊ぼうか。","split":"train"}
{"file":"session-b.wav","text":"おかえり。待ってたよ。","split":"valid"}
```

```powershell
$clips = "$lab\clips\clips.jsonl"
python tools/japanese/voice.py prepare --manifest $clips --output "$lab\audio-check"
```

FFmpeg 只讀本機檔案，另外產生 16 kHz 單聲道 PCM16 WAV 與訓練、驗證清單。工具會檢查檔案、時間、靜音及相同 PCM，無法自動判斷逐字稿正確性或說話者身分。先人工抽聽。

### 收到 clips 後的訓練與試聽

使用獨立 Python 環境，備妥可信的 [VoxCPM 原始碼和訓練依賴](https://github.com/OpenBMB/VoxCPM/blob/main/pyproject.toml)、TensorBoard 和 [VoxCPM2 完整訓練權重](https://huggingface.co/openbmb/VoxCPM2)。專案內建的 GGUF 檔無法直接給這條訓練流程使用。參照[上游訓練設定](https://github.com/OpenBMB/VoxCPM/blob/main/conf/voxcpm_v2/voxcpm_finetune_lora.yaml)與[訓練程式](https://github.com/OpenBMB/VoxCPM/blob/main/scripts/train_voxcpm_finetune.py)。固定使用已核對的同一份上游程式和套件版本。

以下為環境就緒後的示例。先用一個更新步驟確認能產生和重載聲音權重。正式步數等聽過素材和驗證輸出再決定。訓練時會從原始資料重建清單，快取與日誌也留在這次訓練目錄。

```powershell
$voiceBase = "$lab\bases\VoxCPM2"
$source = "$lab\src\VoxCPM"
python tools/japanese/voice.py train --manifest $clips --source $source --base $voiceBase --output "$lab\voice-check" --steps 1
python tools/japanese/voice.py preview --base $voiceBase --adapter "$lab\voice-check\checkpoints\step_0000001" --japanese 'おかえり。今日はどうだった？' --output "$lab\check.wav"
```

試聽用另外撰寫的台詞，不給參考錄音。核對聲線一致性、日文音調、情緒、語尾、重試與延遲。驗收前不自動取代現有聲線。
