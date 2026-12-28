# Loki 4.0 本機日語台詞與聲線

台詞模型用 LoRA 學習表達方式。聲線改用 Applio 的 RVC 模型學習音色。先由本機日語朗讀器或真人念出台詞，再由 RVC 轉換音色。現階段只做離線預覽，桌面、Server 和 EMCA 都不載入這些權重。

| 項目 | 現況 | 還要驗證 |
| --- | --- | --- |
| [日語台詞](dialogue.py) | 用本機 Qwen3-VL 2B 的語言層試訓，能重載權重並輸出 `japanese`、`display` | 有漏譯、語法與立場錯誤，須先人工校對。模型不得決定是否已經執行操作 |
| [聲音](voice.py) | 用合成波形測過長檔、切片與分組，外部程式用替身測過呼叫參數 | 等指定的原始 clips、本機 Applio 環境與權重。尚未用真人聲線訓練或試聽 |

## 資料放哪裡

以下 PowerShell 範例從 4.0 工作區根目錄執行。把私人資料與輸出放在兩個 Git 工作區之外。每輪選用新的輸出目錄以保留先前結果。先備妥本機資源，訓練時使用離線環境。Loki 工具不呼叫雲端 TTS，也不把錄音傳給 Server。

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

**第一輪可以只給一個兩分鐘的單人清唱檔。** 保留原始錄音，無需歌詞或逐字稿。優先挑音域接近日常說話、咬字清楚、無伴奏、無回音、無疊唱的段落。保留自然換氣和子音，避免為了湊時數重複片段。若有同一人的說話錄音，先留幾句比較音色，再測加入更多口白的版本。參考 [Applio 資料指引](https://docs.applio.org/guides/how-create-datasets/)。

[RVC 官方 FAQ 第 10 題](https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI/wiki/FAQ-%28Frequently-Asked-Questions%29)提到一至兩分鐘的成功案例較難重現，音色鮮明且錄音品質高時可用五至十分鐘，一般建議十至五十分鐘。以下為素材估算，實際可用時長要扣掉長空白、雜音與重複片段。

| 淨時長 | 以每段 6 秒估算 | 本專案用途 |
| --- | ---: | --- |
| 2 分鐘 | 20 段 | 先聽音色是否接近，檢查咬字、拖音和顫音 |
| 5～10 分鐘 | 50～100 段 | 比較增加同一人自然講話後的音色與清晰度 |
| 10～20 分鐘 | 100～200 段 | 測日常對話、問句、輕笑、安慰與較快語速 |

只使用有權訓練、轉換的素材。此實驗維持單一目標聲線。CeVIO AI 對合成音用於語音合成及聲質轉換訓練設有限制，購買可不（KAFU）不代表已取得這些用途的授權。參見 [CeVIO AI 許諾修訂](https://cevio.jp/archives/17383/)與[音楽的同位体使用規約](https://musical-isotope.kamitsubaki.jp/terms/)。

### 準備錄音

```powershell
$solo = "$lab\clips\solo.wav"
python tools/japanese/voice.py prepare --clip $solo --output "$lab\audio-check"
```

`--clip` 用於單一清唱長檔，沒有獨立驗證錄音。轉檔會建立 40 kHz 單聲道 PCM16 WAV，原檔不變。每筆輸入支援 0.5～600 秒。較長檔案可用時間範圍指定片段。摘要中的時長是轉檔後的長度，包含空白。Applio 訓練前會再自動切段。

有多個檔案時，把 UTF-8 的 `clips.jsonl` 和音檔放在同一目錄，將 `--clip $solo` 換成 `--manifest "$lab\clips\clips.jsonl"`。以下為範例。

```jsonl
{"file":"solo.wav","kind":"singing","split":"train"}
{"file":"talk-a.mp4","start":3.2,"end":9.8,"kind":"speech","split":"train"}
{"file":"talk-b.wav","kind":"speech","split":"valid"}
```

只有 `train` 目錄會交給 Applio。工具拒絕同一檔案跨組、同檔時間重疊、完全相同的 PCM、靜音與網路網址。仍需人工確認說話者、聲音效果和素材權限。

### 本機 RVC 訓練與試聽

使用 [Applio 獨立版 CLI](https://docs.applio.org/reference/cli/) 的 Python 環境，原始碼目錄須支援 `APPLIO_LOGS_DIR` 與 `backend/lib/user_config.py`。預先備妥版本相符的本機檔案。缺少下列必要資源時工具會在訓練前停止。

- `models/predictors/rmvpe.pt`
- `models/embedders/contentvec/config.json` 和 `pytorch_model.bin`
- `models/pretraineds/rvc/hifi-gan/f0G40k.pth` 和 `f0D40k.pth`

以下為環境與樣本就緒後的操作範例。20 輪只是第一次比對用的設定。輸出目錄每次須不同，原始錄音不會被覆寫。

```powershell
$engine = "$lab\src\Applio"
$run = "$lab\voice-rvc-01"
python tools/japanese/voice.py train --source $engine --clip $solo --epochs 20 --output $run
$model = Get-ChildItem -Path "$run\logs\LokiJP\LokiJP_20e_*s.pth" | Select-Object -First 1
python tools/japanese/voice.py preview --source $engine --model $model.FullName --speech "$lab\guide.wav" --output "$lab\listen.wav"
```

`guide.wav` 是獲准用於轉換的乾淨日語口白。試聽只用自己訓練的推論權重，若有對應的檢索索引，可另傳 `--index`。也可將 `--speech` 和其路徑換成下列參數，透過本機 [Open JTalk](https://manpages.debian.org/trixie/open-jtalk/open_jtalk.1.en.html) 與可用於此用途的聲線、UTF-8 字典產生口白。

```powershell
--japanese 'おかえり。今日はどうだった？' --dictionary "$lab\dict" --htsvoice "$lab\guide.htsvoice"
```

比較同一段口白轉換前後的人聲和發音，確認數字、子音、停頓沒有遺失，並與留出的本人說話聲比較。訓練素材若只有歌聲，日常對話的自然度仍需單獨驗收。
