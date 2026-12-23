$ErrorActionPreference = "Stop"

Write-Host "Testing Loki health..." -ForegroundColor Cyan
$health = Invoke-RestMethod -Uri "http://127.0.0.1:8765/health"
$health | ConvertTo-Json -Depth 10

Write-Host "`nTesting Loki chat..." -ForegroundColor Cyan
$payload = @{
    message = "Reply with exactly: Loki Server v0.1 OK"
    history = @()
} | ConvertTo-Json -Depth 10
$utf8 = [Text.Encoding]::UTF8.GetBytes($payload)
$chat = Invoke-RestMethod `
    -Uri "http://127.0.0.1:8765/api/v1/chat" `
    -Method Post `
    -ContentType "application/json; charset=utf-8" `
    -Body $utf8
$chat | ConvertTo-Json -Depth 10
