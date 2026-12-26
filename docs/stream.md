# 直播搭檔

在系統匣開啟「OBS 角色視窗」，在 OBS 裡新增視窗擷取，選「Loki OBS」。這個視窗會顯示朗讀字幕、角色和狀態。開播前請先試播，確認要朗讀的內容適合對外展示。

## 本機 OBS 場景控制

安裝選用套件 `python -m pip install obsws-python` 並在 OBS 啟用 WebSocket 密碼驗證。只在本機環境設定 `LOKI_OBS_PASSWORD`。用 `python tools/stream.py obs` 列出場景，用 `python tools/stream.py obs --scene 遊戲` 切換到指定的既有場景。連線固定為本機，預設連接埠 4455。聊天室不能觸發場景切換。

## Twitch 與 YouTube

在執行主機的電腦設定 Twitch 帳號 `LOKI_TWITCH_NAME` 和有聊天室讀取權限的 `LOKI_TWITCH_OAUTH`、YouTube 的 `LOKI_YOUTUBE_TOKEN`。在啟動主機前設定 `LOKI_LIVE_SUMMARY` 為自己選定的絕對路徑，例如使用者專用資料夾內的 live.json，並在相同環境執行：

```powershell
python tools/stream.py chat --summary $env:LOKI_LIVE_SUMMARY --twitch 頻道名稱 --youtube 直播聊天室ID
```

只用一個平台時可省略另一個參數。YouTube 需要聊天室 ID。只在啟用遊戲看圖時，主機會把近一分鐘最多 500 則訊息的統計數字一併交給看圖模型，包括歡呼、笑聲和提問數。此功能以關鍵字估算，沒有送出觀眾帳號或原文；關閉腳本 10 秒後統計失效。請勿將權杖填入對話、直播字幕或專案檔。
