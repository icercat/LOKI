# Loki

個人 AI 代理。桌面 App 內含主機，資料存在本機的 SQLite。

## 執行

需要 Rust 1.92、Node 與 pnpm。

```bash
pnpm install
cd apps/desktop
pnpm tauri dev                  # 開發
pnpm tauri build --bundles app  # 建置 macOS App
```

第一次啟動使用模擬模型，不需要任何服務。Ollama 或其他 OpenAI 相容服務在「設定」切換。
`LOKI_DATA_DIR` 可指定另一個資料夾，試用時不影響正式資料。

只執行主機：

```bash
cargo run -p loki-server -- run
cargo run -p loki-server -- device add 筆電
```

測試：`cargo test --workspace`、`cd apps/desktop && pnpm test`

## 資料在哪裡

macOS 在 `~/Library/Application Support/Loki`，Windows 在 `%APPDATA%\Loki`。

| 檔案 | 內容 |
|---|---|
| `loki.db` | 對話與每則回覆的過程 |
| `config.toml` | 模型、監聽位址與插槽 |
| `personality.md` | 系統提示，修改後重新啟動生效 |
| `.env` | 模型的 API 金鑰 |

## 結構

| 路徑 | 內容 |
|---|---|
| `crates/protocol` | 主機與 App 之間的訊息，TypeScript 型別由此產生 |
| `crates/core` | 插槽介面、對話流程、過程紀錄、SQLite |
| `crates/providers` | 插槽的實作：OpenAI 相容服務、模擬模型 |
| `crates/server` | WebSocket 主機，內嵌於 App，也可獨立執行 |
| `apps/desktop` | Tauri 與 React |

換掉一個部分：實作 `crates/core/src/slots.rs` 的介面，在 `crates/providers/src/registry.rs` 登記一個 `kind`，再到 `config.toml` 選用。

## 安全

區網連線沒有加密，只適合可信任的網路，不要直接開放到網際網路。每台裝置有自己的權杖，可以個別移除。

舊版 Python 保留在 git 歷史：`git show e1ebde5`。

設計文件：`docs/superpowers/specs/2026-12-24-loki-rewrite-design.md`

