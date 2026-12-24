# Loki 匿名使用統計的接收端

一個 Cloudflare Worker 和一個 D1 資料庫。Loki 每天最多送來一份報告，只有同意的人才會送。

- 每組隨機編號每天一列，重送會覆蓋同一列
- 只接受 `src/validate.ts` 列出的欄位和值，其他一律退回，因此存不進任何文字
- 超過 4 KB 的內容退回；所有人合計每分鐘 300 份（每個 Cloudflare 據點分開計算）
- 不儲存也不記錄 IP 和瀏覽器資訊。連線仍會經過 Cloudflare，Cloudflare 本身看得到來源 IP
- 每天刪除 180 天以前的資料

## 部署

需要 Cloudflare 帳號。在這個資料夾執行：

```sh
npx wrangler login
npx wrangler d1 create loki-telemetry
```

把印出的 `database_id` 填進 `wrangler.jsonc`，再執行：

```sh
npx wrangler d1 execute loki-telemetry --remote --file schema.sql
npx wrangler deploy
```

部署後會得到一個 `https://` 網址。編譯 Loki 時把它放進環境變數，這個版本才會詢問使用者並送出統計：

```powershell
$env:LOKI_TELEMETRY_URL = "https://你的網址/"
pnpm --dir apps/desktop tauri build
```

沒有設定這個變數的版本不會收集、不會送出，設定裡也看不到這個選項。網址必須以 `https://` 開頭，結尾路徑是 `/`。

確認接收端正常（應該回 `204`，日期要改成今天）：

```sh
sed "s/2026-12-24/$(date -u +%F)/" test/report.json |
  curl -i --data-binary @- -H 'content-type: application/json' https://你的網址/
npx wrangler d1 execute loki-telemetry --remote \
  --command "DELETE FROM reports WHERE id = '00000000-0000-0000-0000-000000000000'"
```

## 測試

需要 Node 24 以上，不必安裝套件：

```sh
npm test
```

`test/report.json` 同時是 Loki 桌面程式的測試資料。增加欄位時，`apps/desktop/src-tauri/src/telemetry/report.rs`、`src/validate.ts` 和這個檔案要一起改，並先部署接收端再發布 Loki。

## 常用查詢

用 `npx wrangler d1 execute loki-telemetry --remote --command "…"` 執行。

每天有多少台電腦在用：

```sql
SELECT day, count(*) AS computers FROM reports GROUP BY day ORDER BY day DESC LIMIT 30;
```

最近 30 天的顯示卡：

```sql
SELECT card, card_gb, count(DISTINCT id) AS computers
FROM reports WHERE day >= date('now', '-30 days')
GROUP BY card, card_gb ORDER BY computers DESC;
```

各版本最常見的錯誤：

```sql
SELECT version, e.key AS error, sum(e.value) AS times
FROM reports, json_each(counts, '$.errors') AS e
GROUP BY version, error ORDER BY version DESC, times DESC;
```

第一個字要等多久，依模型服務分開：

```sql
SELECT model, t.key AS took, sum(t.value) AS replies
FROM reports, json_each(counts, '$.first_token') AS t
GROUP BY model, took ORDER BY model, replies DESC;
```

把 `first_token` 換成 `reply` 或 `speech`，就是整則回覆或語音產生的時間。

每個功能有多少台電腦用過：

```sql
SELECT f.key AS feature, count(DISTINCT reports.id) AS computers, sum(f.value) AS times
FROM reports, json_each(counts, '$.features') AS f
WHERE day >= date('now', '-30 days')
GROUP BY feature ORDER BY computers DESC;
```

語音和聽寫的安裝結果：

```sql
SELECT version, i.key AS outcome, sum(i.value) AS times
FROM reports, json_each(counts, '$.installs') AS i
GROUP BY version, outcome;
```

首次設定到了哪一步（0 認識、1 模型、2 語音、3 角色、4 完成）。詢問放在最後一步，所以中途離開的人幾乎不會出現在這裡：

```sql
SELECT step, count(*) AS computers
FROM (SELECT id, max(onboarding) AS step FROM reports WHERE onboarding IS NOT NULL GROUP BY id)
GROUP BY step ORDER BY step;
```
