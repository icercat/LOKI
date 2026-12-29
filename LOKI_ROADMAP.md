# Loki Project Roadmap

Updated: 2026-12-29

## Current working baseline (v0.3, Rust)

- One desktop app holds the interface and the host. The host also runs alone as `loki-server`.
- Conversations, turns and traces live in SQLite and survive a restart.
- The model, the prompt builder and the token counter are slots, chosen in `config.toml`.
- Any OpenAI-compatible service works, Ollama included. A scripted model needs no service at all.
- Every reply keeps its trace: timing, the exact prompt, the response, or where and why it failed.
- Several devices can share one conversation over the LAN, each with its own revocable token.

## 3.0 規劃

- [ ] [變幻莫測（Shape-shifting）](roadmap%203.0.md)　讓 Loki 在同一段玩笑裡從幫腔轉為看戲，甚至臨陣倒戈。桌面造型與表情跟著立場變化，冰霜一開口談正事就收手。

## 4.0 規劃

**先交付能在直播中使用的雙語對話。** 冰霜問「還有幾次？先別幫我按。」如果已授權的畫面顯示剩餘兩次，Loki 只回覆一次，聊天和氣泡顯示繁中，耳機播放意思一致的日文。看不清時就說看不清，也不會因聊天室催促而按下確認。

| 要達到的效果 | `loki-4.0` 目前進度 |
| --- | --- |
| 同一句話，日文說得自然，繁中保留數字、否定、情緒和笑點 | [台詞模型已試訓](tools/japanese/README.md#台詞)，仍會把建議說成已執行，尚未接到一般聊天 |
| 用同一個 Loki 聲線說話，能即時打斷，不拖唱、不重播 | [本機 RVC 工具](tools/japanese/README.md#聲音)已測過資料準備，等實際清唱試訓和日語口白試聽 |
| 直播時各模組共用相容模型，顯存吃緊時先回應使用者 | 子代理協作待開發，將以 1080p 遊戲、OBS 直播與朗讀並行驗收 |
| 經驗能改變 Loki 選擇細看的畫面，並檢查是否減少漏看 | [離線重播](docs/cognition/experiment-results.md)已有隨機與原版對照。尚未證明 L3 偏好形成，桌面維持原版選幀 |

**遊戲選幀獨立驗收。** 認知實驗預設關閉。通過離線盲測及桌面旁觀測試後，才讓使用者選擇是否替換七幀連拍中的一張中間畫面。雙語對話不必等這項研究完成。

[查看 4.0 開發順序、驗收案例與失敗處理](roadmap%202.0.md)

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

## Next

### Desktop companion

- [x] 本機與連線至 Server 的模式都能從 Windows 側欄開啟「開機啟動」。讀取失敗時顯示原因和重試按鈕。
- [ ] 從舊版升級後驗證 Windows 實際登入，確認沿用原設定，測試只顯示角色與系統匣、手動開啟主介面及關閉自啟動。

- [x] 開機自啟動。提供「開機時啟動 Loki」開關，啟用後可勾選「只顯示桌面角色」。勾選時，登入後直接顯示桌面角色，主介面保持隱藏，直到使用者主動開啟。

- [ ] Local wake word. Validate 喂 Loki, 喂洛基 and 嘿 Loki offline against
  ordinary conversation and game audio. Make microphone listening opt-in,
  show when active, and open quick chat only on a match.
- [x] Desktop prototype for proactive suggestions, jokes and playful roasts.
  Game mode samples three frames of one selected foreground window per look,
  pauses off focus and uses either a composite on the host or separate local frames.
- [x] Opt-in local desktop negative with a two-second lifetime, a preview
  and off switches in the avatar menu and theme settings.
- [ ] Check real game capture, timing, protected windows and multiple displays
  on hardware. Compare sampled frames with video input on fast games.
- [ ] Measure local TTS cold/warm latency and VRAM during gameplay. Verify
  consecutive replies and previews share one load, then check memory after
  five idle minutes and on disabling narration.

- [ ] Sign and notarize the macOS app; build a Windows installer.
- [ ] Encrypt LAN connections.
- [ ] Rename and search conversations.
- [ ] Long-term memory slot.
- [ ] Tool slot, with a risk level and confirmation for each tool.

The voice and avatar notes below predate the rewrite. "Edge" now means the desktop app and "Core" the host.

## Voice and audio backlog

### Configurable interim Windows voice

- [x] Enumerate installed SAPI voices with `/voices`.
- [x] Select a voice with `/voice <number or name>`.
- [x] Configure `/rate` and `/volume`.
- [ ] Persist voice, rate, volume, and TTS-enabled state per Edge.
- [x] Select output audio device.
- [ ] Keep SAPI as a fallback engine.

### Final neural TTS

- [ ] Evaluate local neural TTS engines for Traditional Chinese, Japanese, and English.
- [ ] Choose a stable Loki voice instead of a generic system voice.
- [ ] Keep synthesis on Edge; Core sends text plus delivery metadata.
- [ ] Support `emotion`, `speed`, `pitch`, and emphasis hints.
- [x] Cache frequently used short phrases.
- [ ] Benchmark first-audio latency and total synthesis latency.
- [ ] Preserve `/stop` and barge-in behavior.

### Speech input

- [x] Microphone device selection.
- [x] Local VAD.
- [ ] Local wake-word detection for "Loki".
- [ ] Local STT with Traditional Chinese and mixed-language support.
- [ ] Send final transcripts by default; send partials only for interruption.
- [ ] Add a 15-30 second in-memory audio ring buffer.
- [ ] Allow requested audio fallback for low-confidence segments.
- [ ] Prevent Loki's own TTS from entering STT.
- [ ] Speaker/source identification for microphone, Discord, media, and system audio.

## Loki GUI and avatar backlog

The GUI belongs on each Edge. Loki Core sends semantic state; the Edge renders it.

### GUI foundation

- [ ] Choose renderer after a small prototype comparison: Unity, Godot, or web-based transparent overlay.
- [x] Transparent always-on-top desktop window.
- [x] Click-through and interactive modes.
- [ ] Multiple monitor and DPI scaling support.
- [x] System tray controls.
- [x] OBS-friendly capture mode.
- [x] Text chat panel and speech subtitles.
- [ ] Connection, listening, thinking, speaking, and error indicators.

### Expressions and actions

- [ ] Define neutral, happy, amused, mischievous, annoyed, confused, worried, tired, and thinking expressions.
- [ ] Define idle, listening, thinking, speaking, interrupting, greeting, teasing, and error animations.
- [ ] Add blinking, breathing, gaze, and idle motion.
- [x] Add mouth movement driven by local TTS audio amplitude or phoneme timing.
- [ ] Add head and body gestures selected from semantic action tags.
- [ ] Add animation priority and interruption rules.
- [ ] Prevent repetitive or constant motion.

### Core-to-GUI protocol

- [ ] Extend `speech.say` with optional `emotion`, `speed`, and `intensity`.
- [ ] Add `avatar.expression` events.
- [ ] Add `avatar.action` events.
- [ ] Add `agent.state` events: idle, listening, thinking, speaking, acting.
- [ ] Keep final animation choice on Edge so different avatars can interpret the same semantic event.
- [ ] Provide fallback behavior when an Edge has no GUI capability.

Example future event:

```json
{
  "type": "speech.say",
  "data": {
    "text": "You did that on purpose, did you not?",
    "emotion": "mischievous",
    "speed": 1.05,
    "intensity": 0.7,
    "avatar_action": "lean_in"
  }
}
```

## Later Core milestones

- [x] In-process asynchronous Event Bus.
- [x] Attention Manager.
- [ ] Personality state separated from prompt text.
- [x] Mood and drives with bounded state transitions.
- [ ] Episodic memory.
- [ ] Semantic memory and pgvector only after retrieval requirements are measured.
- [ ] Tool router and capability-aware device selection.
- [ ] Server policy plus final Edge ACL for every tool.
- [x] Scheduler and autonomy loop.
- [x] OBS control on the streaming Edge.
- [ ] Twitch and YouTube chat aggregation on Core.
- [x] Edge screenshot crop/change detection with Core-side vision inference.
- [ ] TLS and secure remote access after LAN behavior is stable.

## Recommended implementation order

1. Conversation sessions, working memory, and persistent event storage.
2. Local VAD and STT on one Edge.
3. Configurable SAPI voice controls.
4. Neural TTS evaluation and integration.
5. Minimal GUI state prototype: idle, listening, thinking, speaking.
6. Avatar expressions, actions, and lip sync.
7. Long-term memory, tools, attention, and autonomy.

This order keeps cognition authoritative on Core while audio, rendering, and device actions remain local to Edge.
