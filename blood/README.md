# Loki Blood 實驗版

`0.3.25-blood.2` 以 [v0.3.24](https://github.com/icercat/LOKI/tree/v0.3.24) 為移植基準，程式在 `experiment/blood` 分支的 `blood/` 資料夾。這是 Windows x64 測試版。**尚未達到功能對等，先不要拿來替換既有主機。** [功能與驗收記錄](PARITY.md) 分開記錄實際測過的行為和待完成項目。

桌面、內建主機、CLI、協定、資料庫與 UI 由 [Blood 0.0.28](https://github.com/anomalyco/blood/releases/tag/v0.0.28) 編譯。`platform/` 內的 Windows 介接程式使用 C，負責麥克風、播放、截圖、系統匣、快捷鍵、選檔和登入啟動。原版 Rust、React 原始碼留在同一分支供比對。日常執行只需一支桌面程式及相鄰資源，不會啟動原版 Rust 主機。

## 啟動

以下 PowerShell 7 範例都從 `blood` 資料夾執行。尚未建置時先看下方的建置步驟。

```powershell
.\start.ps1
.\start.ps1 -Window Quick
.\start.ps1 -Window Pet
```

以上指令擇一執行。從主視窗也能開啟桌寵，雙擊桌寵會叫出快速對話。設定裡可指定快捷鍵，例如 `Ctrl+Alt+L`。留空關閉。主機預設查詢 `127.0.0.1:11434` 的模型。可以在設定中修改模型、連接埠、上下文和輸出額度。使用自訂模型服務前，請確認它在哪裡處理資料。

`start.ps1` 使用 `blood\profiles\blood`。安裝版捷徑以 `%LOCALAPPDATA%\Loki Blood` 為工作目錄。直接執行 EXE 時以工作目錄下的 `profiles\blood` 為準，也可明確指定 `LOKI_BLOOD_HOME`。使用獨立測試資料夾，同一份資料一次只由一個主機使用。請勿指向正式版資料夾。

## 主機與遊戲電腦

主機與 Client 可以分別執行相同的程式。先關閉使用這份 Blood 設定的視窗，在主機建立配對。每台裝置各建一筆。權杖只顯示一次，請私下保管。以下最後一行的裝置 ID 需換成清單中的實際值。

```powershell
.\out\Loki-Blood.exe device add GamingPC
.\out\Loki-Blood.exe device list
.\out\Loki-Blood.exe device admin "請填入裝置ID"
```

若只需一般聊天，略過 `device admin`。主機分享預設關閉。以下位址僅供示範，請換成主機實際使用的私人 IPv4。連線使用 `ws://`，請限於可信任的隔離網路或已保護的 Tailscale 連線。連到任何既有主機後，儲存、改設定及刪除都會作用在該主機。

```powershell
.\start.ps1 -ShareAddress 192.168.1.20 -SharePort 25684
```

在 Client 執行以下指令並依遮蔽提示輸入權杖。

```powershell
.\start.ps1 -Server ws://192.168.1.20:25684/v1/ws
```

在私人區網分享時加上 `-Discoverable` 才會回應 UDP 25654 探索。Client 可用 `discover --addresses` 和 `discover <本機IPv4>` 尋找主機。探索結果只提供候選位址。Tailscale 請直接指定對端 IPv4，沒有自動加入網路或變更防火牆。

管理 Client 的「主機設定」可以修改模型、上下文、個人記憶及主動搭話紀錄的使用方式。若開啟「每次發話前同步角色」，首次以 Client 為主，在主機備份舊資料。之後碰到主機端另有變更，會保留草稿和兩邊的角色內容。這個授權只維持到本次連線結束。

## 資料和服務

- 對話、個人記憶、知識及設定存入獨立的 `blood-history.sqlite3`。預覽版的資料快照上限為 64 MiB，並未加密。`import-backup` 只接受明確選取、已關閉且完整的 v0.3.24 SQLite 備份和全新的目標資料夾。請先保留原始備份。配對憑證和權限不會匯入。
- 主動搭話截圖在擷取端管理。查看時按「查看本機截圖」，隱私暫停或切換對話會收起。自動截圖使用獨立的 1 GiB 配額。記憶搜尋可選擇只帶入相關的搭話文字。
- 朗讀在 Client 進行。麥克風、定時擷取、遊戲觀察、OBS、直播聊天室、工具和向量服務請按需要啟用。Scroll Lock 可切換隱私暫停。測試前先用合成內容。現有語音模型仍需相容的本機服務。
- 使用 `tools import` 匯入的項目預設停用。`tools discover` 僅供明確指定的本機 HTTP MCP 清單查詢。匯入或探索不代表外部工具可直接執行。
- 如要測試 Codex 文字對話，需要專用原生 `codex.exe`、獨立的 CLI 資料夾與空白工作資料夾。分別以 `LOKI_BLOOD_CODEX_PROGRAM`、`LOKI_BLOOD_CODEX_HOME`、`LOKI_BLOOD_CODEX_WORKSPACE`、`LOKI_BLOOD_CODEX_MODEL` 指定，並將 `LOKI_BLOOD_CODEX_CHAT` 設為 `owner`。設為 `paired` 才接受已配對裝置的文字對話。這會把對話內容送到帳戶服務。`codex login` 和 `codex status` 只在本機操作。[Codex CLI 登入說明](https://developers.openai.com/codex/cli/reference/#codex-login)
- Blood 不採用正式版的更新清單。`update prepare` 只驗證專屬測試清單與安裝檔，無自動安裝。安裝程式遇到已占用的安裝位置會停止。解除安裝預設保留個人資料。`uninstall manifest` 可先檢視可辨識的 Blood 資料，清理需另行選取並在互動式終端確認。
- `.\out\Loki-Blood.exe --help` 可列出指令。圖集可用 `theme import` 匯入，`pet draw` 可匯出角色描述提示，`pet import`、`pet character --info`、`pet use` 可預覽和套用外部生成的角色。

## 建置與功能驗證

需要 Blood 0.0.28、Clang 和 Windows x64 編譯工具。依賴版本鎖在 `package.lock`。腳本會優先尋找工作區旁 `.build\blood-lab` 的工具，或使用已在 PATH 中的工具。驗證使用 Node.js 24。安裝檔另需 NSIS 3 和 Visual Studio Redist 的 Microsoft 簽署 x64 `vcruntime140.dll`。

```powershell
.\build.ps1 -Verify
node .\verify\desktop_cli.mjs .\out\Loki-Blood.exe
node .\verify\privacy.mjs .\out\Loki-Blood.exe
node .\verify\pairing.mjs .\out\Loki-Blood.exe
node .\verify\sharing.mjs .\out\Loki-Blood.exe
node .\verify\desktop.mjs .\out\Loki-Blood.exe
.\start.ps1 -Window Quick -Smoke
.\start.ps1 -Window Pet -Smoke
node .\verify\coverage.mjs --probe
.\verify\compat.ps1 -Quick
.\packaging\package.ps1
.\verify\installer.ps1
```

`coverage.mjs --probe` 需要工作區的隔離 Blood 工具鏈。`compat.ps1` 另需本機 `v0.3.24` 標籤及工作區的離線 Cargo 快取，使用桌面版內建主機函式庫跑協定測試。`installer.ps1` 需要 Windows Sandbox，會另外建立無網路的測試系統，結束後關閉。全部都只驗證功能。
