//! Desktop forms for the standalone server. Only the designated device can call these.
use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};
use loki_core::slots::Glimpse;
use loki_helpers::{Helper, Job, Store, default_folder};
use loki_providers::build_onlooker;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use toml::Table;

use crate::{
    HostConfig, change_table,
    config::secret_from,
    exam_result, examine_reviewer,
    forms::{
        files,
        look::{self, LookRequest},
        memory, model, running, search, voice,
    },
    host::HostState,
    load_secrets,
};

fn failed(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|_| "請檢查設定欄位與格式".into())
}

fn helper(job: Job) -> Option<(Helper, Store)> {
    Some((
        Helper::for_this_computer(job)?,
        Store::new(default_folder()?),
    ))
}

fn installed(job: Job) -> bool {
    helper(job).is_some_and(|(part, store)| store.is_installed(&part))
}

/// Only send the same form fields the local app displays. Never serialize a secret or the config.
fn snapshot(folder: &Path, config: &HostConfig) -> Result<Value, String> {
    let keys = load_secrets(folder).map_err(failed)?;
    let key = model::stored_key(&config.model, &keys, None);
    Ok(json!({
        "model": model::describe(&config.model, key.as_ref()),
        "memory": memory::describe(&config.memory, &keys),
        "hearing": voice::describe(&config.hearing),
        "search": search::describe(&config.search, &keys),
        "commands": running::describe(&config.commands),
        "files": files::describe(&config.tools),
        "exam": exam_result(folder).ok().flatten().map(running::Exam::from),
        "dream": {"enabled": config.dream.enabled, "idle_minutes": config.dream.idle_minutes},
        "helpers": {"memory":installed(Job::Memory), "hearing":installed(Job::Hearing)},
    }))
}

fn validate_paths(folders: &[String], folder: &Path) -> Result<(), String> {
    for entry in folders {
        let path = Path::new(entry);
        if !path.is_absolute() || !path.is_dir() {
            return Err(format!("請輸入伺服器上現有資料夾的完整路徑：{entry}"));
        }
        let real = path.canonicalize().map_err(failed)?;
        let own = folder.canonicalize().map_err(failed)?;
        if real.starts_with(&own) || own.starts_with(&real) || real.parent().is_none() {
            return Err("請選擇磁碟根目錄及 Loki 資料目錄以外的資料夾".into());
        }
    }
    Ok(())
}

fn write(
    folder: &Path,
    section: &str,
    table: &Table,
    key: Option<(&str, &str)>,
) -> Result<(), String> {
    change_table(folder, section, table, key).map_err(failed)
}

async fn save(folder: &Path, config: HostConfig, name: &str, value: Value) -> Result<(), String> {
    match name {
        "model" => {
            let change: model::ModelChange = decode(value)?;
            let secrets = load_secrets(folder).map_err(failed)?;
            let key = model::stored_key(&config.model, &secrets, None);
            let table = model::changed(&config.model, &change, key.as_ref())?;
            let new_key = change.api_key.as_deref().map(|key| (model::KEY_NAME, key));
            write(folder, name, &table, new_key)
        }
        "hearing" => write(
            folder,
            name,
            &voice::changed(&config.hearing, &decode(value)?),
            None,
        ),
        "memory" => memory::save(folder, decode(value)?).await,
        "search" => search::save(folder, decode(value)?).await,
        "dream" => {
            let mut dream = config.dream;
            dream.enabled = decode(value)?;
            write(folder, name, &Table::try_from(dream).map_err(failed)?, None)
        }
        "commands" => {
            let change: running::CommandSettings = decode(value)?;
            validate_paths(&change.folders, folder)?;
            let commands = running::changed(&change, folder)?;
            write(
                folder,
                name,
                &Table::try_from(commands).map_err(failed)?,
                None,
            )
        }
        "files" => {
            let change: files::FileSettings = decode(value)?;
            validate_paths(&change.folders, folder)?;
            files::save(folder, change).await
        }
        _ => Err("不支援這個設定區段".into()),
    }
}

async fn download(state: &HostState, action: &str, job: Job) -> Result<Value, String> {
    if job == Job::Vision {
        return Err("請在用戶端管理看圖服務".into());
    }
    if job == Job::Voice {
        return Err("請在用戶端管理朗讀服務".into());
    }
    let (part, store) = helper(job).ok_or("這台伺服器不支援此內建服務")?;
    let mut jobs = state.downloads.lock().await;
    if action == "remove" {
        if state.stress.active() || loki_helpers::running(job).is_ok_and(|job| job.is_pinned()) {
            return Err("請先停止 VRAM 壓力測試，再移除模型".into());
        }
        let _guard = state
            .settings_lock
            .try_lock()
            .map_err(|_| "請稍候再移除服務")?;
        let config = HostConfig::load(&state.data_dir).map_err(failed)?;
        let table = match job {
            Job::Vision => return Err("請在用戶端管理看圖服務".into()),
            Job::Voice => config.voice,
            Job::Hearing => config.hearing,
            Job::Memory => config.memory,
        };
        if jobs.contains_key(&job)
            || table.get("kind").and_then(toml::Value::as_str) == Some(voice::BUILT_IN)
        {
            return Err("請先暫停下載或切換到其他服務，重啟後再移除".into());
        }
        store.remove(&part).await.map_err(failed)?;
    }
    if action == "pause" {
        if let Some(task) = jobs.remove(&job) {
            task.abort();
            let _ = task.await;
        }
    } else if jobs
        .get(&job)
        .is_some_and(tokio::task::JoinHandle::is_finished)
        && let Some(task) = jobs.remove(&job)
    {
        task.await.map_err(failed)??;
    }
    if action == "install" && !store.is_installed(&part) && !jobs.contains_key(&job) {
        let stop = state.stopping.clone();
        let busy = state.admit(false)?;
        jobs.insert(
            job,
            tokio::spawn(async move {
                let _busy = busy;
                tokio::select! {
                    () = stop.cancelled() => Ok(()),
                    result = store.install(&part, |_| {}) => result.map_err(failed),
                }
            }),
        );
    }
    let (part, store) = helper(job).ok_or("無法讀取內建服務")?;
    Ok(
        json!({"installed":store.is_installed(&part),"installing":jobs.contains_key(&job),
        "bytes":part.bytes(),"bytes_here":store.bytes_here(&part)}),
    )
}

/// The picture is looked at once and kept nowhere.
async fn look(state: &HostState, request: LookRequest) -> Result<Value, String> {
    let config = HostConfig::load(&state.data_dir).map_err(failed)?;
    let manual = request.service.is_none();
    let service = look::service(&config.model);
    if request.service.is_some_and(|agreed| agreed != service) {
        return Err("伺服器換了模型服務，請到「設定 → 看螢幕」重新開啟".into());
    }
    let jpeg = STANDARD
        .decode(&request.picture)
        .map_err(|_| "收到的截圖不完整")?;
    let secrets = load_secrets(&state.data_dir).map_err(failed)?;
    let onlooker = build_onlooker(
        &config.model,
        request.model.trim(),
        &state.engine.base_prompt(),
        &|name| secret_from(&secrets, name),
    )
    .map_err(|error| format!("設定不正確：{}", error.message))?
    .ok_or("模擬模型看不到畫面，請先連接真正的模型")?;
    let glimpse = Glimpse {
        guide: if request.game && !manual {
            Some(crate::knowledge::screen(state.engine.store(), &request.game_title).await)
        } else {
            None
        },
        lively: request.lively,
        threshold: request.threshold,
        audience: request.game.then(crate::audience::live).flatten(),
        commentary: request.commentary,
        game: request.game,
        game_title: request.game_title,
        jpeg,
        said: request.said,
    };
    let started = std::time::Instant::now();
    let mut report = if manual {
        onlooker.describe_screen(&glimpse.jpeg).await
    } else {
        onlooker.observe(&glimpse).await
    }
    .map_err(|error| {
        tracing::warn!(%error, "no remark");
        look::explain(&error)
    })?;
    report.receipt = Some(loki_core::slots::ScreenReceipt {
        model: if request.model.trim().is_empty() {
            model::describe(&config.model, None).model
        } else {
            request.model.trim().to_string()
        },
        jpeg_bytes: glimpse.jpeg.len(),
        picture_id: Some(loki_core::slots::picture_id(&glimpse.jpeg)),
        model_ms: started.elapsed().as_millis() as u64,
    });
    Ok(json!(report))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PromptUpdate {
    expected: String,
    docs: crate::prompts::PromptDocs,
}

// Like all other settings writes, dispatch is restricted to settings_device
// and serialized under settings_lock. The original documents stay on the host.
fn prompt_form(state: &HostState, action: &str, value: Value) -> Result<Value, String> {
    let path = state.personality_path.as_deref();
    let (docs, backup) = match action {
        "prompt_status" if value.is_null() => (crate::prompts::read(&state.data_dir, path)?, None),
        "prompt_sync" => {
            let update: PromptUpdate = decode(value)?;
            let backup =
                crate::prompts::replace(&state.data_dir, path, &update.expected, &update.docs)?;
            (update.docs, backup)
        }
        _ => return Err("請檢查同步操作與格式".into()),
    };
    state.engine.set_base_prompt(docs.combined());
    let revision = docs.revision();
    if action == "prompt_status" {
        Ok(json!({ "revision": revision }))
    } else {
        Ok(json!({ "revision": revision, "backup": backup }))
    }
}

pub(crate) async fn form(
    state: &HostState,
    action: &str,
    value: Value,
) -> Result<Value, (&'static str, String)> {
    let invalid = |detail| ("settings_failed", detail);
    if action == "look" {
        let request: LookRequest = decode(value).map_err(invalid)?;
        // Only explicit looks omit the agreed service. Admission is decided
        // here even for a client that has no budget UI of its own.
        if request.service.is_some() {
            state
                .budget
                .check()
                .await
                .map_err(|reason| ("busy", reason))?;
        }
        return look(state, request).await.map_err(invalid);
    }
    settings(state, action, value).await.map_err(invalid)
}

async fn settings(state: &HostState, action: &str, value: Value) -> Result<Value, String> {
    if action == "vram_budget" {
        return Ok(json!(state.budget.apply(decode(value)?).await?));
    }
    // socket.rs restricts this action to the designated settings device.
    if action == "vram_stress" {
        let result = state.stress.apply(
            &state.data_dir,
            crate::stress::Location::Server,
            decode(value)?,
        )?;
        return Ok(json!(result));
    }
    if matches!(action, "install" | "pause" | "helper" | "remove") {
        return download(state, action, decode(value)?).await;
    }
    if action == "tools_discover" {
        return crate::extensions::discover(state, value).await;
    }
    let folder = &state.data_dir;
    let _lock = if matches!(action, "models" | "capabilities" | "codex") {
        None
    } else {
        Some(
            state
                .settings_lock
                .try_lock()
                .map_err(|_| "伺服器正在處理其他設定，請稍候")?,
        )
    };
    if action == "context_compression" {
        return Ok(json!(crate::compression::apply(
            folder,
            &state.engine,
            decode(value)?
        )?));
    }
    if matches!(action, "prompt_status" | "prompt_sync") {
        return prompt_form(state, action, value);
    }
    if crate::knowledge::ACTIONS.contains(&action) {
        return crate::knowledge::request(state, action, value).await;
    }
    let config = HostConfig::load(folder).map_err(failed)?;
    match action {
        "tools_read" | "tools_save" => {
            crate::extensions::settings(state, action, value, config.tools.enabled)
        }
        "read" => snapshot(folder, &config),
        "memory_import" => {
            let memories = state.engine.memories().ok_or("請先開啟主機記憶功能")?;
            let mut notes: Vec<String> = decode(value)?;
            if !(1..=100).contains(&notes.len()) {
                return Err("每次可匯入 1 到 100 則記憶".into());
            }
            for note in &mut notes {
                *note = note.trim().to_owned();
                if note.is_empty() || note.contains('\0') || note.chars().count() > 500 {
                    return Err("每則記憶須為 1 到 500 字，請檢查內容".into());
                }
            }
            let added = memories.import_facts(&notes).await.map_err(failed)?;
            Ok(json!({"added": added, "skipped": notes.len() - added}))
        }
        "remark_memory" => {
            let memories = state.engine.memories();
            let mut enabled = config.reply.remember_remarks;
            if !value.is_null() {
                if value["previous"].as_bool() != Some(enabled) {
                    return Err("主機的設定已變更，請重新讀取後再試".into());
                }
                enabled = decode(value["enabled"].clone())?;
                if enabled && memories.is_none() {
                    return Err("請先開啟主機的記憶功能".into());
                }
                crate::set_setting(folder, "reply.remember_remarks", &enabled.to_string())
                    .map_err(failed)?;
                if let Some(memories) = memories {
                    memories.set_remember_remarks(enabled).await;
                }
            }
            Ok(json!({"enabled": enabled, "available": memories.is_some()}))
        }
        "models" | "capabilities" | "probe_model" => {
            let kind = value["kind"].as_str().ok_or("請選擇服務類型")?;
            let url = value["base_url"].as_str().ok_or("請填入服務位址")?;
            let secrets = load_secrets(folder).map_err(failed)?;
            let key =
                model::stored_key(&config.model, &secrets, None).filter(|key| key.is_for(url));
            let token = value["api_key"]
                .as_str()
                .or_else(|| key.as_ref().map(|key| key.value.as_str()));
            if action == "probe_model" {
                let name = value["model"].as_str().ok_or("請選擇模型")?;
                let embedding = value["embedding"].as_bool().unwrap_or(false);
                return loki_providers::probe_model(kind, url, token, name, embedding).await;
            }
            if action == "capabilities" {
                let names: Vec<String> = decode(value["names"].clone())?;
                if kind != "openai_compatible" {
                    return Ok(json!({}));
                }
                return Ok(loki_providers::capabilities(url, token, &names).await);
            }
            let models = loki_providers::list_models(kind, url, token)
                .await
                .map_err(failed)?;
            Ok(json!(models))
        }
        "codex" => {
            let program = [&config.model, &config.hearing]
                .into_iter()
                .filter(|table| {
                    table.get("kind").and_then(toml::Value::as_str) == Some(model::CODEX)
                })
                .find_map(|table| table.get("program")?.as_str())
                .unwrap_or_default();
            Ok(json!(loki_providers::codex_state(program).await))
        }
        "exam" => {
            examine_reviewer(folder).await.map_err(failed)?;
            snapshot(folder, &config)
        }
        "save" => {
            let name = value["section"].as_str().ok_or("缺少設定區段")?;
            let current = snapshot(folder, &config)?;
            if current.get(name) != value.get("previous") || current.get(name).is_none() {
                return Err("伺服器設定已改變，請重新讀取後再編輯".into());
            }
            save(folder, config, name, value["change"].clone()).await?;
            snapshot(folder, &HostConfig::load(folder).map_err(failed)?)
        }
        _ => Err("伺服器不支援這個操作".into()),
    }
}
