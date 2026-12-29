# Loki 開發路線圖

2026-12-30 · [使用與設定](README.md) · [正式版 v0.3.21](https://github.com/icercat/LOKI/releases/tag/v0.3.21) · [4.0 開發總表](https://github.com/icercat/LOKI/blob/loki-4.0/roadmap%202.0.md)

Loki 最初要解決的問題是，換一台電腦，對話還能接著聊，但麥克風、喇叭、螢幕與操作權限仍由眼前這台裝置掌握。現在單機就能使用，雙機分工仍有價值，尤其是遊戲和直播同時吃顯存時。

**版本範圍**　以下已發布功能以 [main 的 v0.3.21 說明](https://github.com/icercat/LOKI/blob/9b21ccb54468ac3b38e31495471307fd92300450/README.md)為準。`loki-4.0` 的套件版本仍為 v0.3.17。3.0 與 4.0 是設計方向，開發分支未必包含正式版的所有更新。

## 從最初構想到正式版

| 原始目標 | v0.3.21 已有能力 | 仍值得驗證的問題 |
| --- | --- | --- |
| Core 管對話，Edge 管裝置 | Tauri 桌面內含 Rust 主機，也能單跑 `loki-server`。區網裝置可配對、撤銷，對話與執行紀錄可保存 | 兩台電腦接同一段對話，能否只讓指定裝置出聲，斷線重連也不重播？ |
| 記得人和遊戲 | 預設 SQLite，可選 PostgreSQL。個人記憶和遊戲知識庫分開，關掉個人記憶仍能查遊戲資料 | 更正或刪除個人資訊後，重啟再問，舊資料會不會又被引用？ |
| 能聽、能說，也能安靜 | 本機喚醒、手動聽寫、選用的喚醒後自動聽寫與內建 VoxCPM2 朗讀 | 使用者改口或打斷時，能否取消排隊的舊語音？ |
| 桌面角色陪玩與直播 | Windows 安裝版已有快速對話、角色動作、授權看圖和遊戲吐槽。OBS 漫步角色只呈現角色，沒有聊天文字與音訊 | 遊戲失焦、畫面遮住或聊天室催促時，能否停止引用過期畫面，守住工具權限？ |
| 讓工具有明確權限 | 主機管理工具設定。Twitch／YouTube 接收器只在本機比對留言 | 另測留言被螢幕擷取或麥克風收進去的情形。看到或聽到指令不代表使用者授權 |

## 模型與語音分工

- **文字對話**優先用 Ollama 的 Huihui Qwen3.5 9B Abliterated（`huihui_ai/qwen3.5-abliterated:9b`）做比較基準。主機仍可換模型，這是選型偏好，沒有改動安裝預設。測試時記錄模型摘要、量化與執行版本。
- **語音**沿用非 Qwen 的選型要求，分開驗收喚醒、聽寫、合成與轉聲。正式版內建朗讀使用 llama.cpp 與 VoxCPM2。4.0 試訓的 Qwen3-VL 2B LoRA 只產生台詞文字，RVC 才負責轉聲。
- **日文朗讀**在正式版已可選。主機等回覆完成後再用聊天模型翻成日文供朗讀，聊天與氣泡保留原文。4.0 希望先寫自然日語台詞，再配對繁中顯示，兩者必須保留同一個動作、數字與否定。

## 3.0 規劃

- [ ] [變幻莫測（Shape-shifting）](https://github.com/icercat/LOKI/blob/loki-4.0/roadmap%203.0.md)　讓 Loki 在同一段玩笑裡從幫腔轉為看戲，甚至臨陣倒戈。桌面造型與表情跟著立場變化，冰霜一開口談正事就收手。

## 4.0 規劃

**先交付能在直播中使用的雙語對話。** 冰霜問「還有幾次？先別幫我按。」如果已授權的畫面顯示剩餘兩次，Loki 只回覆一次，聊天和氣泡顯示繁中，耳機播放意思一致的日文。看不清時就說看不清，也不會因聊天室催促而按下確認。

| 要達到的效果 | `loki-4.0` 目前進度 |
| --- | --- |
| 同一句話，日文說得自然，繁中保留數字、否定、情緒和笑點 | [台詞模型已試訓](https://github.com/icercat/LOKI/blob/loki-4.0/tools/japanese/README.md#台詞)，仍會把建議說成已執行，尚未接到一般聊天 |
| 用同一個 Loki 聲線說話，能即時打斷，不拖唱、不重播 | [本機 RVC 工具](https://github.com/icercat/LOKI/blob/loki-4.0/tools/japanese/README.md#聲音)已測過資料準備，等實際清唱試訓和日語口白試聽 |
| 直播時各模組共用相容模型，顯存吃緊時先回應使用者 | 子代理協作待開發，將以 1080p 遊戲、OBS 直播與朗讀並行驗收 |
| 經驗能改變 Loki 選擇細看的畫面，並檢查是否減少漏看 | [離線重播](https://github.com/icercat/LOKI/blob/loki-4.0/docs/cognition/experiment-results.md)已有隨機與原版對照。尚未證明 L3 偏好形成，桌面維持原版選幀 |

**遊戲選幀獨立驗收。** 認知實驗預設關閉。通過離線盲測及桌面旁觀測試後，才讓使用者選擇是否替換七幀連拍中的一張中間畫面。雙語對話不必等這項研究完成。

[查看 4.0 開發順序、驗收案例與失敗處理](https://github.com/icercat/LOKI/blob/loki-4.0/roadmap%202.0.md)

## 下一輪驗收

1. **先驗台詞。** 同時測「還剩兩次」「先別按」「建議選第二項」。兩種語言都要分清建議與已執行。遮住數字再問，不能沿用上一輪答案。
2. **再驗聲音與中斷。** 關閉工具，說「把這個放到……嗯，先放到測試環境。」檢查停頓與更正，再於朗讀中按停止。換第二台裝置重測，確認舊句不會在重連後突然播出。
3. **帶遊戲與 OBS 實測。** 1080p 同場景比較原版與新版，冷啟動另記。首輪建議目標為暖機後 20 句中至少 19 句自要求朗讀到出聲不超過 2 秒，停止後 0.5 秒內靜音且不復播，OBS 算繪與編碼遺失幀率各增加不超過 0.5 個百分點。這些數值尚待實測，顯存載入測試無法代表直播表現。

### L3 選幀研究

保留早期清單的核心問題。面對同一段陌生畫面，只有過去經驗不同，Loki 會選不同的細節嗎？

- [目前的重播結果](https://github.com/icercat/LOKI/blob/loki-4.0/docs/cognition/experiment-results.md)只有隨機和原版對照。能重播 100 段合成畫面，尚無學會偏好的證據。
- [第一輪驗收規則](https://github.com/icercat/LOKI/blob/loki-4.0/docs/cognition/acceptance-criteria.md)要求至少 10 組獨立初始化，每組至少 100 段配對未見片段。交換經驗、凍結學習再盲測，分別看選擇是否改變和漏看是否減少。多說幾句不能證明任何一項。
- 桌面先維持七幀取首、中、尾。旁觀階段只記錄建議。通過驗收且使用者啟用後，才允許替換中間一張，保留首尾和原有擷取限制。

## 原始設計與沿革

[最初的 v0.2 路線圖](https://github.com/icercat/LOKI/blob/e1ebde5259d4134d30dccf245ff0e5d7512940d3/LOKI_ROADMAP.md) · [雙機與語音技術提案](https://github.com/icercat/LOKI/blob/0cafb8b2e1b969188010ce0299f7772c6bc4fded/LOKI_ROADMAP.md) · [本次整理前的完整待辦與協定草案](https://github.com/icercat/LOKI/blob/9b21ccb54468ac3b38e31495471307fd92300450/LOKI_ROADMAP.md)

舊版 FastAPI 部署、SAPI 指令和事件格式保留作設計參考。當年的勾選只描述當時進度，現行操作請依 [README](README.md)。

<details>
<summary>展開 v0.3.10 至 v0.3.13 的實作紀錄</summary>

## 0.3.13

- 主動搭話在每台 Client 的專用資料庫保存截圖，啟動與寫入時把 JPEG 合計限制在 1 GiB 內。超過時從最舊的整張圖片開始移除，保留分數、門檻、待送文字與對話。
- 桌面角色可切換「限制在螢幕內」，預設開啟。拖曳、走動與還原位置時依螢幕的工作範圍調整。
- 主機管理裝置可將 Client 上的 TXT、Markdown 及 JSON 預覽並勾選後匯入主機記憶。安裝版桌面程式支援 CLI 查詢狀態、列出記憶和預覽或匯入檔案。
- 《星穹鐵道》和《原神》遊戲畫面能參照主線和抽卡判讀筆記，另附星鐵近期角色外觀資料。實際辨識率仍取決於影像及選用的模型。

## 0.3.12 implementation notes

- 「喂 Loki」可單獨安裝 Client 語音辨識元件並保留 ChatGPT 手動聽寫。暫時辨識失敗不改寫開關，麥克風離線可以重啟。
- 定時看螢幕不再傳入舊發言。只在 Client 比對近期發言的指紋，畫面相似也會更新預覽。診斷可比較圖片識別碼、擷取時間和 Server 回執。
- 自動搭話門檻可選 0 到 10 分，保留最近 12 筆評分或未評分原因。主動搭話的文字另成一串，可在串內追問。只有發話時會把當時的截圖及評分存在 Client，刪除對話時清理。側欄用眼睛圖示標記，和一般對話共用可收合的日期群組。主機可切換是否讓一般聊天從長期記憶搜尋搭話與追問文字，預設關閉。自動看圖不使用歷史記憶。
- 合成語音、模擬視覺模型和本機資料庫已納入測試。真人語音、遊戲回音及實際視覺模型的誤判率仍待實測。

## 0.3.11 implementation notes

- 「現在看一次」要求模型指出畫面中看得見的細節。手動查看略過分數和去重規則。展開「查看診斷」可看截圖張數、請求耗時、正文長度和判定原因。自動搭話另列分數與門檻。舊版 Server 沒有提供的資料會標示未知。
- 連線模式預設由 Server 的聊天模型看圖。本機 Qwen3-VL 4B 需另行選取、下載。Ollama 模型選單顯示服務宣告的能力和可取得的顯存用量。可在設定裡點選「實測這個模型」，選單會另外列出通過實測的能力。[測試內容與判讀方式](docs/model-checks.md)。
- 「主動一點」降低自動搭話門檻。遊戲模式可以依畫面變化主動回應，也能選擇在本機偵測驚呼。只取選定的前景遊戲，Server 看三張連拍的拼圖，本機模型可分開讀三張。實際全螢幕遊戲與直播仍待驗證。
- Windows 設定側欄新增「開機啟動」，保留只顯示角色的選項。

## 0.3.10 implementation notes

- Windows login and tray controls live in Quick settings and the notification area. Character changes update the running windows and tray. The executable uses the default fox. The classic theme remains selectable.
- Voice controls use local WebView voices and the existing neural synthesizer. Wake detection runs on opt-in microphone input. Device and source labels are user-selected. Validate real wake accuracy, feedback rejection, multilingual speech and playback on hardware.
- The desktop maps semantic state to available character poses. Its OBS window displays narration captions. See [stream setup](docs/stream.md) for the optional Python bridge. Live platform and OBS verification is pending.
- The host uses existing memory, tool permissions and background jobs. Game observations now use attention state and optional chat counts. Cross-device semantic delivery, speaker separation and real-game benchmarks remain open.

</details>
