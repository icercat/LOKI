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

設計文件：`docs/superpowers/specs/2026-12-24-loki-rewrite-design.md`

---

以下是舊版 Python（`client/`、`server/`）的說明，尚未移除。

# Loki

Personal local AI agent with a Server (Core) and Windows Client (Edge).

## Repository layout

- `server/` — FastAPI Core, Ollama inference, PostgreSQL health check, HTTP chat, JWT-authenticated WebSocket device gateway, server tests and setup scripts.
- `client/` — asynchronous Edge console, queued requests, reconnect/heartbeat and Windows SAPI TTS with interruption.
- `LOKI_ROADMAP.md` — original project roadmap, including features not yet implemented.

## Snapshot provenance

This is the **2026-09-18 saved baseline (Core/Device Gateway v0.2 + Edge v0.2)** reconstructed from the original project installation and upgrade scripts. The scripts are retained under each component's `installers/` folder. The archived Edge v0.1 gateway Authorization-header patch and Edge v0.2 source updates are applied in the checked-in code. The legacy `edge` deployment directory is named `client` in this repository.

The `pyproject.toml` files and safe `.env.example` templates are reconstructed from the installers' dependencies and configuration. Exact deployed lockfiles and subsequent edits made on the live Windows machines were not available. This is not a verified backup of the current live machines. The v0.2 personality is defined in `server/src/loki/personality.py`; the v0.1 YAML is retained for historical reference.

## Run the server

Requires Python 3.12 (managed through uv), PostgreSQL with a database and role for Loki, and Ollama with the configured model (default `qwen3.5:9b`). On Windows, the historical `server/installers/setup-loki-server.ps1` can provision PostgreSQL and dependencies. Review its parameters and run it only against the intended deployment root, as it also configures the firewall unless skipped.

From PowerShell at the repository root:

```powershell
cd server
uv sync
Copy-Item .env.example .env
# Edit .env: use your actual PostgreSQL connection string
# and replace LOKI_DEVICE_TOKEN_SECRET with a cryptographically random secret.
.\start-loki.ps1
```

With the server running, in a separate PowerShell window from `server/`:

```powershell
.\test-loki.ps1
.\test-device.ps1
```

## Run a client

From the configured server's `server/` directory, generate a token for the intended client device ID:

```powershell
uv run python -c "import sys; sys.path.insert(0, 'src'); from loki.config import get_settings; from loki.gateway.auth import create_device_token; print(create_device_token('loki-client', get_settings().device_token_secret))"
```

Transfer the token securely. On the Windows client:

```powershell
cd client
uv sync
Copy-Item .env.example .env
# Edit .env with the server LAN address, matching device ID and private token.
.\start-edge.ps1
```

The original package builder in `client/installers/` targets the old `edge/` deployment path and generates a ZIP containing a private device token. Do not upload that ZIP. The original installers are preserved for reference and should not be reapplied over the reconstructed v0.2 source without reviewing their effects.

## Security

Never commit real `.env` files, JWTs, database credentials, generated client ZIP packages, logs, or database contents. The original HTTP/WebSocket service was designed for a trusted LAN; do not expose it directly to the internet. The HTTP endpoints are not all authenticated.
