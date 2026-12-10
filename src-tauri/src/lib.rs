pub mod commands;
pub mod csv_engine;

use std::sync::Arc;
use commands::SharedEngine;
use csv_engine::AppEngine;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let engine = SharedEngine(Arc::new(AppEngine::new()));

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(engine)
        .invoke_handler(tauri::generate_handler![
            commands::open_csv_file,
            commands::get_rows,
            commands::apply_query,
            commands::get_distinct_values,
            commands::jump_to_row,
            commands::edit_cell,
            commands::undo_edit,
            commands::redo_edit,
            commands::discard_edits,
            commands::save_csv_file,
            commands::find_next,
            commands::export_view,
            commands::cancel_operation,
        ])
        .run(tauri::generate_context!())
        .expect("error while running GridScale CSV");
}
