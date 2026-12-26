# Phase 0｜自主認知架構盤點

[回到 roadmap 2.0.md](../../roadmap%202.0.md) · 盤點基準為 Cargo 工作區 0.3.13。表中「現況」是已閱讀的程式行為，整合欄是提案。

## 一次遊戲觀察怎麼走

| 邊界 | 現況 | 4.0 整合方式 |
| --- | --- | --- |
| 允許擷取的內容 | [prefs.rs](../../apps/desktop/src-tauri/src/prefs.rs) 保存看圖偏好。[watch.rs](../../apps/desktop/src-tauri/src/watch.rs) 的遊戲觀察會檢查目標、焦點與設定是否仍有效。 | 只接收這條已獲准的資料流。失焦、切換主機、換遊戲或撤回授權時取消工作，丟棄緩衝和延遲回傳的建議。 |
| 七幀取三幀 | [screen.rs](../../apps/desktop/src-tauri/src/screen.rs) 的 `recent()` 接收七幀緩衝，`game_strip()` 在約 1.3 秒內抓七幀。兩者都呼叫 `key_moment()`，首尾固定。 | 將候選評分抽成共用純函式，原版仍可單獨執行。選擇只在 Client 發生，候選為索引 1～5。 |
| 看圖與回應 | [vision.rs](../../apps/desktop/src-tauri/src/vision.rs) 處理本機視覺，內建主機走 [Onlooker](../../crates/core/src/slots.rs) 與 [onlook.rs](../../crates/providers/src/onlook.rs)，連線模式由 [errands.ts](../../apps/desktop/src/state/errands.ts) 送給[指定主機](../../crates/server/src/remote.rs)。 | 在拼圖前決定索引。維持既有圖片、遊戲識別和請求格式，三種路徑共用選幀結果。 |
| 主動搭話 | [Attention](../../crates/core/src/attention.rs) 依能量、好奇、等待與使用者允許的風格排序。看圖流程另管相似度、評分、去重及冷卻。[archive.rs](../../apps/desktop/src-tauri/src/archive.rs) 保管自動搭話的本機圖片。 | 保留人工規則作基準。搭話次數、分數、角色設定、抽卡知識和個人喜好都不能充當學習標籤。只沿用原有截圖保存與清理規則。 |
| 記憶與睡眠 | [memory.rs](../../crates/core/src/memory.rs) 提取文字記憶，[dream.rs](../../crates/core/src/dream.rs) 處理事實與合併，[sleep.rs](../../crates/core/src/engine/sleep.rs) 管理閒置、取消與重試。遠端 Server 和 Client 可能在不同時間閒置。 | 參照排程與中斷方式，在 Client 另行排程鞏固。文字記憶沿用原有開關和資料表，管理裝置匯入的筆記也維持原有用途。 |
| 設定與表達 | [main.rs](../../apps/desktop/src-tauri/src/main.rs) 管理工作及指令，[platform.ts](../../apps/desktop/src/lib/platform.ts) 和 [WatchSection.tsx](../../apps/desktop/src/features/settings/WatchSection.tsx) 接入桌面設定。[桌面角色](../../apps/desktop/src/avatar/Avatar.tsx)和[語音](../../apps/desktop/src/state/speech.ts)各有控制流程。 | 後續新增獨立設定、唯讀診斷和有限表述解碼器。維持角色動作、語音和聊天原有決定權。 |

### 兩個容易改壞的地方

1. `key_moment()` 先縮到 64×36 RGB。對每個中間幀取「與首幀及尾幀的絕對差總和」中較小者，選分數最高的幀，同分優先靠中間。保留原函式做精確對照，包含平手行為。
2. `recent()` 用原中幀參與靜止檢查，後面還會檢查整張拼圖的相似度。先用原版完成是否觀察的判斷，保留驚呼後抽卡靜止畫面的例外。替換幀若會改變去重結果，沿用原圖。兩條路徑的前景與變化檢查不同，須各自保留。手動查看沿用原流程，權限失效時取消整次觀察。

## 現有路徑的回歸測試

- 以 `watch.rs` 的 `follow_game()` 驗證七幀緩衝和驚呼觸發。以 `screen.rs` 的 `game_strip()` 驗證逐張擷取時失焦會終止。兩條路徑共用原版選幀作為對照。
- 將 `screen::tests` 的短暫事件、畫面順序和靜止處理作為基準。重播時比對原版索引和最終輸出，另外測單一提案是否意外改變原版判斷。
- `Attention::choose()` 只能在使用者允許的風格中挑選。`Engine::rest()` 負責文字整理的閒置排程。新模組必須能在兩者都沒啟用時獨立完成離線實驗。

## 核心與其他服務的介面

建議用獨立 Rust crate `loki-cognition`，依現有 Cargo 工作區的 `crates/*` 慣例建置。離線研究只依賴數值資料，桌面端持有擷取權與最終選擇權。核心接收具時間戳、有效遮罩和固定形狀的連續張量。

```text
F(V_t, A_t, H_t, M_{t-1}, L_t) → (R_t, M_t, C_t)
```

- 視覺 V 以 RGB、區域及跨幀差異為起點。畫面中的文字以像素進入。聽覺 A 可來自已授權的波形、能量、頻譜或 Mel 特徵，標記自身播放時段。觸覺 H 可換成零輸入、獨立隨機、時間相關噪音、模擬或未來實體來源。缺失的感官以零值加無效遮罩表示。
- M 為定長循環狀態，L 為本次提取記憶，未命中時使用預設張量。R 為抽象表述、C 為待校準信心。核心可以安靜更新，無需文字 Token、逐步產生台詞或額外的動機輸出。感測、更新、學習與語言模型各自排程。
- 解碼器先只提議候選索引及可信度。日後才評估結構化的視線、表情或口吻訊號，用消融測試追蹤其效果。語言理解、聊天、聽寫和合成語音各自保有現有責任，原始張量留在本機。
- L3 先用有界經驗緩衝與快照。後續研究睡眠期的 `G(M_t) → (K_i, L_i)`，小型索引 K 指向冷儲存內容 L，清醒時依信心按需召回。用 `D(K_i, L_i) ≈ M_t` 測重構誤差及召回效用，追蹤漂移、衝突、遺忘、版本轉換與中斷損失。

權限由 Client 掌握。核心只收特徵並提出建議，無工具、Shell、輸入裝置、檔案或系統設定操作權。快照由受限的儲存模組處理。
