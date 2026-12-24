# Loki 改寫設計

日期：2026-12-24　狀態：已實作。Suko 授權實作者自行決定其餘選擇；本文已改為符合實際程式

標記：【Suko】是 Suko 的決定；【提案】是我補上的選擇，可以直接改。

## 1. 目的

Loki 是個人 AI 助理。現有 v0.2 只有約 700 行 Python，沒有記憶，終端只支援 Windows。

- 【Suko】大部分結構重寫，以 Tauri 支援多平台。
- 【Suko】預設 SQLite；資料庫做成轉接介面，也支援 PostgreSQL。
- 【Suko】模型走 OpenAI 相容 API，並能模擬。
- 【Suko】要有足夠細節，看得到發生什麼事。
- 【Suko】全部用 Rust（做法 A）。
- 【Suko】未定的部分做成可替換的插槽，介面先定義。

Suko 尚未說明日常會如何使用 Loki。第一版因此只做各種用途都需要的基礎，不替語音、角色或直播預先下決定。

## 2. 範圍

**第一版要做到【提案】**
1. 在 App 裡以文字對話，回覆逐字出現，可以中途停止。
2. 對話存在資料庫，重新啟動後能接續。
3. 每則回覆都能展開過程：每一步的時間、完整提示、原始回應、錯誤原因。
4. 不接任何真實模型也能開發與測試。
5. App 可以內建主機，也可以連到另一台主機；兩台裝置能接續同一段對話。
6. 支援 macOS 與 Windows。

**第一版不做：** 語音、虛擬角色、工具、長期記憶、自主行動、手機版、外網連線、雲端同步、舊資料搬移（舊版沒有資料）。

**算失敗的情況：** 換模型要改核心程式；出錯時只看到「失敗」；為了還不存在的功能，讓第一版變複雜。

## 3. 做法比較

| 做法 | 取捨 | 結果 |
|---|---|---|
| A. 全部 Rust | 單一安裝檔、核心共用、日後手機可當終端；Python 要重寫，AI 套件較少 | **Suko 選擇** |
| B. Python 主機＋Tauri App | 沿用現有程式、AI 套件多；兩種語言，且每個平台要另外打包 Python | 未採用 |

插槽能補 A 的短處：模型、組成提示，以及日後的記憶、工具與語音，都可以改由外部 HTTP 服務實作，包含 Python 寫的服務。`TokenCounter` 例外，只在本機計算。

## 4. 結構

```
crates/protocol   主機與 App 之間的訊息型別，不含邏輯
crates/core       插槽介面、對話流程、過程紀錄、資料庫介面
crates/providers  插槽的實作：OpenAI 相容、模擬模型
crates/stores     資料庫的實作：SQLite、PostgreSQL
crates/server     HTTP＋WebSocket；同時是函式庫與無畫面主機程式
apps/desktop      Tauri 2＋React＋TypeScript
```

依賴方向：`server → providers、stores → core → protocol`。`core` 不認得任何廠商或網路框架。

App 一律以 WebSocket 與主機溝通，內建與遠端走同一條路，行為才會一致。

**內建主機與獨立主機【提案】**
- 內建主機在 App 內啟動，預設只監聽 `127.0.0.1` 的隨機埠。App 結束時，主機隨之停止。
- App 設定中有「允許其他裝置連線」，開啟後改為監聽區網與固定埠（預設 25654）。需要第二台裝置時，不必另裝獨立主機。
- 獨立主機 `loki-server` 供長時間開著、沒有畫面的電腦使用。
- 兩者使用相同的設定檔與資料目錄，切換後對話仍在。
- 主機啟動時鎖定資料目錄，同一份資料只能有一個主機。目錄已被占用時，App 說明原因，並提供連到該主機的選項。取得鎖之後才會處理上次未完成的 turn。

舊的 `client/`、`server/` 在新版達到驗收條件後移除，git 歷史仍保留。【提案】

## 5. 插槽介面

### 5.1 規則
- 插槽由設定檔的 `kind` 選擇，啟動時建立。更換後需重新啟動主機；第一版不做執行中更換，也不載入外部動態函式庫。
- 名稱不存在或設定錯誤時，主機拒絕啟動，並指出哪一格、哪個欄位。
- 每一格有一組共用的契約測試，新實作必須通過同一組測試。
- 插槽不直接寫資料庫，也不直接寫過程紀錄，由對話流程統一處理。
- 介面分兩級：**穩定**（第一版有實作）與**草案**（尚無實作）。草案只寫在本文件，不進程式碼；做到該功能時，依真實實作修正後才加入。沒有實作驗證過的介面多半會改，太早寫進程式只會增加負擔。

| 插槽 | 等級 | 第一版實作 |
|---|---|---|
| `ModelProvider` 模型 | 穩定 | `openai_compatible`、`scripted` |
| `ContextBuilder` 組成提示 | 穩定 | `recent_messages` |
| `TokenCounter` 估算長度 | 穩定 | `heuristic` |
| `MemoryStore` 長期記憶 | 草案 | 無 |
| `Tool` 工具 | 草案 | 無 |
| `SpeechToText`、`TextToSpeech` 語音 | 草案 | 無 |
| `AvatarRenderer` 角色（App 端） | 草案 | 無 |

資料庫以 `Store` 介面替換，實作在 `crates/stores`，由 `[storage]` 的 `kind` 選擇。兩種實作共用一組契約測試。PostgreSQL 以連線持有的 advisory lock 確保同一份資料只有一個主機；連線中斷後要先重新取得，才會繼續讀寫。

### 5.2 穩定介面

```rust
#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn descriptor(&self) -> ModelDescriptor;
    async fn health(&self) -> Result<ModelHealth, ModelError>;
    /// The exact request `stream_chat` will send, without credentials.
    /// Core records it in the trace before calling, so failures are covered too.
    fn wire_request(&self, request: &ModelRequest) -> WireRequest;
    /// Dropping the stream cancels the upstream request.
    async fn stream_chat(&self, request: ModelRequest)
        -> Result<BoxStream<'static, Result<ModelEvent, ModelError>>, ModelError>;
}

pub struct ModelDescriptor { pub kind: String, pub model: String, pub context_tokens: u32, pub max_output_tokens: u32 }
pub struct WireRequest { pub endpoint: String, pub body: serde_json::Value }
pub struct ModelHealth { pub model_available: Option<bool> }   // unreachable is an error

pub struct ModelRequest { pub messages: Vec<ModelMessage> }   // tuning belongs to the slot's config
pub struct ModelMessage { pub role: Role, pub content: String }
pub enum Role { System, User, Assistant }

pub enum ModelEvent {
    TextDelta(String),
    /// Model thinking. Shown in the trace only, never part of the reply or later prompts.
    ReasoningDelta(String),
    /// Exactly once, always last on success.
    Completed { finish: FinishReason, usage: Option<Usage> },
}
pub enum FinishReason { Stop, Length, Other(String) }
pub struct Usage { pub prompt_tokens: u32, pub output_tokens: u32 }

pub enum ModelError {
    Unreachable { detail: String },
    Unauthorized,
    RateLimited { retry_after: Option<Duration> },
    TimedOut { phase: TimeoutPhase },
    Rejected { status: u16, body: String },
    InvalidResponse { detail: String },
    Interrupted { detail: String },
}
pub enum TimeoutPhase { Connect, FirstToken, Idle }

#[async_trait]
pub trait ContextBuilder: Send + Sync {
    async fn build(&self, input: ContextInput) -> Result<BuiltContext, ContextError>;
}
pub struct ContextInput {
    pub system_prompt: String,
    pub history: Vec<StoredMessage>,   // oldest first, excludes the new message
    pub user_message: String,
    pub budget_tokens: u32,
}
pub struct BuiltContext {
    pub messages: Vec<ModelMessage>,
    pub included: Vec<MessageId>,
    pub omitted: u32,
    pub estimated_tokens: u32,
}
pub enum ContextError {
    MessageTooLong { estimated: u32, budget: u32 },
    Failed { detail: String },          // e.g. a remote implementation is down
}

/// Local and infallible by design; never a remote call.
pub trait TokenCounter: Send + Sync {
    fn count(&self, text: &str) -> u32;
}
```

`budget_tokens` 等於模型上下文長度減去保留給輸出的長度。`recent_messages` 從最新往回放，以整則為單位；系統提示與新訊息一定保留，放不下時回報 `MessageTooLong`，不截斷。`heuristic` 刻意高估，中日韓文字每字算 2，其餘每 3 個位元組算 1。模型若有回傳實際用量，過程中兩者並列。

**模型的思考內容【提案】：** 沿用 v0.2，預設關閉。`reasoning_effort` 有設定時才放進請求；Ollama 以 `"none"` 關閉思考是否有效，已以 `qwen3:0.6b` 實測有效。模型仍然回傳思考內容時，畫面顯示「思考中」，內容存進過程。第一個思考片段也算第一個字，不會誤判逾時。

### 5.3 草案介面（方向，不進程式碼）

```rust
trait MemoryStore  { async fn recall(query, limit) -> Vec<Memory>; async fn remember(memory); async fn forget(id); }
trait Tool         { fn spec() -> ToolSpec; fn risk() -> Risk; async fn call(args, cancel) -> ToolOutput; }
trait SpeechToText { async fn transcribe(audio_stream) -> Stream<Transcript>; }
trait TextToSpeech { async fn synthesize(text, voice) -> Stream<AudioChunk>; }
```
```ts
interface AvatarRenderer { mount(el: HTMLElement): void; setState(s: AgentState): void; dispose(): void }
```

工具會牽動 `ModelRequest` 與 `ModelEvent`（工具定義、工具呼叫），屆時一起擴充。

### 5.4 設定

```toml
[server]
listen = "127.0.0.1:25654"

[model]
kind = "openai_compatible"
base_url = "http://127.0.0.1:11434/v1"
model = "qwen3.5:9b"
api_key_env = "LOKI_MODEL_API_KEY"   # optional
context_tokens = 32768
max_output_tokens = 2048
temperature = 0.6
reasoning_effort = "none"            # optional; omitted from requests when unset
connect_timeout_seconds = 10
first_token_timeout_seconds = 180
idle_timeout_seconds = 30

[context]
kind = "recent_messages"
token_counter = "heuristic"
```

設定檔放在各系統的應用程式資料目錄，首次啟動自動建立；`--data-dir` 可指定其他資料夾。首次啟動使用 `scripted`。App 的設定可以更換模型，只改寫 `[model]` 這一段，其餘內容與註解保留。【提案】

設定檔不存金鑰，只存環境變數名稱。從 Finder 或開始選單開啟 App 時通常讀不到終端機的環境變數，因此也讀取設定檔旁的 `.env`。

Ollama 的 `/v1` 不接受每次請求指定上下文長度，須在 Ollama 端設為 32K；`context_tokens` 只用來控制 Loki 送出的長度。

### 5.5 模擬模型

`kind = "scripted"`，讀取一份腳本，依新訊息是否包含 `match` 文字選擇第一個符合的回覆，沒有符合時使用預設回覆：

```toml
[[reply]]
match = "慢"
text = "這是一段慢慢出現的回覆。"
first_token_ms = 2000
delta_ms = 80

[[reply]]
match = "斷線"
text = "說到一半"
fail = "interrupted"   # unreachable | unauthorized | rate_limited | timed_out | rejected | invalid_response | interrupted
```

`scripted` 驗證流程與介面。`openai_compatible` 另以本機假 HTTP 伺服器測試真正的串流格式。

## 6. 對話流程

一次問答稱為一個 turn。

```
queued → building_context → calling_model → streaming → completed
                    任一階段 ───────────────→ failed | cancelled
```

1. App 送出 `turn.start`，附上自行產生的 `turn_id`。重送相同 `turn_id` 不會產生第二則訊息。
2. 主機在同一次交易中存入使用者訊息與 turn，再回報已接受。
3. 組成提示、呼叫模型，將文字片段即時送給所有開著該對話的裝置。
4. 串流期間每秒將已收到的文字存進資料庫。結束時在同一次交易中存入完整回覆、最終狀態與用量。
5. 失敗、停止或主機當掉時，保留已存的文字並標示未完成；主機當掉最多遺失最後約一秒。未完成的回覆不放進之後的提示，對應的使用者訊息仍會放入。

- 同一對話一次只處理一個 turn，其餘依序排隊；不同對話可以同時進行。
- 每個 turn 在對話內有遞增的 `position`，順序以它為準，不看時間。組成提示時只取 `position` 較小的 turn，因此排在後面的訊息不會提早出現在提示裡。
- 不自動重試。只有對話中最後一個、且狀態為 `failed` 或 `cancelled` 的 turn 可以重試。【提案】重試建立新的 turn，沿用原本的使用者訊息與 `position`，畫面顯示最新一次的回覆，之前的過程仍可查看。較早的 turn 若要再問，重新送出訊息即可。
- 主機啟動時，把上次沒跑完的 turn 標為 `failed`，原因是主機中斷。
- App 斷線不會中止 turn；重新連線後取得目前內容並繼續接收。

個性沿用 v0.2 的系統提示，移到可編輯的 `personality.md`。原文「目前只有聊天能力，記憶之後加入」改為符合新版的描述。

## 7. 過程紀錄

每個 turn 有一串依序編號的步驟，存進資料庫，也即時送到 App。

| 步驟 | 內容 |
|---|---|
| `received` | 來源裝置、時間 |
| `context_built` | 放入與省略的則數、估計 tokens |
| `model_called` | 插槽名稱、模型、網址、實際送出的請求內容（含完整提示與參數） |
| `first_token` | 等待時間，是否為思考內容 |
| `completed` | 結束原因、實際用量、總時間、完整回覆、思考內容 |
| `failed`／`cancelled` | 發生的階段、錯誤類型、伺服器回傳內容 |

- 「原始回應」指組合後的完整文字、結束原因與用量；錯誤時是伺服器回傳內容，最多 64 KB。不逐一保存網路封包。
- 金鑰、`Authorization` 標頭與裝置權杖一律不寫入。
- 過程隨對話保存，刪除對話時一併刪除。【提案】不設自動到期。
- 主機另寫一般執行紀錄檔，預設不含對話內容。

## 8. 資料

```
conversations  id, title, created_at, updated_at
messages       id, conversation_id, turn_id, role, content, complete, created_at
turns          id, conversation_id, position, attempt, user_message_id, retry_of, device_id, status, error, usage, started_at, finished_at
trace_steps    turn_id, seq, kind, elapsed_ms, payload_json
devices        id, name, token_hash, created_at, last_seen_at, revoked_at
```

`(conversation_id, position, attempt)` 不得重複。平時只有主機開啟資料庫；`loki-server device` 指令例外，會短暫寫入 `devices`。使用 WAL、外鍵與程式內建的 migration。ID 採 UUIDv7。標題取第一則訊息的開頭。

## 9. 主機與 App 的介面

WebSocket `/v1/ws` 傳送 JSON，每則包含 `v`（版本，現為 1）、`type`、`data`，需要回覆的另有 `request_id`。版本不符時，主機說明原因後關閉連線。

- **App → 主機：** `hello`、`conversation.list`、`conversation.open`、`conversation.create`、`conversation.delete`、`turn.start`、`turn.cancel`、`turn.retry`、`turn.trace`、`status.get`、`device.add`、`device.list`、`device.revoke`
- **主機 → App：** `welcome`、`conversation.snapshot`、`conversation.changed`、`turn.status`、`turn.delta`、`turn.step`、`status`、`error`

`turn.delta` 帶遞增的 `offset`。App 發現缺漏時重新開啟對話取得完整內容。HTTP 只有 `GET /health`，不含對話資料。

TypeScript 型別由 `crates/protocol` 產生，不手寫第二份。

## 10. 連線與安全

- 預設只監聽本機。獨立主機要給區網使用時，須在設定檔明確改 `listen`；內建主機則由 App 設定開啟。
- 遠端裝置加入：在內建主機的 App 設定中按「新增裝置」，或在獨立主機執行 `loki-server device add <名稱>`。隨機權杖只顯示一次，貼進另一台的 App。資料庫只存雜湊。停用後，既有連線在 15 秒內中斷。
- `device.*` 訊息只接受內建主機自己的 App，遠端裝置不能新增或停用裝置。
- 內建模式每次啟動產生臨時權杖，由 App 自己使用。
- App 將遠端權杖存在系統鑰匙圈。
- 所有 WebSocket 連線都要驗證，並檢查 `Origin`。
- 第一版沒有 TLS，區網上的內容未加密，只適合可信任的區網。

## 11. 畫面

```
┌ 對話 ────────┬───────────────────────────────────────┐
│ ＋ 新對話    │ 你：明天提醒我什麼？                  │
│ 報告與行程   │ Loki：你說過要交報告。                │
│ 週末計畫     │  ▾ 過程                      1.84 秒  │
│              │    收到訊息  mac-mini          0.00   │
│              │    讀取對話  12 則             0.01   │
│              │    呼叫模型  qwen3.5:9b        0.02   │
│              │    第一個字                    0.61   │
│ 主機：本機   │    [完整提示] [原始回應]              │
│ 模型：正常   │ [輸入訊息…                    送出 ]  │
└──────────────┴───────────────────────────────────────┘
```

上圖是最初的草圖。實際畫面把過程放在右側面板，左側以一條時間線貫穿對話：每則訊息是一個節點，失敗或停止的嘗試是岔出去的分支，黃點標示現在。失敗原因直接顯示在對話中，過程由使用者點開。

視覺依循 Openfield 的 App 規格，黃色在每個畫面只出現一次。

介面也能在一般瀏覽器開啟，此時只能連到另一台主機，且該來源須列入 `server.allowed_origins`。

## 12. 測試與驗收

- **契約測試：** 每個穩定插槽一組，所有實作共用。
- **流程測試：** 以 `scripted` 覆蓋成功、每一種錯誤、停止、排隊、重送與重新啟動。
- **協定測試：** 真實 WebSocket 加暫存資料庫。
- **畫面測試：** Vitest。實際 App 以人工逐項檢查。
- 目標覆蓋率 80%，CI 在 macOS 與 Windows 執行：PR 與推送到 `main` 時。

驗收：
1. 新電腦不裝 Ollama，以模擬模型完成一次對話。
2. 說一件事，下一則訊息問得到；重新啟動後仍問得到（接真實模型測）。
3. 從第二台裝置開啟同一段對話並接續。
4. 關掉模型服務後送出訊息，過程指出停在哪一步與原因。
5. 只改設定檔，就能在模擬模型、Ollama 與其他相容服務之間切換。
6. 在資料庫、過程與紀錄檔中搜尋不到金鑰或權杖。

## 13. 實作順序

1. `protocol`、插槽介面、契約測試
2. `scripted` 與對話流程
3. SQLite 與過程紀錄
4. `openai_compatible`
5. `server` 與裝置驗證
6. Tauri App
7. 驗收，移除舊程式

## 14. 留給實作者

函式庫選擇、檔案切分、SQL 索引、內部錯誤型別、畫面元件。採用 Tauri 2 穩定版，不用 3.0 alpha。

## 15. 後來加上的部分

| 部分 | 決定 |
|---|---|
| 工具 | 每次要用時才問，等待答案不佔用模型。用過工具的回答不進記憶，因為時間與網頁會過期 |
| 記憶 | 使用者交代的事排在舊對話之前，20 則以內每次都帶上，搜尋服務停擺時也在。一句舊的「我不知道」不能蓋過答案 |
| 主題 | 一個資料夾，內容一律當成別人給的：檢查長度、顏色、路徑，不跟隨連結。讀不懂的 `personality.md` 會報錯，不會被取代 |
| 桌面角色 | 獨立的透明視窗，以腳底為準。沒有對話框時視窗縮小，不擋住後面的程式 |
| 語音（`Speaker`） | llama.cpp 與 VoxCPM2：Windows 有現成的執行檔，不需要 Python。模型偶爾會停不下來，所以依字數限制長度，超過就換種子重做，最多三次 |
| 看螢幕（`Onlooker`） | 由 App 計時與截圖，主機不參與。模型先打 0 到 10 分，7 分以上才說話：小模型總有話說，但分得出錯誤與空白頁。使用者同意的是某一個服務，換了就要重新開啟 |
| 執行指令 | 使用者同意、審查模型沒有反對，才會執行。審查模型看不到對話，只看指令、資料夾、原因與使用者說過的話，看不懂的答覆當作要問。15 分鐘的同意只對熟悉指令清單有效：找危險字眼一定有漏，清單漏掉的只會多問一次。模型換了、題目或規則改了，就要重新測試 |
| 做夢 | 模型只提建議，每項都由程式核對：新記憶必須逐字引用使用者的一句話，數字不能憑空出現，像密碼的一律不收。儲存時佔住對話的鎖，所以新訊息不是在全部更改之前，就是在之後。被取代的記憶只是收起來，復原後兩則不會再被合併 |
| 回覆裡的照片 | 模型不能寫網址，因為網址本身就能把資料帶出去。它只能寫同一段對話讀過的網頁列出的代號，或開放資料夾裡的完整路徑，主機查不到就不顯示。清單一律由主機寫在最後，網頁自己寫的不算。仍會洩漏的是選了清單中的哪幾張，每讀一頁最多十二張。主機縮小並重新編碼後才交給 App，位置等拍攝資訊會去掉 |
| 網站圖示 | App 只說網站名稱，主機在同一段對話裡找到讀過的那個網站，才抓它的圖示。沒讀過的網站顯示地球圖案，所以模型編一個網址也不會有連線。圖示同樣由主機重新編碼，SVG 不支援 |
| 回覆裡的元件 | 每一種都逐欄檢查，壞掉的那一行不顯示，其他照常。說明分成基本與進階兩份，依模型的容量給 |
