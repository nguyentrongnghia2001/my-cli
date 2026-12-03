pub mod command_detection;
pub mod commands;
pub mod error;
pub mod events;
pub mod launcher;
pub mod pty_manager;
pub mod pty_process;
pub mod state_storage;
pub mod workspace;

use pty_manager::PtyManager;
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let pty_manager = PtyManager::new();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(pty_manager)
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if let Some(manager) = window.try_state::<PtyManager>() {
                    if !manager.is_exit_confirmed() && manager.running_count() > 0 {
                        api.prevent_close();
                        let _ = window.emit("app-close-requested", ());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::validate_workspace,
            commands::detect_profiles,
            commands::create_pane,
            commands::write_pane,
            commands::resize_pane,
            commands::close_pane,
            commands::close_all,
            commands::exit_application,
            commands::load_app_state,
            commands::save_app_state
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(manager) = app_handle.try_state::<PtyManager>() {
                    manager.close_all();
                }
            }
        });
}
