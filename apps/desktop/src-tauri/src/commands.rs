//! What the window may ask for. Errors are sentences ready to show.

use loki_providers::list_models as fetch_models;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Mutex;

use crate::{
    model::ModelChange,
    shell::{Session, Settings, Shell},
};

type Shared<'a> = State<'a, Mutex<Shell>>;

#[tauri::command]
pub async fn session(shell: Shared<'_>) -> Result<Session, String> {
    Ok(shell.lock().await.session().await)
}

#[tauri::command]
pub async fn use_remote_host(
    shell: Shared<'_>,
    url: String,
    token: String,
) -> Result<Session, String> {
    shell.lock().await.use_remote(url, &token).await
}

#[tauri::command]
pub async fn use_embedded_host(shell: Shared<'_>) -> Result<Session, String> {
    shell.lock().await.use_embedded().await
}

#[tauri::command]
pub async fn settings(shell: Shared<'_>) -> Result<Settings, String> {
    Ok(shell.lock().await.settings())
}

#[tauri::command]
pub async fn apply_model(shell: Shared<'_>, change: ModelChange) -> Result<Session, String> {
    shell.lock().await.apply_model(change).await
}

#[tauri::command]
pub async fn set_sharing(shell: Shared<'_>, sharing: bool) -> Result<Session, String> {
    shell.lock().await.set_sharing(sharing).await
}

#[tauri::command]
pub async fn list_models(
    shell: Shared<'_>,
    base_url: String,
    api_key: Option<String>,
) -> Result<Vec<String>, String> {
    let stored = shell.lock().await.key_for(&base_url);
    fetch_models(&base_url, api_key.or(stored).as_deref())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn open_data_folder(app: AppHandle, shell: Shared<'_>) -> Result<(), String> {
    let folder = shell.lock().await.data_dir.display().to_string();
    app.opener()
        .open_path(folder, None::<&str>)
        .map_err(|error| format!("無法開啟資料夾：{error}"))
}
