use crate::shell::{Session, Shell};
pub use loki_server::forms::memory::*;
use tokio::sync::Mutex;

pub async fn apply(shell: &Mutex<Shell>, change: MemoryChange) -> Result<Session, String> {
    let data_dir = shell.lock().await.data_dir.clone();
    save(&data_dir, change).await?;
    let mut shell = shell.lock().await;
    shell.stop_host().await;
    Ok(shell.session().await)
}
