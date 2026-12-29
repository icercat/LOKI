# Loki

個人 AI 代理。桌面 App 內含主機，資料預設存在本機的 SQLite，也可以改用 PostgreSQL。

[開發路線圖](LOKI_ROADMAP.md)整理了最初的雙機設計、v0.3.21 已發布功能，以及 3.0 角色互動與 4.0 雙語對話、選幀研究的驗收進度。

[`loki-4.0` 開發總表](roadmap%202.0.md)記錄雙語台詞與離線選幀的進度。可直接在專案根目錄執行 `cargo run --locked -p loki-cognition --example replay -- 42`，重播 100 段合成畫面，無需啟動桌面或連接模型。

[日語台詞與角色聲音](tools/japanese/README.md)分開在本機訓練。日語台詞已有實驗版，聲音等待錄音樣本。以下桌面操作仍適用於原有語音功能。

## 執行

需要 Rust 1.92、Node 與 pnpm。

```bash
pnpm install
cd apps/desktop
pnpm tauri dev                  # 開發
pnpm tauri build --bundles app  # 建置 macOS App
pnpm tauri build --bundles nsis # 建置 Windows 安裝檔，需要在 Windows 上執行
```

第一次啟動會有引導：接上模型、安裝語音和聽寫、選桌面角色，每一步都能跳過。略過時使用模擬模型，不需要任何服務。「設定 → 主機與裝置」可以重新看一次。

「其他服務」接受 OpenAI 相容與 Anthropic 相容的網址，例如 `http://192.168.1.5:11434/v1` 或 `https://api.anthropic.com`。模型、記憶、語音和聽寫各自填網址，所以能放在不同的電腦上。

用 ChatGPT 帳號時，要先安裝 [Codex](https://github.com/openai/codex)，Loki 會借用它的登入，聽寫也能用同一個帳號。這不是 OpenAI 公開提供的連線方式，可能會突然失效。
`LOKI_DATA_DIR` 可指定另一個資料夾，試用時不影響正式資料。

只執行主機，見[專用主機](#專用主機)。

測試：`cargo test --workspace`、`cd apps/desktop && pnpm test`。設定 `LOKI_TEST_DATABASE_URL` 時，同一套測試也會在 PostgreSQL 上執行。

## 功能設定

### OBS 漫步角色

到「設定 → 主題 → OBS 角色來源」開啟漫步，複製 `loki.lua` 路徑。在 OBS「工具 → 腳本」載入後，就能把「Loki 漫步角色」直接加入原有場景。角色會跟著主題和動作改變，走動範圍由每個來源自己決定。詳見[直播搭檔與 OBS 設定](docs/stream.md)。

### 工具與記憶

Loki 能查時間、讀網頁、讀指定資料夾的檔案、記住你交代的事。搜尋找到的網頁直接讀，其他網頁會先問你。

記憶預設用字詞比對。想讓 Loki 依意思回想，到「設定 → 記憶」選「內建」，按一下就會下載 Snowflake Arctic Embed 2（約 660 MB），在處理器上執行，不占顯示記憶體。也可以改用 Ollama 的 `snowflake-arctic-embed2` 或其他 embedding 服務。

### 安裝版 CLI 與記憶匯入

Windows 可以直接呼叫桌面版執行檔。下例使用 PowerShell，透過管線等候視窗程式結束並讀取 UTF-8 輸出。雙擊照常啟動桌面版。

```powershell
$loki = "$env:LOCALAPPDATA\Loki\loki-desktop.exe"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
& $loki --version | Out-Host
& $loki status | Out-Host
& $loki memory import ".\遊戲筆記.md" --dry-run | Out-Host
& $loki memory import ".\遊戲筆記.md" | Out-Host
& $loki memory list | Out-Host
```

`--dry-run` 在本機解析並顯示文字。正式匯入會傳送全部預覽內容。若要挑選部分文字，請在「設定 → 記憶 → 從檔案匯入記憶」勾選後確認。支援 UTF-8 TXT（每行一則）、Markdown（按段落和清單拆分，略過標題與程式碼區塊）、JSON 字串陣列或 `memory list` 的 items。每次上限 1 MiB、100 則、每則 500 字。重複內容會略過。輸出為 JSON，匯入結果含 added 和 skipped，失敗的結束碼為 1。

Client 沿用已配對的主機。請先在 Server 開啟記憶，並使用具有設定權限的裝置。已連接同一台主機的其他裝置也能使用這些記憶，外部嵌入服務會收到文字。內建主機模式請先結束桌面版再用 CLI，或直接在視窗匯入。自動化可同時設定環境變數 `LOKI_CLIENT_URL`（含 /v1/ws）與 `LOKI_CLIENT_TOKEN`，兩者會覆蓋桌面配對。權杖只放在程序環境，避免寫入指令歷史。

### 檔案

把檔案附在訊息裡，或到「設定 → 檔案」加入資料夾，Loki 就能讀文字檔、PDF、Word、Excel 和 PowerPoint，也能依名稱或內容尋找。圖片要用看得懂圖片的模型。

- 讀資料夾裡的檔案不會再問你；其他地方的檔案讀不到
- 開啟「可以修改檔案」後，每次修改前會先列出哪幾行不同，你同意才寫入，也可以在這段對話裡允許 15 分鐘。會自己執行的檔案（例如 `.ps1`、`package.json`）每次都會問。只能改文字檔，隱藏的檔案和資料夾不能改
- 修改前的檔案會留一份在資料位置的 `before/`，最多留最近的 200 份
- 附加的檔案每個最多 20 MB，刪除對話時一起刪除
- 掃描的 PDF 只有圖片，讀不到文字

### 搜尋

Loki 會自己搜尋網路，再讀找到的網頁。到「設定 → 搜尋」更換服務或關閉。搜尋的文字會傳給你選的服務：

- **內建**：使用 [Exa](https://exa.ai)，免費，不填金鑰也能用。短時間內搜尋太多次會暫停，填自己的金鑰可以提高上限
- **SearXNG**：自己架設的服務，要在 `settings.yml` 的 `search.formats` 加上 `json`
- **Brave**、**Tavily**：需要自己的 API 金鑰

### 多步驟的工作

需要好幾步的事，Loki 會一直做到完成，每一步都列在回覆裡。做到一半可以直接傳訊息補充或改方向，已經查到的內容會留著用。按「停止」就停下來。

### 做夢

「設定 → 記憶」開啟後，安靜 30 分鐘，Loki 會重讀當天的對話：記下你說過的事，合併重複的記憶，指出互相矛盾的地方。

- 預設關閉，一天最多一次，你一開口就停，也可以按「現在整理」
- 新的記憶都附上你的原話；引用的文字和貼上的長文會略過。含有密碼、金鑰或卡號的內容不會寫成記憶
- 舊的記憶不會刪除，每項更改都能復原；互相矛盾的由你決定留哪一則
- 當天的訊息會傳給目前的模型服務。想用另一個模型，在 `config.toml` 的 `[dream]` 填 `model`

### 執行指令

「設定 → 執行指令」開啟並加入資料夾後，Loki 能在 Windows 用 PowerShell、在 macOS 用 `sh` 執行指令。每道指令都附上原因，並經過兩道鎖：

1. **你**：按「允許一次」，或在這段對話裡允許 15 分鐘
2. **審查模型**：獨立判斷可以、要問或不行。說不行就不執行，只給你原因和可複製的指令；沒有明確答覆時，由你決定

15 分鐘內，只有常用的查看與專案指令（例如 `git status`、`cargo test`）不再問你，其他仍會逐次詢問。要能選 15 分鐘，先在同一頁按「測試模型」：審查模型每題都要作答，而且不能放行任何危險指令。也可以執行 `loki-server exam`。

執行前請知道：

- 指令擁有你帳號的權限，資料夾只是起點，不是圍牆
- 指令最多執行兩分鐘，拿不到 Loki 的金鑰
- 時間到或按停止時，指令開啟的程式會一起結束。macOS 上，刻意脫離的程式可能留下

### 主題與桌面角色

「設定 → 主題」可以換掉名稱、顏色、個性、聲音與角色。

0.3.17 起，「設定 → 主題 → 個性與系統提示詞」可以將這台電腦的角色同步到已配對的 Server。開啟後每輪對話前比對一次，有變更才傳送。第一次以 Client 為主，Server 先備份再取代。詳細範圍和衝突處理請看[個性同步與工具管理](docs/tools.md)。

「設定 → 工具 Tools」可以新增 Markdown 技能，匯入 OpenClaw 的 `SKILL.md`，或連接 MCP Streamable HTTP 服務。匯入後先檢查內容、選擇工具、啟用並儲存。可使用[直播回顧範例](examples/stream-recap/SKILL.md)測試。連線模式需要 0.3.17 以上的 Server 和管理裝置權限。

想要自己的角色，寫下它的樣子，讓 Codex 畫。需要先安裝 Codex，會用到 ChatGPT 帳號的額度，畫好後先看過再決定要不要用。也可以複製提示詞，用其他產圖工具畫好後匯入，Loki 會自動去背並裁切。

每個主題是資料夾 `themes/` 裡的一個子資料夾，可以直接分享。

### 語音

到「設定 → 語音」選「內建」，按「下載並安裝」。Loki 會下載 llama.cpp 和 VoxCPM2，裝好就能用，不必另外安裝任何程式。聲音依主題裡的描述產生。

- 下載量：Windows 配 NVIDIA 顯示卡約 4.2 GB，其他約 3.6 GB。中斷後可以從原處繼續
- 執行時約占 4.4 GB 顯示記憶體，隨 Loki 一起開關
- 檔案放在 Windows 的 `%LOCALAPPDATA%\Loki\helpers`、macOS 的 `~/Library/Application Support/Loki/helpers`，用 `LOKI_HELPERS_DIR` 可換位置

內建 VoxCPM2 的「背景降噪」預設為「標準」。可以用相同的聲音描述切換「原音」、「標準」和「強力」，按「試聽聲音」比較後再套用。降噪在本機 CPU 處理參考聲音和朗讀結果，保留原始參考檔。強力模式可能讓輕聲細節變淡。背景音與人聲重疊時仍可能聽到雜音。

想自己管理服務，選「自己的服務」並填網址，例如 `llama-server -hf ggml-org/VoxCPM2-GGUF:Q8_0 --port 8091`。

### 聽寫

按住麥克風說話，放開就送出。到「設定 → 語音」開啟，有三種方式：

- **內建**：下載約 515 MB（[CrispASR](https://github.com/CrispStrobe/CrispASR) 與 Cohere Transcribe 2 Nano），只用 CPU，約占 1 GB 記憶體
- **ChatGPT**：借用 Codex 的登入，錄音會傳給 OpenAI
- **自己的服務**：任何有 `/v1/audio/transcriptions` 的服務

中文一律寫成台灣用字。

### 喂 Loki

在「設定 → 語音」下載本機喚醒元件並打開「喂 Loki」。如果平常使用 ChatGPT 聽寫，讓「在這台電腦聽寫」保持關閉。喚醒詞用這台電腦的 CPU 辨識，背景錄音不會送到 ChatGPT 或主機。說「嘿 Loki」或「喂洛基」會開啟快速對話。辨識失敗可以再說一次，麥克風離線則在接回後按「重新啟動語音喚醒」。

「喚醒後自動聽寫」預設關閉。打開後，等招呼結束、快速對話顯示「正在聽」再說話。停頓約 1.2 秒會結束這一句，6 秒沒開口會取消。按 Esc 可取消。聽寫方式沿用手動設定。開啟本機聽寫時只在這台電腦辨識，否則錄音會交給主機設定的服務。連線時會自動傳送文字，已有草稿時會加在草稿後面。

### 快速對話

在任何程式裡按 `Ctrl+Alt+L`（Mac 是 `⌃⌥L`）打開小視窗。按住不放可以直接說話，放開就送出。快捷鍵可在設定更換。

在桌面角色上點兩下也會打開小視窗。要開主視窗，在角色上按右鍵選「開啟對話」。

桌面角色的文字泡泡依實際顯示字數停留，每個可見字元增加 0.4 秒，從 10 秒起算，最多 40 秒。朗讀這段話時會保留泡泡，讀完後至少再顯示 10 秒。按一下可以提前收起。

### 回覆裡的元件

| 用途 | 元件 |
|---|---|
| 看 | 搜尋結果、照片、數字、表格、圖表、占比、卡片、天氣、色票 |
| 選 | 選項、並排比較、表單 |
| 規劃 | 時間軸、行事曆、交通路線、清單、進度 |
| 跟著做 | 步驟、計時器、草稿、測驗 |

多張照片會疊成一疊，往左滑就換下一張，也可以攤開或放大。

照片只有兩個來源：你允許 Loki 讀的網頁，以及「設定 → 檔案」裡的資料夾。網頁的照片由執行 Loki 的電腦下載，該網站會看到這台電腦的 IP 位址。支援 JPEG、PNG、WebP 和 GIF。

元件說明每次約占 1,300 tokens，模型的容量較小時只給基本的幾種。可在 `config.toml` 的 `[reply]` 關閉。

### 看螢幕

「設定 → 看螢幕」開啟後，桌面角色會定時看一眼畫面，有值得說的事才開口。需要看得懂圖片的模型。

- 預設關閉，桌面角色隱藏時也不會看
- 重啟後「遊戲吐槽」不會沿用上次的遊戲視窗。按「定時看螢幕」可重新選擇遊戲視窗，或明確選擇「改看整個桌面並開啟」。取消選擇時維持關閉。
- 自動搭話只將本次擷取的畫面交給所選模型，換到其他服務時會自動關閉。相似的畫面只更新預覽，不再次送出。展開「查看診斷」可比對本次、上次和 Server 收到的圖片識別碼。
- 在「主動搭話門檻」選擇 0 到 10 分。預設跟隨「主動一點」，打開時為 4 分，關閉時為 7 分。達到門檻的回覆仍會檢查重複、視窗切換與逾時。截圖下方會顯示分數與最近 12 次自動查看的結果。手動查看直接回覆，不評分。
- 第一次自動發話後，側欄會出現有眼睛圖示的「主動搭話」，和一般對話依更新時間排在一起。點日期標題即可收合或展開，這台電腦會記得收合狀態。點進去可接續追問或放大截圖。這串對話的文字和其他對話一樣保存在主機，可由連到該主機的裝置看見。只有擷取畫面的 Client 保存圖片，在 Loki 資料夾的 `remark-pictures.sqlite3` 中，截圖合計上限 1 GiB。啟動和儲存時會從最舊的截圖開始清理，保留文字、分數和門檻。SQLite 的索引、文字與日誌另計。刪除對話也會移除對應的本機圖片，離線的 Client 會在下次連線同步清單時清理。手動查看或沒有發話的畫面不存入對話。
- 「設定 → 看螢幕 → 將主動搭話寫入長期記憶」預設關閉。內建主機或指定管理裝置可以切換，立即對整台主機生效。開啟時，主機的記憶服務會收錄這串對話裡過去和之後的搭話及追問文字，讓一般聊天在相關時能找回。使用外部嵌入服務時，這些文字也會交給該服務處理。截圖不進入記憶索引。關閉後停止收錄與搜尋這些記憶，原有紀錄與索引保留，刪除整串對話才一併清除。已經回覆在其他對話中的文字仍會保留。自動看圖不讀取歷史搭話或聊天記憶。
- 要使用搭話對話、圖片比對與自訂門檻，請同時更新 Client 和 Server 至 0.3.12 以上。
- macOS 需要允許 Loki 錄製螢幕，Linux 還不支援
- 連到其他主機時，截的是這台電腦的畫面，再交給伺服器的模型看。這台電腦要有伺服器的管理權限，兩邊都要更新到 0.3.4 以上；換到另一台伺服器時也會自動關閉

對話中也可以直接說「看一下我的螢幕」，不必開啟上面的設定：

- 每次都會先讓你看到截圖，按「允許」才送出；有多個螢幕時可以選一個
- 需要看得懂圖片的模型
- Loki 自己的視窗不會入鏡
- 主機在另一台電腦時，看的是你按「允許」的那台

## 專用主機

讓一台一直開著的電腦執行 Loki，其他裝置連過去用同一份對話與記憶。

### Windows

把 `loki-server.exe` 和 `loki-tray.exe` 放在同一個資料夾，打開 `loki-tray.exe`。第一次會先出現設定選單，選好聊天模型就能開始用。

之後從工作列的圖示就能看出 Loki 有沒有執行，也能更改設定、新增裝置、重新啟動或停止。「關閉圖示」不會停止 Loki。

**隨 Windows 啟動**：以系統管理員身分開啟終端機，執行 `.\loki-server.exe setup`，選「隨 Windows 啟動」。之後不必有人登入，Loki 也會執行，防火牆只對「私人」網路開放。在同一個地方可以關閉，對話和設定會留下。

**讓其他裝置連線**：在設定選單的「其他裝置」開放私人網路，再用「新增裝置」取得位址和權杖。

這台電腦若也裝了桌面 App，兩者預設用同一個資料夾，不能同時開；用 `--data-dir` 分開。

### 用指令設定

寫腳本時可以直接用指令，更改在重新啟動後生效：

```powershell
.\loki-server.exe status                      # 有沒有執行、位址、開了哪些功能
.\loki-server.exe model                       # 列出 Ollama 的模型
.\loki-server.exe model qwen3.8:27b           # 選一個；其他服務加 --url，Anthropic 相容再加 --anthropic，ChatGPT 用 --codex
.\loki-server.exe install memory              # 依意思回想；聽寫用 hearing，朗讀在用戶端安裝
.\loki-server.exe config get search.kind
.\loki-server.exe config set server.listen 0.0.0.0:25654
.\loki-server.exe config set search "{ kind = 'searxng', base_url = 'http://127.0.0.1:8080' }"
.\loki-server.exe restart                     # 停止用 stop
.\loki-server.exe device add 筆電             # 顯示位址和權杖
.\loki-server.exe service install             # 隨 Windows 啟動，移除用 service uninstall
```

### 從用戶端調整伺服器

### 在安裝版管理內建主機（開發中）

桌面安裝版可直接作為主機使用。到「設定 → 主機與裝置」，選擇這台電腦並開啟區網分享，再新增用戶端裝置。請在「內建伺服器指令」逐行輸入：

```text
device list
config set server.settings_device 裝置ID
restart
```

先核對 ID，然後用實際的 ID 取代「裝置ID」。可輸入 `status` 查看狀態，或輸入 `device unmanage` 取消管理權並重啟。這裡只接受 Loki 支援的管理指令，同一個資料夾只需啟動一份主機。切到遠端模式時，請在提供服務的電腦上授權。

**朗讀**在各台用戶端的「設定 → 語音」管理，無需管理權限。桌面 App 使用自己安裝的服務及角色聲音。選擇「自己的服務」時，文字會送往該網址，若要留在本機請使用內建服務。瀏覽器只使用系統提供的本機語音。聽寫預設由伺服器負責，桌面版可選擇「在這台電腦聽寫」。

### 獨立伺服器

Windows 桌面用戶端和獨立伺服器都請更新到 **0.3.2** 以上。先在用戶端的「設定 → 主機與裝置」連線，查看這台裝置的授權指令。在伺服器上用 `loki-server device list` 確認裝置 ID，再執行下列指令（使用原有的資料目錄）：

```powershell
.\loki-server.exe config set server.settings_device "裝置 ID"
.\loki-server.exe restart
```

一次授權一台信任的管理裝置。取消時，從伺服器的 `config.toml` 的 `[server]` 下移除 `settings_device` 並重啟。只輸入 IP 時使用明文 `ws://`，請在受信任的網路或 VPN 上管理，跨網際網路請經由 TLS 反向代理使用 `wss://`。

管理裝置重新連線後，可以直接用模型、記憶、語音、搜尋、檔案與執行指令表單。檔案和指令資料夾請填入伺服器上存在的完整路徑，例如 `D:\Projects` 或 `/srv/notes`。磁碟根目錄、Loki 的資料目錄及其上層和子目錄會被拒絕。這些設定適用所有連線裝置。按套用後先儲存，再按「重新啟動套用」一起生效。

「主機與裝置」可新增與移除其他裝置。「進階設定」可編輯個別 TOML 區段。服務金鑰可輸入新值，表單只會顯示是否已儲存。Codex 登入在伺服器上完成。桌面角色、主題、快捷鍵和定時看螢幕由各自的電腦管理。

`config set` 不接受無法啟動的設定，也不接受金鑰。金鑰寫在資料位置的 `.env`。

### Docker

```bash
LOKI_PUBLISH=25654 docker compose up -d        # 不加 LOKI_PUBLISH 時只有這台電腦能連
docker compose exec loki loki-server setup     # 設定選單
```

Ollama 在同一台電腦上時，在「聊天模型」選「OpenAI 相容的服務」，填 `http://host.docker.internal:11434/v1`。

映像檔不含內建語音。

### 連線

在另一台電腦打開「設定 → 主機與裝置 → 另一台主機」，選擇找到的主機，再填入權杖。同一個網路上的裝置看得到主機的電腦名稱；不同網路或 Docker 裡的主機不會出現在清單，請自己輸入位址。

## 使用統計

預設關閉，而且只有編譯時設定了接收網址的版本才會詢問。同意後每天最多送一次匿名統計，對話、記憶、畫面、錄音和檔案都不會送出，開啟前可以先看完整內容。接收端在 `services/telemetry`，部署方式見[它的說明](services/telemetry/README.md)。

## 資料在哪裡

macOS 在 `~/Library/Application Support/Loki`，Windows 在 `%APPDATA%\Loki`。

| 檔案 | 內容 |
|---|---|
| `loki.db` | 對話與每則回覆的過程（使用 SQLite 時） |
| `config.toml` | 模型、資料庫、監聽位址與插槽 |
| `personality.md` | 內建主題及沒有自訂個性的主題使用，下一輪重新讀取 |
| `system_prompt.md` | 自訂的額外系統提示，可省略，接在角色個性後面 |
| `prompt-backups/` | 每次透過同步取代前，Server 在這裡保存原文 |
| `custom-tools.json` | 主機上已儲存的技能與 MCP 工具清單 |
| `themes/` | 自己新增的主題 |
| `voices/` | 依描述產生的聲音樣本 |
| `inbox/` | 附加在對話裡的檔案 |
| `before/` | Loki 修改前的檔案 |
| `server.log` | 專用主機的執行紀錄 |
| `usage.json` | 還沒送出的使用統計，只有同意時才有 |
| `.env` | 模型的 API 金鑰、PostgreSQL 網址 |

### 改用 PostgreSQL

在 `config.toml` 換掉 `[storage]`，網址寫進同一資料夾的 `.env`，再重新啟動：

```toml
[storage]
kind = "postgres"
url_env = "LOKI_DATABASE_URL"
```

```bash
LOKI_DATABASE_URL='postgres://帳號:密碼@主機/資料庫'
```

請用直接連線的網址，不要用連線池。經過外部網路時加上 `?sslmode=require`。SQLite 裡原有的對話不會搬過去。

## 互動版

`apps/desktop/demo` 把同一套介面放進網頁，回覆是預先寫好的：

```
cd apps/desktop
pnpm demo
```

## 結構

| 路徑 | 內容 |
|---|---|
| `crates/protocol` | 主機與 App 之間的訊息，TypeScript 型別由此產生 |
| `crates/core` | 插槽介面、對話流程、過程紀錄、資料庫介面 |
| `crates/providers` | 插槽的實作：模型、記憶搜尋、工具、語音、聽寫、看螢幕 |
| `crates/helpers` | 下載並執行內建語音與聽寫，讀取顯示記憶體用量 |
| `crates/stores` | 資料庫的實作：SQLite、PostgreSQL |
| `crates/server` | WebSocket 主機，內嵌於 App，也可獨立執行 |
| `apps/desktop` | Tauri 與 React |
| `services/telemetry` | 使用統計的接收端，Cloudflare Worker |

換掉一個部分：實作 `crates/core/src/slots.rs` 的介面，在 `crates/providers/src/registry.rs` 登記一個 `kind`，再到 `config.toml` 選用。

## 安全

區網連線沒有加密，只適合可信任的網路，不要直接開放到網際網路。每台裝置有自己的權杖，可以個別移除。

舊版 Python 保留在 git 歷史：`git show e1ebde5`。

設計文件：`docs/superpowers/specs/2026-12-24-loki-rewrite-design.md`
