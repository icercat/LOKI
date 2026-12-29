# 0.3.x 更新頻道與發布流程

**目前狀態**　0.3.19 開發中，尚未編譯、安裝驗收或發布。0.3.18 沒有內建更新器。請等正式發布後，在每台 Windows 電腦手動安裝一次包含更新器的版本。

## 桌面版與內建主機

在「設定 → 更新」查看這台電腦的版本、更新頻道與上次成功檢查的時間。連到遠端主機時會另外列出 Server 版本。每台電腦獨立設定，Client 不能替另一台電腦執行安裝程式。

- 預設開啟自動更新，頻道為「穩定版」。啟動約 30 秒後檢查，之後每 6 小時檢查。程式會向 GitHub 讀取公開版本資訊，不會帶入聊天內容、主機權杖或 GitHub 登入資訊。
- 穩定頻道只接受較新的 0.3.x 正式版。預覽頻道也接受同系列的預覽版。兩者都排除草稿、降級及其他系列，包括 0.4.x 與 4.x。切回穩定版後，若目前的預覽版較新，就等下一個正式版。
- 自動模式會等這台電腦及 Loki 閒置 5 分鐘，且 OBS 已關閉，才準備套用更新。對話、核准、工具、聽寫、朗讀、下載、未儲存工作等都可能延後更新。鍵盤滑鼠的[閒置時間](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getlastinputinfo)以目前 Windows 工作階段為準。只要這台電腦偵測到 OBS 程序，即使沒有開播也會延後。不會讀取其他電腦的程序清單。無法確認狀態時維持等待。
- 安裝前倒數 60 秒。主視窗和桌面角色都會提示，也可以按「延後 1 小時」。開始操作或開啟 OBS 會取消這次倒數。程式在安裝前正常結束內建主機，安裝後重啟桌面版。其他裝置可能暫時斷線。
- 關閉自動更新後，可以按「檢查更新」及「下載並在閒置時安裝」。手動下載也會等到閒置才安裝。切換頻道會使之前的檢查與下載失效。

## 獨立 Server

獨立執行的 Server 使用本機管理指令下載 Windows x64 ZIP。預設下載穩定版到目前目錄。下面兩行分別示範穩定與預覽頻道，擇一使用。

```powershell
.\loki-server.exe update
.\loki-server.exe update --channel preview --download-dir .\updates
```

更新工具驗證檔案並拒絕覆寫同名 ZIP。它不會自動停止服務、取代執行中檔案或改變電腦的排程與防火牆。安裝請依照[獨立主機更新步驟](../README.md#windows)。

## 發布者操作

每個 GitHub Release 必須同時包含桌面安裝檔、獨立 Server ZIP 與 `loki-update.json`。請用同一個 Git 提交建置兩份成品，驗證版本後才簽署。先上傳至草稿，確認三個檔案齊全再發布。預覽版使用例如 `0.3.20-beta.1` 的版本，並在 GitHub 勾選預覽發行。

[簽署工具](../tools/sign-update.cjs)使用 Node.js 的 Ed25519 簽署包含頻道、版本、檔名、大小與 SHA-256 的清單。私鑰透過 [Windows DPAPI](https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.protecteddata) 保護，用戶端透過 [ring](https://docs.rs/ring/latest/ring/signature/index.html) 驗證簽章。此流程不會為安裝檔新增 Windows Authenticode 簽章。

1. 使用建立更新金鑰的 Windows 發布帳戶。加密的私鑰位於 `%LOCALAPPDATA%\icercat\LokiReleaseKeys\updates-v1.dpapi`，請勿提交或上傳。單獨複製 DPAPI 檔到其他帳戶無法保證還原。請安排帳戶與金鑰的復原措施。
2. [公鑰](../crates/helpers/src/update-key.pub)已包含在程式中。日常發布請勿執行 `init` 或替換公鑰。若原金鑰遺失，已安裝的版本不能驗證新金鑰簽署的清單，需安排手動升級。
3. 在專案根目錄執行以下命令。成品名稱須與桌面版版本相符。每次重建成品後都要重新簽署，請用新的輸出目錄避免覆蓋先前的清單。

```powershell
$v = (Get-Content -Raw apps/desktop/package.json | ConvertFrom-Json).version
$setup = "target/release/bundle/nsis/Loki_${v}_x64-setup.exe"
$server = "../Loki-Server_${v}_x64.zip"
$out = Join-Path 'target' ("release-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $out | Out-Null
$manifest = Join-Path $out 'loki-update.json'
node tools/sign-update.cjs sign $setup $server $manifest
if ($LASTEXITCODE) { throw 'Signing failed' }
node tools/sign-update.cjs verify $setup $server $manifest
if ($LASTEXITCODE) { throw 'Verification failed' }
```

4. 從發布頁重新下載全部三個附件，核對下載檔的 SHA-256，並以下載後的檔案路徑再次執行 `verify`。確認版本標籤確實指向建置時的提交。

更新程式只查詢 `icercat/LOKI` 的 [GitHub Releases 清單](https://docs.github.com/en/rest/releases/releases#list-releases)，從固定的 HTTPS 網址下載。先驗證清單簽章和版本系列，再驗證附件內容。缺少清單、驗證失敗或網路中斷時，程式會取消本次安裝，不退回未簽署的舊附件。
