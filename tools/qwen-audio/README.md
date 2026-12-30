# LOKI 0.3.24-qwen.1 選用語音轉接器

只在執行 LOKI 桌面版內建 Server 的 Windows 主機安裝。遊戲或 OBS 電腦照常連到 LOKI，語音請求由主機送到固定的 `127.0.0.1:18093`。不要開放防火牆、轉發連接埠或設反向代理。本機 API 無密碼，同一台主機的其他程式也能呼叫，只適合可信任的電腦。

## 安裝版快速設定

在主機裝好 Ollama 和 Python 3.11 x64（含 Windows Python Launcher）後開啟 PowerShell，進入安裝目錄下的 `QwenHost`。以下以預設位置為例。只有 `Install` 會下載模型和相依套件，請預留足夠磁碟空間。已經有執行中的 Ollama 時可沿用。

```powershell
Set-Location -LiteralPath "$env:LOCALAPPDATA\Loki Qwen\QwenHost"
.\QwenHost.ps1 Check
.\QwenHost.ps1 Install
.\QwenHost.ps1 Start
```

要讓語音使用 CPU，請在 Install 和 Start 後都加 `-Cpu`。設定完成後只須執行 Start。啟動後請保留該視窗。這份腳本不會改變系統啟動項目、Windows 防火牆或穩定版模型設定。

## 原始碼手動安裝

準備 Windows x64、Python 3.11 x64 和足夠的磁碟空間。從專案根目錄開啟 PowerShell。下列命令只將套件和模型放在目前帳號的專用目錄，首次安裝需要網路。[Qwen TTS 0.1.1](https://github.com/QwenLM/Qwen3-TTS/blob/main/pyproject.toml) 需要 Transformers 4.57.3，[Qwen ASR 0.0.6](https://github.com/QwenLM/Qwen3-ASR/blob/main/pyproject.toml) 需要 4.57.6，所以各用一個虛擬環境。

以下採用 [PyTorch 2.8.0 的 CUDA 12.8 套件](https://pytorch.org/get-started/previous-versions/)，需要相容的 NVIDIA 顯示卡與驅動程式。只用 CPU 時先把第一行的 `cu128` 改為 `cpu`。

```powershell
$wheel = 'https://download.pytorch.org/whl/cu128'
$audio = Join-Path $env:LOCALAPPDATA 'LOKI-Qwen-Audio'
$env:HF_HUB_DISABLE_TELEMETRY = '1'
$env:DO_NOT_TRACK = '1'
foreach ($kind in 'tts','asr') {
    $venv = Join-Path $audio $kind
    py -3.11 -m venv $venv
    if ($LASTEXITCODE) { throw "無法建立 $kind 環境" }
    $python = Join-Path $venv 'Scripts\python.exe'
    & $python -m pip install --index-url $wheel torch==2.8.0 torchaudio==2.8.0 torchvision==0.23.0
    if ($LASTEXITCODE) { throw 'PyTorch 安裝失敗' }
    & $python -m pip install -r ".\tools\qwen-audio\requirements-$kind.txt"
    if ($LASTEXITCODE) { throw "$kind 安裝失敗" }
    & $python -m pip check
    if ($LASTEXITCODE) { throw "$kind 相依套件有衝突" }
}
```

在同一個 PowerShell 視窗下載指定版本的官方模型，包含 TTS 的 `speech_tokenizer`。只下載權重、設定與詞表，請保留目錄結構。

```powershell
$hf = Join-Path $audio 'tts\Scripts\hf.exe'
& $hf download Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice --revision 85e237c12c027371202489a0ec509ded67b5e4b5 --local-dir "$audio\models\tts" --include '*.json' '*.txt' '*.safetensors'
if ($LASTEXITCODE) { throw 'TTS 下載失敗' }
& $hf download Qwen/Qwen3-ASR-0.6B --revision 5eb144179a02acc5e5ba31e748d22b0cf3e303b0 --local-dir "$audio\models\asr" --include '*.json' '*.txt' '*.safetensors'
if ($LASTEXITCODE) { throw 'ASR 下載失敗' }
```

## 啟動與連線

每次在主機專案根目錄執行下列命令，保留視窗，按 Ctrl+C 停止。

```powershell
py -3.11 -I -B .\tools\qwen-audio\adapter.py
```

要明確使用 CPU，改執行 `py -3.11 -I -B .\tools\qwen-audio\adapter.py --cpu`。預設使用第一張 CUDA 顯示卡，無法使用時會報錯。程序關閉遙測，離線讀取固定目錄的 safetensors，不會依請求下載模型、執行模型庫程式碼或開啟指定檔案及網址。

在另一個 PowerShell 視窗執行健康檢查。

```powershell
Invoke-RestMethod -Uri 'http://127.0.0.1:18093/health'
```

`status=ok` 表示轉接器已啟動。首次請求前 `loaded` 為空，這項檢查不驗證權重或 GPU。Qwen 預覽版已預設下列服務，Client 的朗讀及聽寫透過已配對的主機處理。

```toml
[voice]
kind = "openai_compatible"
base_url = "http://127.0.0.1:18093/v1"
model = "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice"
voice = "Vivian"
format = "wav"

[hearing]
kind = "openai_compatible"
base_url = "http://127.0.0.1:18093/v1"
model = "Qwen/Qwen3-ASR-0.6B"
traditional = true
```

## 驗收與限制

- [Qwen3-TTS](https://huggingface.co/Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice) 的 `POST /v1/audio/speech` 接收 JSON，`input` 至多 512 字，回傳 PCM16 WAV。預設 Vivian，另支援 Serena、Uncle_Fu、Dylan、Eric、Ryan、Aiden、Ono_Anna、Sohee。用「早安」和「おはよう」確認播放。自動模式遇到假名選日文，其他交由模型判斷。純漢字日文可在 `[voice]` 加上 `extra = { language = "Japanese" }`。
- [Qwen3-ASR](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) 的 `POST /v1/audio/transcriptions` 接收 multipart 的 `file`、`model`、`response_format=json` 及選填的 `language`。檔案須為桌面端格式的 16 kHz 單聲道 PCM16 WAV，最長 60 秒。預設自動辨識，也可指定 zh、ja、en、ko。從 Client 錄音，確認傳回 `{"text":"…"}`，繁中轉換由 LOKI 處理。
- 為減少 16 GB 顯存壓力，請求依序執行。交替朗讀及聽寫時核對 `loaded` 從 tts 切換為 asr，閒置約 45 秒後應清空。切換時會先終止原程序。其他程式仍會占用顯存。LOKI 等待 60 秒，模型程序超過 55 秒會終止並回傳 503。首次載入、CPU 推論或長句可能超時，請從短句測試，並查看主機視窗的錯誤。
- 不需安裝套件或下載模型即可執行模擬測試。從專案根目錄執行 `py -3.11 -B -S -m unittest discover -s tools/qwen-audio -v`。
