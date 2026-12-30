# Loki Blood 實驗版

`0.3.25-blood.1` 以 [Loki v0.3.24](https://github.com/icercat/LOKI/tree/v0.3.24) 為行為基準。新程式位在這個資料夾，使用 [anomalyco/blood 0.0.28](https://github.com/anomalyco/blood/releases/tag/v0.0.28)。視窗、Client、主機和模型介面均由 Blood 編譯。原本的 Rust 及 React 程式碼保留作對照。此版本的 Windows 支援仍在實驗階段，詳見 [Blood 的 Windows 說明](https://github.com/anomalyco/blood/blob/v0.0.28/docs/windows-bootstrap.md)。

## 在 Windows 試用

先切換到這個 `blood` 目錄。已有編好的 `out\Loki-Blood.exe` 可直接執行，也可在 PowerShell 7 執行下列命令。

```powershell
.\start.ps1
```

使用本機 Ollama 預設連接埠 11434，從 `/v1/models` 載入清單，按模型名稱切換。沒有模型仍可查看對話和管理本機筆記。若使用另一個 OpenAI 相容服務，可以傳入自己的連接埠及模型名稱。

```powershell
.\start.ps1 -Port 1234 -Model '你的模型名稱'
```

### 連接已有的 Loki 主機

在原版「主機與裝置」建立測試裝置，依實際主機位址和連接埠修改範例。配對權杖在遮蔽提示中輸入。連線使用 `ws://`，只在可信任的本機、隔離網路或經過保護的通道測試。支援明確 IP 位址或 localhost。優先用獨立測試主機，遠端建立、寫入和刪除都會作用在所連接主機的真實資料。

```powershell
.\start.ps1 -Server 'ws://127.0.0.1:18424/v1/ws'
```

### 資料和程序

- 本機視窗用同一支 EXE 的 `--stdio` 子程序執行內建主機，平時沒有監聽埠。連線模式只啟動 Client。關閉視窗後子程序會一併結束。
- 透過啟動腳本執行時，測試資料在 `profiles/blood/blood-history-v1.json`。直接執行 EXE 時相對於工作目錄，也可設定 `LOKI_BLOOD_HOME`。採用獨立的明文 JSON、單一使用者鎖與原子換檔，整份上限 16 MiB。未自動讀取或遷移穩定版 SQLite。請使用合成或非敏感測試內容。
- 可用 `LOKI_BLOOD_CONTEXT`、`LOKI_BLOOD_OUTPUT`、`LOKI_BLOOD_PERSONA` 設定對話上下文、回覆上限和個性。預設上下文 32,768、回覆 2,048。上下文以位元組保守估算，先保留完整問答，再略過超出預算的舊回合。
- 需要測試兩個程序時，可自行設定測試用的 `LOKI_BLOOD_TOKEN`，執行 `.\out\Loki-Blood.exe --serve 18424`。它只在 `127.0.0.1` 接受一個連線，支援 `/health` 和 `/v1/ws`。請勿對外轉發。傳輸層的 `--link` 測試入口需要 `LOKI_BLOOD_URL` 及 `LOKI_BLOOD_TOKEN`，會處理配對及轉送 v1 JSON 行。

## 已移植的範圍

| 模組 | 可驗證的行為 | 尚有限制 |
| --- | --- | --- |
| 原生桌面 | 繁體中文介面、對話清單、輸入、完整回覆、選項、移除確認、模型切換 | 只支援文字及 choices，其他元件保留文字 |
| 通訊 | v1 握手、配對、列出與開啟對話、建立、刪除、對話回覆和重複訊息保護 | Blood 主機只支援本機單連線，尚缺多裝置廣播、管理介面和自動重連 |
| 模型 | 回環位址的 OpenAI 相容服務、歷史、額度檢查、截斷及空回覆診斷 | 本機一次回覆整句，Client 可接收舊主機的串流。尚缺 ChatGPT 登入與其他供應商 |
| 記憶與知識 | 個人記憶和知識分開存取、匯入、檢索、移除及搬移 | 詞彙檢索，未接向量、Dream 和正式資料庫 |
| 看圖與注意力 | 透過本機協定 `settings.form` 的 `look` 分析指定 JPEG，分開手動查看與自動評分。只將當次圖送到本機模型 | 這條路徑為協定測試用，介面尚未提供截圖或遊戲連拍 |

後續優先串接桌面角色、語音、喚醒、螢幕與 OBS，再處理多裝置權限、工具審查、完整儲存遷移和安裝更新。現階段模型回覆無法核准或執行系統工具。這個分支不會自動更新正式版。

## 實測

使用 Windows x64、Blood 0.0.28、Clang 21.1.8，原版取自標籤 `v0.3.24` 的 `1e2da56`。兩邊皆為最佳化建置。

| 測試 | Rust | Blood |
| --- | ---: | ---: |
| 100 萬次注意力選擇，含啟動 | 67.547 ms | 43.977 ms |
| 空程序啟動中位數 | 17.992 ms | 23.363 ms |
| 查詢空對話清單 P50 | 0.364 ms | 0.286 ms |
| 查詢空對話清單 P95 | 0.461 ms | 0.367 ms |

- 注意力逐步比對 4,096 筆全數相同。100 萬次結果總和皆為 `283378730`。交替執行 7 次取中位數，沒有扣掉空程序時間。此測試含資料建構及排序，無法推論模型推論速度。
- 主機測試採同一個 Blood CLI Client，在本機回環連線預熱 5 次，再依序查詢 31 次。包含程序間傳輸。Rust 使用測試擁有者，另送出兩個對話異動事件。Blood 使用一般測試連線，沒有廣播。原版資料庫和 Blood 的記憶體清單也不同，這個結果不能代表滿載時的吞吐量。
- `check` 和 `lint` 通過。50 項 Blood 原生 Release 測試全數通過。模擬模型實測 13 次、3 次程序啟動，第一次請求 13.38 ms，後續 9 次中位數 6.79 ms。涵蓋 Unicode、冪等、資料隔離、刪除、重啟、上下文與錯誤。未量測真實模型、遊戲、OBS 或跨機網路的延遲。
- 桌面測試驗證本機主機就緒、無效配對遭拒，以及拒絕後使用有效權杖連線。

## 重現

先安裝 [Blood 0.0.28 Windows x64 工具鏈](https://github.com/anomalyco/blood/releases/tag/v0.0.28)、Clang 16 以上、lld-link、MSVC 與 Windows SDK。第一次使用新環境時執行 `blood pkg fetch`，後續建置會以 `--frozen` 使用已鎖定的套件。驗證另需 Node.js 24、Rust 及 Git。建置腳本可讀取專案外層既有的 F 槽工具快取。

```powershell
.\build.ps1 -Verify
node verify/desktop.mjs
.\verify\compat.ps1
```

最後一項需要原版 Git 標籤與專案外層 `.build\cargo`、`.build\rustup` 的離線依賴。它在臨時工作區執行 Rust 測試，僅比較內建主機。使用 `-Quick` 可改跑未最佳化的 Rust 測試，不適用於前面的數字比較。
