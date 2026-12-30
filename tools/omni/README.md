# LOKI 0.3.25-omni.1 Windows 主機設定

這是獨立預覽版。只在執行 LOKI 桌面版內建 Server 的 Windows 主機操作。遊戲與 OBS 電腦使用 LOKI Client 連線即可。Omni 和 Ollama 都由主機透過本機回送位址存取，無須開放防火牆或轉發連接埠。單機使用時也在同一台電腦執行以下步驟。

## 首次設定

使用平常執行 LOKI 的 Windows 帳號，準備 Windows x64、支援 CUDA 12.8 的 NVIDIA 顯示卡與驅動程式，以及本機 Ollama。首次建立環境需要 `uv`，或安裝含 Windows Python Launcher 的 Python 3.11 x64。模型本身約 12 GB，請另外預留 Python 套件、下載快取與向量模型的空間。

在安裝目錄的 `OmniHost` 資料夾開啟 PowerShell。從原始碼操作時，請在專案根目錄先執行 `Set-Location -LiteralPath .\tools\omni`。以下指令都從包含 `OmniHost.ps1`、`requirements.txt` 和 `server.py` 的資料夾執行。

1. 先檢查目前帳號的環境。省略動作也會執行 `Check`。這一步只讀取本機狀態，不會安裝、下載、啟動服務或送出推論請求。

   ```powershell
   .\OmniHost.ps1 Check
   ```

2. 若 `OllamaRunning` 為 `False`，先啟動 Ollama 應用程式，或在另一個 PowerShell 視窗執行 `ollama serve` 並保留該視窗。確認 Ollama 在 `127.0.0.1:11434` 執行後，回到原視窗安裝並檢查。

   ```powershell
   .\OmniHost.ps1 Install
   .\OmniHost.ps1 Check
   ```

   確認 `PrivatePython311x64`、`PyTorchCu128`、`ModelVerified` 和 `EmbeddingInstalled` 都為 `True`。服務尚未啟動時，`OmniHealth` 留白是正常的。Ollama 僅負責 `qwen3-embedding:0.6b` 向量模型，腳本會沿用已安裝的同名模型。

## 每次啟動

確認 Ollama 正在執行，然後在上述資料夾執行下列指令。保留這個視窗，按 `Ctrl+C` 可停止 Omni。

```powershell
.\OmniHost.ps1 Start
```

`Start` 先驗證模型，再使用專用 Python 執行同目錄的 `server.py`。完整雜湊驗證需要讀取約 12 GB，請等候啟動完成。在另一個 PowerShell 視窗查詢服務狀態。

```powershell
Invoke-RestMethod -Uri 'http://127.0.0.1:18094/health' -Method Get
```

## 安裝位置與驗證

- `%LOCALAPPDATA%\LOKI-Omni\venv` 存放專用 Python 3.11 x64 環境。已有相容環境時直接沿用。新建時優先使用 `uv`，找不到時使用 `py -3.11 -m venv`。若既有目錄無效，腳本會停止並保留內容。
- `Install` 從 [PyTorch CUDA 12.8 套件庫](https://download.pytorch.org/whl/cu128) 安裝 `torch==2.8.0+cu128`、`torchaudio==2.8.0+cu128` 和 `torchvision==0.23.0+cu128`，再依本目錄的 [requirements.txt](./requirements.txt) 安裝其餘相依套件並檢查相容性。
- `%LOCALAPPDATA%\LOKI-Omni\models\3B` 存放 [Qwen/Qwen2.5-Omni-3B 官方版本](https://huggingface.co/Qwen/Qwen2.5-Omni-3B/tree/f75b40e3da2003cdd6e1829b1f420ca70797c34e)，固定為 `f75b40e3da2003cdd6e1829b1f420ca70797c34e`。腳本核對全部 15 個檔案的位元組數，另以官方 LFS SHA-256 核對三個 `.safetensors` 分片、`spk_dict.pt` 和 `tokenizer.json`。其餘 10 個檔案只核對大小。
- 若下載中斷或 `MissingOrInvalid` 列出檔名，請先停止 Omni，確認網路與磁碟空間後再執行 `.\OmniHost.ps1 Install`。模型只補下載缺少或驗證失敗的檔案，不必清除整個目錄。

## 選用舊版日文語音輸出

需要舊版日文輸出時，在另一個 PowerShell 視窗從安裝版的 `OmniHost` 資料夾啟動隨附的 `..\QwenHost` 服務。初次使用請先依該資料夾的 README 完成舊版語音環境設定。

```powershell
& '..\QwenHost\QwenHost.ps1' Start
```

舊版使用 `127.0.0.1:18093`，與 Omni 的 `18094` 分開執行。原始碼版請參閱 [Qwen 語音轉接器](../qwen-audio/README.md)。只使用 Omni 時可略過這一步。
