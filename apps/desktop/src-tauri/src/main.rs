//! The desktop shell: a window, a host running in the same process, and the
//! few things a web page cannot do for itself.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod archive;
mod audience;
mod avatar;
mod character_icon;
mod commands;
mod files;
mod helpers;
mod memory;
use loki_server::forms::model;
mod cli;
mod nearby;
mod notes;
mod obs;
mod pet;
mod place;
mod prefs;
mod privacy;
mod prompt_sync;
mod quick;
mod startup;
use loki_server::forms::running;
mod screen;
mod search;
mod shell;
mod stroll;
mod theme;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod update;
use loki_server::forms::voice;
mod prank;
mod vision;
mod watch;

use std::path::PathBuf;

use shell::Shell;
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, WindowEvent,
    webview::{PermissionKind, PermissionResponse},
};
use tokio::sync::Mutex;

/// Points the app at another folder, for trying things without your own data.
const DATA_DIR_ENV: &str = "LOKI_DATA_DIR";

fn open_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn hide_avatar(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(problem) = commands::update_avatar(&app, |prefs| prefs.shown = false).await {
            tracing::warn!(%problem, "the avatar stayed");
        }
        // Without the avatar a hidden window would leave nothing to click.
        open_main(&app);
    });
}

#[derive(Clone, Copy)]
enum AvatarToggle {
    Roam,
    SingleScreen,
    Prank,
}

fn toggle_avatar(app: &AppHandle, choice: AvatarToggle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let done = commands::update_avatar(&app, |prefs| match choice {
            AvatarToggle::SingleScreen => prefs.single_screen = !prefs.single_screen,
            AvatarToggle::Roam => prefs.roams = !prefs.roams,
            AvatarToggle::Prank => prefs.pranks = !prefs.pranks,
        })
        .await;
        if matches!(choice, AvatarToggle::Prank) && done.as_ref().is_ok_and(|prefs| prefs.pranks) {
            crate::prank::play(&app).await;
        }
        if let Err(problem) = done {
            tracing::warn!(%problem, "the avatar goes on as before");
        }
    });
}

fn toggle_watch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let shell = app.state::<Mutex<Shell>>();
        let watch = shell.lock().await.watch().clone();
        let next = prefs::WatchPrefs {
            enabled: !watch.enabled,
            ..watch
        };
        if let Err(problem) = watch::set_watch(app.clone(), shell, next).await {
            tracing::warn!(%problem, "watching did not change");
        }
    });
}

fn desktop_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

fn main() {
    #[cfg(windows)]
    if let Some(code) = update::recovery::run() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    if let Some(code) = uninstall::run() {
        std::process::exit(code);
    }
    if let Some(code) = cli::run() {
        std::process::exit(code);
    }
    tracing_subscriber::fmt().init();

    let app = tauri::Builder::default()
        // Only pages of this app are ever loaded. The system still asks once itself.
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Microphone if privacy::paused() => PermissionResponse::Deny,
            PermissionKind::Microphone => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            open_main(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            let data_dir = std::env::var_os(DATA_DIR_ENV)
                .map(PathBuf::from)
                .or_else(loki_server::default_data_dir)
                .ok_or("this system has no folder for app data")?;
            let pictures = archive::Archive(data_dir.clone());
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(error) = pictures.enforce_limit() {
                    tracing::warn!(%error, "could not trim remark pictures");
                }
            });
            app.manage(archive::Archive(data_dir.clone()));
            app.manage(Mutex::new(obs::Bridge::new(&data_dir)));
            app.manage(audience::Inbox::new(&data_dir));
            #[cfg(windows)]
            let update_dir = data_dir.clone();
            let mut shell = Shell::new(data_dir);
            let privacy_dir = shell.data_dir.clone();
            let only_avatar = startup::avatar_only(std::env::args_os().skip(1));
            if only_avatar {
                shell.show_for_login();
            }
            let prefs = shell.avatar();
            let shortcut = shell.shortcut().to_owned();
            let restart = shell.restart_signal.clone();
            app.manage(Mutex::new(shell));
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    restart.notified().await;
                    let shell = handle.state::<Mutex<Shell>>();
                    let mut shell = shell.lock().await;
                    match shell.restart_embedded().await {
                        Ok(session) => {
                            let _ = handle.emit("embedded-restarted", session);
                        }
                        Err(problem) => tracing::warn!(%problem, "cannot restart embedded host"),
                    }
                }
            });
            app.manage(avatar::Stand::default());
            app.manage(watch::Watch::default());
            app.manage(commands::SigningIn::default());
            app.manage(helpers::Downloads::default());
            app.manage(pet::Easel::default());
            app.manage(quick::Quick::default());
            app.manage(commands::LocalEar::default());
            privacy::start(app.handle(), privacy_dir);
            #[cfg(windows)]
            update::start(app.handle(), only_avatar, update_dir);
            if let Err(error) = startup::tray(app.handle(), prefs.single_screen) {
                tracing::warn!(%error, "the tray is unavailable");
            }
            app.manage(character_icon::Icons::default());
            character_icon::refresh(app.handle());
            obs::refresh(app.handle());
            quick::start(app.handle(), &shortcut);
            tauri::async_runtime::spawn(watch::run(app.handle().clone()));
            if prefs.shown {
                // The app is still of use without its avatar.
                if let Err(error) = avatar::show(app.handle(), prefs) {
                    tracing::error!(%error, "the avatar could not appear");
                    open_main(app.handle());
                }
            }
            if !only_avatar {
                open_main(app.handle());
            }
            Ok(())
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            privacy::MENU => privacy::toggle(app),
            avatar::OPEN => open_main(app),
            "tray-quick" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if quick::open_quick(handle.clone(), None).await.is_err() {
                        open_main(&handle);
                    }
                });
            }
            "tray-obs" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(problem) = avatar::studio(&handle) {
                        tracing::warn!(%problem, "OBS window could not be toggled");
                    }
                });
            }
            "tray-avatar" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let shown = avatar::window(&handle).is_none();
                    if let Err(problem) =
                        commands::update_avatar(&handle, |prefs| prefs.shown = shown).await
                    {
                        tracing::warn!(%problem, "avatar visibility could not change");
                        open_main(&handle);
                    }
                });
            }
            "tray-pass" => {
                let _ = startup::avatar_passthrough(app.clone(), true);
            }
            "tray-interact" => {
                if let Some(window) = avatar::window(app) {
                    let _ = window.set_ignore_cursor_events(false);
                }
            }
            avatar::HIDE => hide_avatar(app),
            avatar::WATCH => toggle_watch(app),
            avatar::ROAM => toggle_avatar(app, AvatarToggle::Roam),
            avatar::SINGLE_SCREEN => toggle_avatar(app, AvatarToggle::SingleScreen),
            avatar::PRANK => toggle_avatar(app, AvatarToggle::Prank),
            avatar::QUIT => app.exit(0),
            _ => {}
        })
        .on_window_event(|window, event| {
            let app = window.app_handle();
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                if app.get_webview_window("avatar").is_some() {
                    // The avatar stays and can bring the window back.
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    quick::close(app);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            privacy::privacy_status,
            privacy::set_privacy,
            startup::avatar_passthrough,
            startup::startup_mode,
            startup::set_startup,
            commands::session,
            #[cfg(windows)]
            update::update_status,
            #[cfg(windows)]
            update::update_configure,
            #[cfg(windows)]
            update::update_check,
            #[cfg(windows)]
            update::update_prepare,
            #[cfg(windows)]
            update::update_postpone,
            #[cfg(windows)]
            update::update_activity,
            audience::audience_read,
            audience::audience_hide,
            audience::audience_set,
            audience::audience_clear,
            obs::obs_status,
            obs::obs_set,
            obs::obs_pose,
            obs::obs_prank,
            notes::pick_notes,
            commands::server_command,
            nearby::find_hosts,
            commands::use_remote_host,
            commands::use_embedded_host,
            commands::settings,
            commands::apply_model,
            commands::set_sharing,
            commands::list_models,
            commands::model_capabilities,
            commands::probe_model,
            commands::codex_status,
            commands::codex_sign_in,
            commands::open_data_folder,
            prompt_sync::prompt_profile,
            commands::apply_memory,
            commands::apply_voice,
            commands::local_transcript,
            commands::release_local_ear,
            commands::speak_local,
            commands::preview_local_voice,
            commands::local_vram,
            commands::gpu_report,
            commands::vram_stress,
            commands::vram_budget,
            commands::apply_hearing,
            commands::apply_search,
            commands::apply_files,
            helpers::helper_status,
            helpers::helper_install,
            helpers::helper_pause,
            helpers::helper_remove,
            pet::pet_draw,
            pet::pet_status,
            pet::pet_cancel,
            pet::pet_import,
            pet::pet_character,
            pet::pet_use,
            commands::apply_commands,
            commands::set_dreaming,
            commands::pick_folder,
            commands::examine_reviewer,
            commands::theme,
            commands::themes,
            commands::theme_avatar,
            commands::use_theme,
            commands::save_theme,
            commands::import_sheet,
            commands::delete_theme,
            commands::set_avatar,
            prank::preview_prank,
            commands::avatar_bubble,
            commands::avatar_walk,
            commands::avatar_halt,
            commands::avatar_drag,
            commands::avatar_menu,
            commands::open_main,
            quick::set_shortcut,
            quick::open_quick,
            quick::get_quick_wake,
            quick::wake_listen_setting,
            quick::finish_quick_wake,
            quick::claim_quick_listen,
            quick::hide_quick,
            quick::size_quick,
            screen::game_windows,
            watch::set_watch,
            watch::game_cue,
            watch::look_now,
            watch::answer_look,
            watch::rate_remark,
            watch::remark_preferences,
            watch::undo_remark_preference,
            watch::last_look,
            archive::pending_remarks,
            archive::bind_remark,
            archive::remark_picture,
            archive::remark_threads,
            archive::forget_remarks,
            screen::can_show_screen,
            screen::capture_screens,
        ])
        .build(desktop_context());

    match app {
        Ok(app) => app.run(|app, event| match event {
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => open_main(app),
            RunEvent::Exit => {
                // Saves the partial reply before the process goes away.
                tauri::async_runtime::block_on(async {
                    app.state::<pet::Easel>().clear().await;
                    let state = app.state::<Mutex<Shell>>();
                    let mut shell = state.lock().await;
                    let avatar = shell.avatar();
                    let place = app.state::<avatar::Stand>().place().or(avatar.place);
                    if place != avatar.place {
                        let moved = prefs::AvatarPrefs { place, ..avatar };
                        if let Err(problem) = shell.save_avatar(moved) {
                            tracing::warn!(%problem, "the avatar's place was not kept");
                        }
                    }
                    shell.release_voice().await;
                    shell.stop_host().await;
                });
                #[cfg(windows)]
                update::on_exit(app);
            }
            _ => {}
        }),
        Err(error) => {
            tracing::error!(%error, "the app could not start");
            #[cfg(windows)]
            update::recovery::startup_failed();
            std::process::exit(1);
        }
    }
}
