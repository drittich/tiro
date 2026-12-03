// No console window on Windows release builds; harmless elsewhere.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod asking;
mod commands;
mod embedding;
mod jobs;
mod notes;
mod platform;
mod recorder;
mod screenshot_protocol;
mod search;
mod settings;
mod transcription;

// The desktop's Linux-only parts. The phone (Android) gets its own capture, notification and secret store instead.
#[cfg(target_os = "linux")]
mod capture;
#[cfg(target_os = "linux")]
mod detection;
#[cfg(target_os = "linux")]
mod kwin;
// Local transcription: the phone is cloud-only, so whisper.cpp isn't built for it.
#[cfg(target_os = "linux")]
mod local;
#[cfg(target_os = "linux")]
mod screenshots;
#[cfg(target_os = "linux")]
mod single_instance;
#[cfg(target_os = "linux")]
mod streams;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(target_os = "linux")]
mod updates;
#[cfg(target_os = "linux")]
mod window_state;

use std::sync::{Arc, Mutex};

use tiro_core::acks::Acks;
use tiro_core::platform::Platform;
use tauri::{Emitter, Manager};

use recorder::AppState;

/// Something was added to the spend ledger; carries the Meeting's id, or null. Matches `EVENTS.spend` in src/lib/api.ts.
const SPEND_EVENT: &str = "spend";

#[cfg(target_os = "linux")]
fn main() {
    // WebKitGTK's DMA-BUF renderer kills the app with "Error 71 (Protocol error) dispatching to Wayland
    // display" on NVIDIA under Wayland. Set before GTK starts and before any other thread exists.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    // GTK reports this as the Wayland app id, which KDE matches against the installed Tiro.desktop for the
    // window's title bar and taskbar icons. It defaults to the binary name, "tiro", which matches nothing.
    glib::set_prgname(Some("Tiro"));

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    // Before touching the Meeting store: a second copy would mark the running copy's recording interrupted.
    let Some(_instance_lock) = single_instance::acquire() else {
        single_instance::report_already_running();
        return;
    };

    run(Platform::linux());
}

/// The phone doesn't start Tiro from a binary: the Android app opens through Tauri's mobile entry point, which is
/// to hand [`run`] the Android platform. Until that exists, the Android build only checks that the shared shell
/// compiles.
#[cfg(target_os = "android")]
fn main() {}

/// Opens the Meeting store in `platform`'s data folder and runs the app until it quits.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn run(platform: Platform) {
    platform::init(platform);
    let data = &platform::get().data;
    let store = Arc::new(data.open_store().expect("open the Meeting store"));
    // The index is only a cache of the folders (ADR-0005), so refresh it on every launch.
    if let Err(e) = store.rebuild_index() {
        tracing::warn!("could not rebuild the Meeting index: {e}");
    }
    // Only this process records, so anything still marked recording or transcribing was cut short.
    if let Err(e) = store.mark_interrupted() {
        tracing::warn!("could not mark interrupted Meetings: {e}");
    }
    // Thin Screenshots kept before ticket 26, once. Only Meetings that exist now: capture marks the ones it starts.
    #[cfg(target_os = "linux")]
    match store.list() {
        Ok(meetings) => screenshots::thin_in_background(meetings),
        Err(e) => tracing::warn!("could not list Meetings to thin their screenshots: {e}"),
    }

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(screenshot_protocol::SCHEME, {
            let store = store.clone();
            move |_ctx, request, responder| {
                let store = store.clone();
                std::thread::spawn(move || responder.respond(screenshot_protocol::serve(&store, &request)));
            }
        })
        .manage(AppState {
            store,
            spend: Arc::new(data.spend_ledger()),
            active: Mutex::new(None),
            jobs: Mutex::default(),
            acks: Acks::default(),
            indexing: Mutex::default(),
            meaning: Arc::default(),
            embedding: Default::default(),
            conversation: Default::default(),
        });
    #[cfg(target_os = "linux")]
    let builder = builder
        .manage(window_state::Tracked::default())
        .manage(updates::Updates::default())
        .manage(local::Downloads::default())
        .on_window_event(|window, event| {
            window_state::track(window, event);
            // Closing the window hides it to the tray; Quit lives in the tray menu.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                window_state::save(window.app_handle());
                let _ = window.hide();
            }
        });
    builder
        .setup(|app| {
            let handle = app.handle().clone();
            app.state::<AppState>().spend.on_record(move |entry| {
                let _ = handle.emit(SPEND_EVENT, &entry.meeting_id);
            });
            #[cfg(target_os = "linux")]
            {
                tray::build(app.handle())?;
                if let Some(window) = app.get_webview_window("main") {
                    window.set_title(&format!("Tiro v{}", env!("CARGO_PKG_VERSION")))?;
                    window_state::restore(&window);
                }
                // The window starts hidden (tauri.conf.json); the login autostart entry passes --hidden to stay in
                // the tray.
                if !std::env::args().any(|arg| arg == "--hidden") {
                    tray::show_window(app.handle(), None);
                }
                detection::spawn(app.handle().clone());
            }
            jobs::tag_in_background(app.handle().clone());
            // Every Meeting indexed from now on is embedded again; only its changed Passages cost anything.
            let handle = app.handle().clone();
            app.state::<AppState>().store.on_indexed(move |id| embedding::enqueue(&handle, [id.to_owned()]));
            embedding::spawn_worker(app.handle().clone());
            search::index_in_background(app.handle().clone());
            #[cfg(target_os = "linux")]
            {
                updates::spawn(app.handle().clone());
                local::log_devices_in_background();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(target_os = "linux")]
            commands::start_recording,
            commands::stop_recording,
            commands::active_meeting,
            commands::list_meetings,
            commands::transcript,
            commands::meeting_screenshots,
            commands::delete_screenshot,
            commands::get_settings,
            commands::save_settings,
            #[cfg(target_os = "linux")]
            commands::list_microphones,
            commands::save_summary_settings,
            #[cfg(target_os = "linux")]
            commands::set_autostart,
            #[cfg(target_os = "linux")]
            commands::set_meeting_screenshots,
            commands::list_fonts,
            commands::save_appearance,
            commands::meeting_summary,
            commands::summarize,
            commands::meeting_spend,
            commands::spend_summary,
            commands::retry_failed_chunks,
            commands::set_title,
            commands::delete_meeting,
            commands::export_default_path,
            commands::export_meeting,
            commands::notes,
            commands::save_notes,
            commands::notes_flushed,
            commands::search,
            commands::index_meeting,
            commands::indexing_progress,
            commands::embedding_progress,
            commands::ask_off,
            commands::ask,
            commands::new_conversation,
            #[cfg(target_os = "linux")]
            commands::update_status,
            #[cfg(target_os = "linux")]
            commands::set_check_for_updates,
            #[cfg(target_os = "linux")]
            commands::install_update,
            #[cfg(target_os = "linux")]
            commands::local_status,
            #[cfg(target_os = "linux")]
            commands::download_local_model,
            #[cfg(target_os = "linux")]
            commands::cancel_local_download,
            #[cfg(target_os = "linux")]
            commands::delete_local_model,
        ])
        .build(tauri::generate_context!())
        .expect("build the Tauri app")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                #[cfg(target_os = "linux")]
                window_state::save(app);
                recorder::stop(app, &app.state::<AppState>());
            }
        });
}
