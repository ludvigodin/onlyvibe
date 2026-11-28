mod actions;
mod commands;
mod error;
mod git;
mod persistence;
mod repository;
mod semantic;
mod state;
mod world;

use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            use tauri::Manager;
            let app_data = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");
            std::fs::create_dir_all(&app_data)?;
            let db_path = persistence::Database::default_path(&app_data);
            let state = AppState::new(db_path)?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::open_repository,
            commands::get_repository_status,
            commands::create_walk,
            commands::load_walk,
            commands::save_walk,
            commands::generate_chunk,
            commands::collect_object,
            commands::execute_action,
            commands::check_git,
            commands::resume_last_session,
            commands::get_openai_key_status,
            commands::set_openai_key,
            commands::clear_openai_key,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Walkvibe");
}
