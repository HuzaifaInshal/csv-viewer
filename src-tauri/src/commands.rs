use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

use crate::csv_engine::types::{
    CellEditResult, ColumnFilter, DistinctValuesResponse, EditStateInfo, ExportResult, FileInfo,
    FindMatch, JumpRowResult, ProgressPayload, QueryResultInfo, RowSliceResponse, SortSpec,
};
use crate::csv_engine::AppEngine;

pub struct SharedEngine(pub Arc<AppEngine>);

fn emit_progress(app: &AppHandle, op: &str, percent: f64, message: &str) {
    let _ = app.emit(
        "csv-progress",
        ProgressPayload {
            operation: op.to_string(),
            percent,
            message: message.to_string(),
        },
    );
}

#[tauri::command]
pub async fn open_csv_file(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    path: String,
    delimiter: Option<String>,
    has_header: Option<bool>,
) -> Result<FileInfo, String> {
    let eng = Arc::clone(&engine.0);
    let delim_byte = delimiter.and_then(|d| d.as_bytes().first().copied());
    let header_flag = has_header.unwrap_or(true);

    tauri::async_runtime::spawn_blocking(move || {
        let mut last_pct = -10.0f64;
        eng.open_file(&path, delim_byte, header_flag, |pct, msg| {
            if pct - last_pct >= 2.5 || pct >= 99.9 {
                last_pct = pct;
                emit_progress(&app, "open", pct, msg);
            }
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn get_rows(
    engine: State<'_, SharedEngine>,
    start_view_row: u64,
    count: usize,
) -> Result<RowSliceResponse, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || eng.get_rows(start_view_row, count))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn apply_query(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    filters: Vec<ColumnFilter>,
    sort: Option<SortSpec>,
) -> Result<QueryResultInfo, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        emit_progress(&app, "query", 15.0, "Filtering & sorting rows...");
        let res = eng.apply_query(filters, sort, |pct| {
            emit_progress(&app, "query", pct, "Processing rows...");
        });
        res
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn get_distinct_values(
    engine: State<'_, SharedEngine>,
    col_idx: usize,
    search: String,
    limit: Option<usize>,
) -> Result<DistinctValuesResponse, String> {
    let eng = Arc::clone(&engine.0);
    let lim = limit.unwrap_or(500);
    tauri::async_runtime::spawn_blocking(move || eng.get_distinct_values(col_idx, &search, lim))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn jump_to_row(
    engine: State<'_, SharedEngine>,
    row_number_1based: u64,
    by_original: bool,
) -> Result<JumpRowResult, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || eng.jump_to_row(row_number_1based, by_original))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn edit_cell(
    engine: State<'_, SharedEngine>,
    orig_row: u64,
    col_idx: usize,
    new_value: String,
) -> Result<CellEditResult, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || eng.edit_cell(orig_row, col_idx, new_value))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn undo_edit(engine: State<'_, SharedEngine>) -> Result<Option<CellEditResult>, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || eng.undo())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn redo_edit(engine: State<'_, SharedEngine>) -> Result<Option<CellEditResult>, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || eng.redo())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn discard_edits(engine: State<'_, SharedEngine>) -> Result<EditStateInfo, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || eng.discard_edits())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn save_csv_file(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    target_path: Option<String>,
) -> Result<FileInfo, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let mut last_pct = -10.0f64;
        eng.save_file(target_path.as_deref(), |pct| {
            if pct - last_pct >= 5.0 || pct >= 99.9 {
                last_pct = pct;
                emit_progress(&app, "save", pct, "Saving CSV safely...");
            }
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn find_next(
    engine: State<'_, SharedEngine>,
    query: String,
    start_view_row: u64,
    start_col: usize,
    backward: bool,
) -> Result<FindMatch, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        eng.find_next(&query, start_view_row, start_col, backward)
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn export_view(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    dest_path: String,
    format: String,
) -> Result<ExportResult, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let mut last_pct = -10.0f64;
        eng.export_view(&dest_path, &format, |pct| {
            if pct - last_pct >= 4.0 || pct >= 99.9 {
                last_pct = pct;
                emit_progress(&app, "export", pct, "Exporting view...");
            }
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub fn cancel_operation(engine: State<'_, SharedEngine>) {
    engine.0.cancel_current();
}
