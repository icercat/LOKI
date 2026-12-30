//! What the window may ask for. Errors are sentences ready to show.

use base64::{Engine, engine::general_purpose::STANDARD};
use loki_providers::{CodexProgram, CodexState, codex_state, list_models as fetch_models};
use serde::Serialize;
use std::sync::PoisonError;
use tauri::{AppHandle, Emitter, Manager, State, ipc::Request};
use tauri_plugin_opener::OpenerExt;
use tokio::{sync::Mutex, task::AbortHandle};

use crate::{
    avatar,
    files::{self, FileSettings},
    memory::{self, MemoryChange},
    model::ModelChange,
    prefs::AvatarPrefs,
    quick::Quick,
    running::{CommandSettings, Exam},
    search::{self, SearchChange},
    shell::{Session, Settings, Shell},
    stroll::{self, Outing},
    theme::{Avatar, Draft, Theme, Themes},
    voice::{self, VoiceSettings},
    watch,
};

#[derive(Default)]
pub struct LocalEar(Mutex<Option<std::sync::Arc<dyn loki_core::slots::Transcriber>>>);

/// Wake detection and local dictation always use the bundled transcriber.
#[tauri::command]
pub async fn local_transcript(
    window: tauri::WebviewWindow,
    ear: State<'_, LocalEar>,
    audio: String,
) -> Result<String, String> {
    // Only the actual invoking webview can identify the caller.
    let start = crate::privacy::epoch();
    if crate::privacy::paused() {
        return Err(crate::privacy::PAUSED.into());
    }
    tokio::select! {
        biased;
        () = crate::privacy::changed(start) => Err(crate::privacy::PAUSED.into()),
        result = transcribe_local(window.label(), &ear, &audio) => result,
    }
}

async fn transcribe_local(label: &str, ear: &LocalEar, audio: &str) -> Result<String, String> {
    if !matches!(label, "main" | crate::quick::LABEL) {
        return Err("這個視窗無法使用本機聽寫".into());
    }
    if audio.len() > 2_700_000 {
        return Err("錄音過長，請分段聽寫".into());
    }
    let bytes = STANDARD.decode(audio).map_err(|_| "錄音格式錯誤")?;
    let mut active = ear.0.lock().await;
    if active.is_none() {
        let table = toml::Table::from_iter([("kind".to_owned(), "built_in".into())]);
        *active = loki_providers::build_hearing(&table, &|_| None).map_err(|e| e.message)?;
    }
    let local = active.as_ref().ok_or("請先安裝內建聽寫")?;
    local
        .transcribe(loki_core::slots::Recording {
            audio: bytes,
            media_type: "audio/wav".into(),
        })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn release_local_ear(ear: State<'_, LocalEar>) -> Result<(), String> {
    ear.0.lock().await.take();
    Ok(())
}

type Shared<'a> = State<'a, Mutex<Shell>>;

#[tauri::command]
pub async fn server_command(
    window: tauri::WebviewWindow,
    shell: Shared<'_>,
    line: String,
) -> Result<(String, Option<Session>), String> {
    if window.label() != "main" {
        return Err("請從主視窗管理伺服器".into());
    }
    shell.lock().await.server_command(&line).await
}

#[tauri::command]
pub async fn session(shell: Shared<'_>) -> Result<Session, String> {
    Ok(shell.lock().await.session().await)
}

#[tauri::command]
pub async fn use_remote_host(
    app: AppHandle,
    shell: Shared<'_>,
    url: String,
    token: String,
) -> Result<Session, String> {
    let mut shell = shell.lock().await;
    let session = shell.use_remote(url, &token).await;
    watch::announce(&app, shell.watch());
    session
}

#[tauri::command]
pub async fn use_embedded_host(app: AppHandle, shell: Shared<'_>) -> Result<Session, String> {
    let mut shell = shell.lock().await;
    let session = shell.use_embedded().await;
    watch::announce(&app, shell.watch());
    session
}

#[tauri::command]
pub async fn settings(shell: Shared<'_>, quick: State<'_, Quick>) -> Result<Settings, String> {
    Ok(shell.lock().await.settings(quick.problem()))
}

#[tauri::command]
pub async fn apply_model(
    app: AppHandle,
    shell: Shared<'_>,
    change: ModelChange,
) -> Result<Session, String> {
    let mut shell = shell.lock().await;
    let session = shell.apply_model(change).await;
    watch::announce(&app, shell.watch());
    session
}

#[tauri::command]
pub async fn set_sharing(shell: Shared<'_>, sharing: bool) -> Result<Session, String> {
    shell.lock().await.set_sharing(sharing).await
}

#[tauri::command]
pub async fn probe_model(
    shell: Shared<'_>,
    kind: String,
    base_url: String,
    api_key: Option<String>,
    model: String,
    embedding: bool,
) -> Result<serde_json::Value, String> {
    let stored = shell.lock().await.key_for(&base_url);
    loki_providers::probe_model(
        &kind,
        &base_url,
        api_key.or(stored).as_deref(),
        &model,
        embedding,
    )
    .await
}

#[tauri::command]
pub async fn model_capabilities(
    shell: Shared<'_>,
    base_url: String,
    api_key: Option<String>,
    names: Vec<String>,
) -> Result<serde_json::Value, String> {
    let stored = shell.lock().await.key_for(&base_url);
    Ok(loki_providers::capabilities(&base_url, api_key.or(stored).as_deref(), &names).await)
}

#[tauri::command]
pub async fn list_models(
    shell: Shared<'_>,
    kind: String,
    base_url: String,
    api_key: Option<String>,
) -> Result<Vec<String>, String> {
    let stored = shell.lock().await.key_for(&base_url);
    fetch_models(&kind, &base_url, api_key.or(stored).as_deref())
        .await
        .map_err(|error| error.to_string())
}

/// The program set up by hand, or empty to look for it.
pub async fn codex_program(shell: &Mutex<Shell>) -> String {
    shell.lock().await.codex_program()
}

#[tauri::command]
pub async fn codex_status(shell: Shared<'_>) -> Result<CodexState, String> {
    Ok(codex_state(&codex_program(&shell).await).await)
}

/// The sign-in that is waiting for the user, so a new one can take its place.
#[derive(Default)]
pub struct SigningIn(std::sync::Mutex<Option<AbortHandle>>);

#[cfg(windows)]
impl SigningIn {
    pub fn update_idle(&self) -> bool {
        self.0
            .try_lock()
            .is_ok_and(|task| task.as_ref().is_none_or(AbortHandle::is_finished))
    }
}

/// Opens the page of OpenAI in the browser and waits until the user is through.
#[tauri::command]
pub async fn codex_sign_in(
    app: AppHandle,
    shell: Shared<'_>,
    waiting: State<'_, SigningIn>,
) -> Result<CodexState, String> {
    let path = codex_program(&shell).await;
    let program = CodexProgram { path: path.clone() };
    let signing_in = tokio::spawn(async move {
        program
            .sign_in(|page| {
                if let Err(error) = app.opener().open_url(page, None::<&str>) {
                    tracing::warn!(%error, "the sign-in page did not open");
                }
            })
            .await
    });
    let earlier = waiting
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(signing_in.abort_handle());
    if let Some(earlier) = earlier {
        earlier.abort();
    }
    match signing_in.await {
        Ok(Ok(())) => Ok(codex_state(&path).await),
        Ok(Err(error)) => Err(format!("沒有登入成功：{error}")),
        Err(_) => Err("已改用新的登入頁面".into()),
    }
}

#[tauri::command]
pub async fn open_data_folder(app: AppHandle, shell: Shared<'_>) -> Result<(), String> {
    let folder = shell.lock().await.data_dir.display().to_string();
    app.opener()
        .open_path(folder, None::<&str>)
        .map_err(|error| format!("無法開啟資料夾：{error}"))
}

#[tauri::command]
pub async fn apply_memory(shell: Shared<'_>, change: MemoryChange) -> Result<Session, String> {
    memory::apply(&shell, change).await
}

#[tauri::command]
pub async fn apply_voice(shell: Shared<'_>, change: VoiceSettings) -> Result<(), String> {
    shell.lock().await.apply_voice(change).await
}

#[derive(Serialize)]
pub struct Spoken {
    audio: String,
    media_type: String,
}

/// Only a local IPC call can synthesize speech. Do not hold the shell during inference.
#[tauri::command]
pub async fn speak_local(shell: Shared<'_>, text: String) -> Result<Spoken, String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 600 {
        return Err("朗讀內容空白或過長".into());
    }
    let speaker = shell.lock().await.local_speaker()?;
    render_speech(&*speaker, text).await
}

#[tauri::command]
pub async fn vram_stress(
    window: tauri::WebviewWindow,
    shell: Shared<'_>,
    value: loki_server::stress::Command,
) -> Result<loki_server::stress::Snapshot, String> {
    if window.label() != "main" {
        return Err("請從主視窗的進階設定開始測試".into());
    }
    shell.lock().await.vram_stress(value)
}

#[tauri::command]
pub async fn vram_budget(
    window: tauri::WebviewWindow,
    shell: Shared<'_>,
    value: loki_server::vram_budget::Command,
) -> Result<loki_server::vram_budget::Snapshot, String> {
    if window.label() != "main" {
        return Err("請從主視窗的進階設定調整 VRAM 預留量".into());
    }
    let budget = shell.lock().await.local_budget.clone();
    budget.apply(value).await
}

/// Never hold the shell while waiting for GPU counters.
pub(crate) async fn background_vram(app: &AppHandle) -> Result<(), String> {
    let (local, embedded) = app.state::<Mutex<Shell>>().lock().await.watch_budgets();
    local.check().await?;
    if let Some(server) = embedded {
        server.check().await?;
    }
    Ok(())
}

#[tauri::command]
pub async fn local_vram() -> Option<loki_helpers::Vram> {
    tokio::task::spawn_blocking(loki_helpers::vram)
        .await
        .ok()
        .flatten()
}

/// An explicit diagnostic snapshot. The normal sidebar never needs to ask
/// both providers on an NVIDIA computer.
#[derive(Serialize)]
pub struct GpuReport {
    nvml: Option<loki_helpers::MemorySample>,
    windows: Vec<loki_helpers::MemorySample>,
    problem: Option<&'static str>,
}

#[tauri::command]
pub async fn gpu_report() -> Result<GpuReport, &'static str> {
    tokio::task::spawn_blocking(|| {
        let nvml = loki_helpers::nvidia_memory();
        #[cfg(windows)]
        let system = loki_helpers::windows_memory();
        #[cfg(not(windows))]
        let system: Result<Vec<_>, &'static str> = Ok(Vec::new());
        let problem = system.as_ref().err().copied();
        GpuReport {
            nvml,
            windows: system.unwrap_or_default(),
            problem,
        }
    })
    .await
    .map_err(|_| "gpu_query_failed")
}

/// Preview the current edit without changing the active provider or the saved theme.
#[tauri::command]
pub async fn preview_local_voice(
    shell: Shared<'_>,
    change: VoiceSettings,
    language: Option<String>,
) -> Result<Spoken, String> {
    if change.kind != voice::BUILT_IN && change.kind != "llama_cpp" {
        return Err("請選擇內建服務或 llama.cpp".into());
    }
    let provider = shell.lock().await.preview_speaker(change)?;
    let sample = if language.as_deref() == Some("ja") {
        "やっほー、ロキだよ。今日は何の話をしようか？"
    } else {
        "嗨，我是洛基。今天想跟我聊點什麼呢？"
    };
    render_speech(&*provider, sample).await
}

async fn render_speech(
    speaker: &dyn loki_core::slots::Speaker,
    text: &str,
) -> Result<Spoken, String> {
    let speech = tokio::time::timeout(std::time::Duration::from_secs(125), speaker.speak(text))
        .await
        .map_err(|_| "本機語音服務回應逾時")?
        .map_err(|problem| problem.to_string())?;
    Ok(Spoken {
        audio: STANDARD.encode(speech.audio),
        media_type: speech.media_type,
    })
}

#[tauri::command]
pub async fn apply_hearing(shell: Shared<'_>, change: VoiceSettings) -> Result<Session, String> {
    shell.lock().await.apply_hearing(change).await
}

#[tauri::command]
pub async fn apply_search(shell: Shared<'_>, change: SearchChange) -> Result<Session, String> {
    search::apply(&shell, change).await
}

#[tauri::command]
pub async fn apply_files(shell: Shared<'_>, change: FileSettings) -> Result<Session, String> {
    files::apply(&shell, change).await
}

#[tauri::command]
pub async fn set_dreaming(shell: Shared<'_>, enabled: bool) -> Result<Session, String> {
    shell.lock().await.set_dreaming(enabled).await
}

#[tauri::command]
pub async fn apply_commands(shell: Shared<'_>, change: CommandSettings) -> Result<Session, String> {
    shell.lock().await.apply_commands(change).await
}

/// The system's own window for choosing a folder. `None` when it was closed.
#[tauri::command]
pub async fn pick_folder(app: AppHandle, window: tauri::WebviewWindow) -> Option<String> {
    let (send, asked) = tokio::sync::oneshot::channel();
    // Windows belong to the main thread; waiting for an answer does not.
    app.run_on_main_thread(move || {
        let dialog = rfd::AsyncFileDialog::new().set_parent(&window);
        let _ = send.send(dialog.pick_folder());
    })
    .ok()?;
    let folder = asked.await.ok()?.await?;
    Some(folder.path().display().to_string())
}

#[derive(Serialize)]
pub struct Examined {
    exam: Exam,
    session: Session,
}

/// Takes minutes, so nothing else waits for it.
#[tauri::command]
pub async fn examine_reviewer(shell: Shared<'_>) -> Result<Examined, String> {
    let data_dir = shell.lock().await.data_dir.clone();
    let report = loki_server::examine_reviewer(&data_dir)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("模擬模型無法審查指令，請先連接真正的模型")?;
    let session = shell.lock().await.adopt_exam().await;
    Ok(Examined {
        exam: report.into(),
        session,
    })
}

/// Windows other than the caller learn about a new look through this.
const THEME_CHANGED: &str = "theme-changed";

pub fn announce_theme(app: &AppHandle) {
    crate::character_icon::refresh(app);
    crate::obs::refresh(app);
    if let Err(error) = app.emit(THEME_CHANGED, ()) {
        tracing::warn!(%error, "a window missed the new theme");
    }
}

#[tauri::command]
pub async fn theme(shell: Shared<'_>) -> Result<Theme, String> {
    shell.lock().await.theme()
}

#[tauri::command]
pub async fn themes(shell: Shared<'_>) -> Result<Vec<Theme>, String> {
    Ok(shell.lock().await.themes.list())
}

#[derive(Serialize)]
pub struct Character {
    #[serde(flatten)]
    avatar: Avatar,
    /// The picture as a data address, so the window needs no file access.
    source: String,
}

impl Character {
    pub fn new(avatar: Avatar, picture: &[u8]) -> Result<Self, String> {
        let kind = match image::guess_format(picture) {
            Ok(image::ImageFormat::Png) => "png",
            Ok(image::ImageFormat::WebP) => "webp",
            _ => return Err("角色圖必須是 PNG 或 WebP".into()),
        };
        let source = format!("data:image/{kind};base64,{}", STANDARD.encode(picture));
        Ok(Self { avatar, source })
    }
}

#[tauri::command]
pub async fn theme_avatar(shell: Shared<'_>, id: String) -> Result<Character, String> {
    let (avatar, picture) = shell.lock().await.themes.avatar(&id)?;
    Character::new(avatar, &picture)
}

#[tauri::command]
pub async fn use_theme(app: AppHandle, shell: Shared<'_>, id: String) -> Result<Session, String> {
    let mut shell = shell.lock().await;
    shell.use_theme(&id).await?;
    let session = shell.session().await;
    drop(shell);
    announce_theme(&app);
    Ok(session)
}

#[tauri::command]
pub async fn save_theme(shell: Shared<'_>, draft: Draft) -> Result<Theme, String> {
    shell.lock().await.themes.save(draft)
}

/// The picture is the request's body; its theme is in a header.
#[tauri::command]
pub async fn import_sheet(
    app: AppHandle,
    shell: Shared<'_>,
    request: Request<'_>,
) -> Result<Theme, String> {
    let tauri::ipc::InvokeBody::Raw(picture) = request.body() else {
        return Err("沒有收到圖片".into());
    };
    let id = request
        .headers()
        .get("theme")
        .and_then(|value| value.to_str().ok())
        .ok_or("沒有這個主題")?;
    let data_dir = shell.lock().await.data_dir.clone();
    let (id, picture) = (id.to_owned(), picture.clone());
    // A second or two of work that nobody else should wait for.
    let saved = tauri::async_runtime::spawn_blocking(move || {
        Themes::new(&data_dir).import_sheet(&id, &picture)
    })
    .await
    .map_err(|error| error.to_string())??;
    if shell.lock().await.theme()?.id == saved.id {
        announce_theme(&app);
    }
    Ok(saved)
}

#[tauri::command]
pub async fn delete_theme(
    app: AppHandle,
    shell: Shared<'_>,
    id: String,
) -> Result<Session, String> {
    let mut shell = shell.lock().await;
    shell.delete_theme(&id).await?;
    let session = shell.session().await;
    drop(shell);
    announce_theme(&app);
    Ok(session)
}

#[tauri::command]
pub async fn set_avatar(
    app: AppHandle,
    shown: bool,
    size: u32,
    roams: bool,
    pranks: Option<bool>,
    bounded: Option<bool>,
    single_screen: Option<bool>,
) -> Result<AvatarPrefs, String> {
    update_avatar(&app, |prefs| {
        prefs.shown = shown;
        prefs.size = size.clamp(*avatar::SIZES.start(), *avatar::SIZES.end());
        prefs.roams = roams;
        prefs.bounded = bounded.unwrap_or(prefs.bounded);
        prefs.single_screen = single_screen.unwrap_or(prefs.single_screen);
        prefs.pranks = pranks.unwrap_or(prefs.pranks);
    })
    .await
}

/// Settings, the pet menu and the tray all change the same device preference.
pub(crate) async fn update_avatar(
    app: &AppHandle,
    change: impl FnOnce(&mut AvatarPrefs) + Send,
) -> Result<AvatarPrefs, String> {
    let shell = app.state::<Mutex<Shell>>();
    let mut shell = shell.lock().await;
    let mut prefs = shell.avatar();
    let previous_screen = prefs.single_screen;
    change(&mut prefs);
    prefs.pranks &= prefs.shown;
    prefs.place = app.state::<avatar::Stand>().place().or(prefs.place);
    let saved = shell.save_avatar(prefs);
    // A native checkbox toggles before its click handler. Restore the actual
    // saved value even if writing the preferences failed.
    if previous_screen != prefs.single_screen {
        crate::startup::sync_screen_choice(app, shell.avatar().single_screen);
    }
    saved?;
    if !prefs.pranks {
        crate::prank::dismiss(app);
    }
    let done = if prefs.shown {
        avatar::show(app, prefs)
    } else {
        avatar::close(app)
    };
    watch::refresh(app);
    if let Err(error) = app.emit("avatar-changed", prefs) {
        tracing::warn!(%error, "a window missed the new size");
    }
    done.map_err(|error| format!("無法顯示角色：{error}"))?;
    Ok(prefs)
}

/// Goes for a walk, when it can. `share` is how much of the room to use, to the
/// left below zero.
#[tauri::command]
pub async fn avatar_walk(app: AppHandle, share: f64) -> Result<Option<Outing>, String> {
    Ok(stroll::set_off(&app, share))
}

/// A manual drag takes precedence over pending animation frames.
#[tauri::command]
pub async fn avatar_drag(window: tauri::WebviewWindow, x: f64, y: f64) -> Result<(), String> {
    if window.label() != "avatar" || !x.is_finite() || !y.is_finite() {
        return Err("invalid avatar drag".into());
    }
    let stand = window.state::<avatar::Stand>();
    stand.halt();
    if stand.bounded() {
        return avatar::drag_inside(&window, x, y).map_err(|error| error.to_string());
    }
    let cursor = window
        .cursor_position()
        .map_err(|error| error.to_string())?;
    let scale = window.scale_factor().map_err(|error| error.to_string())?;
    let at = tauri::PhysicalPosition::new(
        (cursor.x - x * scale).round() as i32,
        (cursor.y - y * scale).round() as i32,
    );
    crate::place::shift(&window, at, scale).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn avatar_halt(app: AppHandle) -> Result<(), String> {
    app.state::<avatar::Stand>().halt();
    Ok(())
}

/// Not on the main thread, where it would overtake the steps of a walk.
#[tauri::command]
pub async fn avatar_bubble(app: AppHandle, shown: bool) -> Result<(), String> {
    avatar::set_bubble(&app, shown).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn avatar_menu(app: AppHandle, shell: Shared<'_>) -> Result<(), String> {
    let shell = shell.lock().await;
    let name = shell.theme()?.manifest.name;
    let is_watching = shell.watch().enabled;
    let prefs = shell.avatar();
    drop(shell);
    app.state::<avatar::Stand>().halt();
    let handle = app.clone();
    // Menus belong to the main thread.
    app.run_on_main_thread(move || {
        if let Err(error) = avatar::menu(&handle, &name, is_watching, prefs) {
            tracing::warn!(%error, "the menu did not open");
        }
    })
    .map_err(|error| error.to_string())
}

/// Brings the main window forward, on the conversation asked for.
#[tauri::command]
pub fn open_main(app: AppHandle, conversation: Option<String>) -> Result<(), String> {
    crate::open_main(&app);
    app.emit_to("main", "open-conversation", conversation)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod dictation_tests {
    use super::*;

    #[tokio::test]
    async fn only_main_and_quick_can_reach_the_shared_local_transcriber() {
        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{method, path},
        };
        let stub = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/audio/transcriptions"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"text": "你好"})),
            )
            .expect(2)
            .mount(&stub)
            .await;
        let config = loki_providers::OpenAiTranscriberConfig {
            base_url: format!("{}/v1", stub.uri()),
            model: "default".into(),
            language: None,
            traditional: false,
            api_key_env: None,
        };
        let mock = loki_providers::OpenAiTranscriber::new(config, None).unwrap();
        let ear = LocalEar(Mutex::new(Some(std::sync::Arc::new(mock))));
        let wav = STANDARD.encode(b"RIFF");
        for label in ["main", "quick"] {
            assert_eq!(transcribe_local(label, &ear, &wav).await.unwrap(), "你好");
        }
        for label in ["avatar", "studio", "quick-preview", ""] {
            assert_eq!(
                transcribe_local(label, &ear, &wav).await.unwrap_err(),
                "這個視窗無法使用本機聽寫"
            );
        }
        assert_eq!(
            transcribe_local("quick", &ear, "!").await.unwrap_err(),
            "錄音格式錯誤"
        );
        assert_eq!(
            transcribe_local("quick", &ear, &"a".repeat(2_700_001))
                .await
                .unwrap_err(),
            "錄音過長，請分段聽寫"
        );
    }

    #[tokio::test]
    #[ignore = "requires an isolated LOKI_HELPERS_DIR and a synthetic LOKI_TEST_WAV"]
    async fn quick_and_main_agree_with_the_local_hearing_helper() {
        assert!(std::env::var_os("LOKI_HELPERS_DIR").is_some());
        let wav = std::fs::read(std::env::var_os("LOKI_TEST_WAV").unwrap()).unwrap();
        let audio = STANDARD.encode(wav);
        let ear = LocalEar::default();
        let quick = transcribe_local("quick", &ear, &audio).await.unwrap();
        assert!(!quick.trim().is_empty());
        assert_eq!(quick, transcribe_local("main", &ear, &audio).await.unwrap());
    }
}
