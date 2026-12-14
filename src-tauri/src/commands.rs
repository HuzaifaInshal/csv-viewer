use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tauri::{Emitter, State, WebviewWindow};

use crate::csv_engine::types::{
    CellEditResult, ColumnFilter, DistinctValuesResponse, EditStateInfo, ExportResult, FileInfo,
    FindMatch, JumpRowResult, ProgressPayload, QueryResultInfo, RowSliceResponse, SortSpec,
};
use crate::csv_engine::AppEngine;

/// Every window gets its own independent CSV session so multiple files can be
/// open at the same time (Ctrl+N opens another window).
#[derive(Default)]
pub struct WindowEngines {
    engines: Mutex<HashMap<String, Arc<AppEngine>>>,
}

impl WindowEngines {
    fn for_window(&self, label: &str) -> Arc<AppEngine> {
        let mut engines = self
            .engines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        engines
            .entry(label.to_string())
            .or_insert_with(|| Arc::new(AppEngine::new()))
            .clone()
    }

    pub fn remove(&self, label: &str) {
        let mut engines = self
            .engines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        engines.remove(label);
    }
}

fn emit_progress(window: &WebviewWindow, op: &str, percent: f64, message: &str) {
    let _ = window.emit(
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
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    path: String,
    delimiter: Option<String>,
    has_header: Option<bool>,
) -> Result<FileInfo, String> {
    let eng = engines.for_window(window.label());
    let win = window.clone();
    let delim_byte = delimiter.and_then(|d| d.as_bytes().first().copied());
    let header_flag = has_header.unwrap_or(true);

    tauri::async_runtime::spawn_blocking(move || {
        let mut last_pct = -10.0f64;
        eng.open_file(&path, delim_byte, header_flag, |pct, msg| {
            if pct - last_pct >= 2.5 || pct >= 99.9 {
                last_pct = pct;
                emit_progress(&win, "open", pct, msg);
            }
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn get_rows(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    start_view_row: u64,
    count: usize,
) -> Result<RowSliceResponse, String> {
    let eng = engines.for_window(window.label());
    tauri::async_runtime::spawn_blocking(move || eng.get_rows(start_view_row, count))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn apply_query(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    filters: Vec<ColumnFilter>,
    sort: Option<SortSpec>,
) -> Result<QueryResultInfo, String> {
    let eng = engines.for_window(window.label());
    let win = window.clone();
    tauri::async_runtime::spawn_blocking(move || {
        emit_progress(&win, "query", 15.0, "Filtering & sorting rows...");
        eng.apply_query(filters, sort, |pct| {
            emit_progress(&win, "query", pct, "Processing rows...");
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn get_distinct_values(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    col_idx: usize,
    search: String,
    limit: Option<usize>,
) -> Result<DistinctValuesResponse, String> {
    let eng = engines.for_window(window.label());
    let lim = limit.unwrap_or(500);
    tauri::async_runtime::spawn_blocking(move || eng.get_distinct_values(col_idx, &search, lim))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn jump_to_row(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    row_number_1based: u64,
    by_original: bool,
) -> Result<JumpRowResult, String> {
    let eng = engines.for_window(window.label());
    tauri::async_runtime::spawn_blocking(move || eng.jump_to_row(row_number_1based, by_original))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn edit_cell(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    orig_row: u64,
    col_idx: usize,
    new_value: String,
) -> Result<CellEditResult, String> {
    let eng = engines.for_window(window.label());
    tauri::async_runtime::spawn_blocking(move || eng.edit_cell(orig_row, col_idx, new_value))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn undo_edit(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
) -> Result<Option<CellEditResult>, String> {
    let eng = engines.for_window(window.label());
    tauri::async_runtime::spawn_blocking(move || eng.undo())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn redo_edit(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
) -> Result<Option<CellEditResult>, String> {
    let eng = engines.for_window(window.label());
    tauri::async_runtime::spawn_blocking(move || eng.redo())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn discard_edits(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
) -> Result<EditStateInfo, String> {
    let eng = engines.for_window(window.label());
    tauri::async_runtime::spawn_blocking(move || eng.discard_edits())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn save_csv_file(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    target_path: Option<String>,
) -> Result<FileInfo, String> {
    let eng = engines.for_window(window.label());
    let win = window.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last_pct = -10.0f64;
        eng.save_file(target_path.as_deref(), |pct| {
            if pct - last_pct >= 5.0 || pct >= 99.9 {
                last_pct = pct;
                emit_progress(&win, "save", pct, "Saving CSV safely...");
            }
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn find_next(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    query: String,
    start_view_row: u64,
    start_col: usize,
    backward: bool,
) -> Result<FindMatch, String> {
    let eng = engines.for_window(window.label());
    tauri::async_runtime::spawn_blocking(move || {
        eng.find_next(&query, start_view_row, start_col, backward)
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn export_view(
    window: WebviewWindow,
    engines: State<'_, WindowEngines>,
    dest_path: String,
    format: String,
) -> Result<ExportResult, String> {
    let eng = engines.for_window(window.label());
    let win = window.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last_pct = -10.0f64;
        eng.export_view(&dest_path, &format, |pct| {
            if pct - last_pct >= 4.0 || pct >= 99.9 {
                last_pct = pct;
                emit_progress(&win, "export", pct, "Exporting view...");
            }
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub fn cancel_operation(window: WebviewWindow, engines: State<'_, WindowEngines>) {
    engines.for_window(window.label()).cancel_current();
}
