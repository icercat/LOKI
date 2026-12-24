//! Hosts on other computers of this network, for the settings to offer.

use loki_server::FoundHost;

#[tauri::command]
pub async fn find_hosts() -> Result<Vec<FoundHost>, String> {
    loki_server::find_hosts().await.map_err(|error| {
        tracing::warn!(%error, "looking for hosts failed");
        "目前無法尋找主機，請檢查網路，或直接輸入位址".into()
    })
}
