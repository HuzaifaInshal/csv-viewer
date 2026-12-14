pub mod delta;
pub mod export;
pub mod indexer;
pub mod query;
pub mod reader;
pub mod types;

use memmap2::Mmap;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use delta::DeltaOverlay;
use indexer::{build_index, detect_bom_and_encoding, maybe_transcode_utf16, IndexedCsv};
use reader::{locate_row_slice, next_record_bounds, parse_record_fields, read_merged_cell};
use types::{
    CellEditResult, ColumnFilter, DistinctValuesResponse, EditStateInfo, ExportResult, FileInfo,
    FindMatch, GridRow, JumpRowResult, QueryResultInfo, RowSliceResponse, SortSpec,
    CHECKPOINT_STRIDE,
};

pub struct CsvSession {
    pub original_path: PathBuf,
    pub mapped_path: PathBuf,
    pub file_size_bytes: u64,
    pub mmap: Mmap,
    pub index: IndexedCsv,
    pub delta: DeltaOverlay,
    pub filters: Vec<ColumnFilter>,
    pub sort: Option<SortSpec>,
    pub active_rows: Option<Vec<u32>>,
    /// Rows matching every filter except one column. Used to populate that
    /// column's filter checklist with all of its values (Excel behavior).
    pub distinct_rows_cache: HashMap<usize, Vec<u32>>,
    pub load_time_ms: u64,
}

impl Drop for CsvSession {
    fn drop(&mut self) {
        if let Some(ref tmp) = self.index.temp_utf8_path {
            let _ = std::fs::remove_file(tmp);
        }
    }
}

pub struct AppEngine {
    pub session: RwLock<Option<CsvSession>>,
    pub cancel_flag: Arc<AtomicBool>,
}

impl Default for AppEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AppEngine {
    pub fn new() -> Self {
        Self {
            session: RwLock::new(None),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel_current(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn open_file<F>(
        &self,
        path_str: &str,
        delimiter_override: Option<u8>,
        has_header: bool,
        mut on_progress: F,
    ) -> Result<FileInfo, String>
    where
        F: FnMut(f64, &str),
    {
        self.cancel_flag.store(false, Ordering::Relaxed);
        let start = Instant::now();
        let original_path = PathBuf::from(path_str);
        if !original_path.exists() {
            return Err(format!("File not found: {path_str}"));
        }
        let metadata = std::fs::metadata(&original_path)
            .map_err(|e| format!("Cannot read file metadata: {e}"))?;
        let file_size_bytes = metadata.len();

        on_progress(2.0, "Inspecting file encoding and delimiter...");

        // Read first 64KB sample for BOM / encoding detection
        let mut head_buf = vec![0u8; 65536.min(file_size_bytes as usize)];
        {
            use std::io::Read;
            let mut f = File::open(&original_path)
                .map_err(|e| format!("Failed to open file: {e}"))?;
            let n = f
                .read(&mut head_buf)
                .map_err(|e| format!("Failed to read file header: {e}"))?;
            head_buf.truncate(n);
        }

        let (bom_len, encoding, enc_name, needs_utf16_transcode) =
            detect_bom_and_encoding(&head_buf);

        let (mapped_path, effective_bom, effective_encoding, temp_utf8_path) =
            if needs_utf16_transcode {
                on_progress(10.0, "Converting UTF-16 file for fast indexing...");
                let tmp = maybe_transcode_utf16(&original_path, bom_len, encoding)?;
                (tmp.clone(), 0usize, encoding_rs::UTF_8, Some(tmp))
            } else {
                (original_path.clone(), bom_len, encoding, None)
            };

        let file = File::open(&mapped_path)
            .map_err(|e| format!("Failed to open file for mapping: {e}"))?;
        let mmap = unsafe { Mmap::map(&file) }
            .map_err(|e| format!("Memory mapping failed: {e}"))?;

        let progress_bytes = AtomicU64::new(0);
        let mut index = build_index(
            &mmap,
            effective_bom,
            effective_encoding,
            enc_name.to_string(),
            delimiter_override,
            has_header,
            &self.cancel_flag,
            &progress_bytes,
            |pct| {
                on_progress(pct, "Indexing rows...");
            },
        )?;
        index.temp_utf8_path = temp_utf8_path;

        let load_time_ms = start.elapsed().as_millis() as u64;
        let new_session = CsvSession {
            original_path,
            mapped_path,
            file_size_bytes,
            mmap,
            index,
            delta: DeltaOverlay::new(),
            filters: Vec::new(),
            sort: None,
            active_rows: None,
            distinct_rows_cache: HashMap::new(),
            load_time_ms,
        };

        let info = build_file_info(&new_session);
        *self.session.write() = Some(new_session);
        Ok(info)
    }

    pub fn get_rows(&self, start_view_row: u64, count: usize) -> Result<RowSliceResponse, String> {
        let guard = self.session.read();
        let s = guard.as_ref().ok_or("No file is currently open")?;

        let total_visible = s
            .active_rows
            .as_ref()
            .map(|r| r.len() as u64)
            .unwrap_or(s.index.total_rows);

        if start_view_row >= total_visible || count == 0 {
            return Ok(RowSliceResponse {
                start_view_row,
                total_visible_rows: total_visible,
                rows: Vec::new(),
            });
        }

        let end_view_row = (start_view_row + count as u64).min(total_visible);
        let num_cols = s.index.columns.len();
        let has_edits = s.delta.has_edits();
        let mut rows = Vec::with_capacity((end_view_row - start_view_row) as usize);

        if let Some(ref active) = s.active_rows {
            for view_row in start_view_row..end_view_row {
                let orig_row = active[view_row as usize] as u64;
                let mut cells = if let Some((rec_start, rec_end)) = locate_row_slice(
                    &s.mmap,
                    &s.index.checkpoints,
                    CHECKPOINT_STRIDE,
                    orig_row,
                    s.index.delimiter,
                ) {
                    parse_record_fields(
                        &s.mmap[rec_start..rec_end],
                        s.index.delimiter,
                        s.index.encoding,
                    )
                } else {
                    Vec::new()
                };
                if cells.len() < num_cols {
                    cells.resize(num_cols, String::new());
                }

                let mut edited_cols = Vec::new();
                if has_edits {
                    edited_cols = s.delta.edited_cols_for_row(orig_row);
                    for &c in &edited_cols {
                        if let Some(v) = s.delta.get(orig_row, c) {
                            if c >= cells.len() {
                                cells.resize(c + 1, String::new());
                            }
                            cells[c] = v.to_string();
                        }
                    }
                }

                rows.push(GridRow {
                    view_row,
                    orig_row,
                    cells,
                    edited_cols,
                });
            }
        } else {
            // Sequential fast path for unfiltered browsing
            let mut pos = locate_row_slice(
                &s.mmap,
                &s.index.checkpoints,
                CHECKPOINT_STRIDE,
                start_view_row,
                s.index.delimiter,
            )
            .map(|(st, _)| st)
            .unwrap_or(s.mmap.len());

            for view_row in start_view_row..end_view_row {
                if pos >= s.mmap.len() {
                    break;
                }
                let (rec_end, next_pos) =
                    next_record_bounds(&s.mmap, pos, s.index.delimiter);
                let mut cells = parse_record_fields(
                    &s.mmap[pos..rec_end],
                    s.index.delimiter,
                    s.index.encoding,
                );
                if cells.len() < num_cols {
                    cells.resize(num_cols, String::new());
                }

                let mut edited_cols = Vec::new();
                if has_edits {
                    edited_cols = s.delta.edited_cols_for_row(view_row);
                    for &c in &edited_cols {
                        if let Some(v) = s.delta.get(view_row, c) {
                            if c >= cells.len() {
                                cells.resize(c + 1, String::new());
                            }
                            cells[c] = v.to_string();
                        }
                    }
                }

                rows.push(GridRow {
                    view_row,
                    orig_row: view_row,
                    cells,
                    edited_cols,
                });
                pos = next_pos;
            }
        }

        Ok(RowSliceResponse {
            start_view_row,
            total_visible_rows: total_visible,
            rows,
        })
    }

    pub fn apply_query<F>(
        &self,
        filters: Vec<ColumnFilter>,
        sort: Option<SortSpec>,
        mut on_progress: F,
    ) -> Result<QueryResultInfo, String>
    where
        F: FnMut(f64),
    {
        self.cancel_flag.store(false, Ordering::Relaxed);
        let mut guard = self.session.write();
        let s = guard.as_mut().ok_or("No file is currently open")?;

        let (active_rows, elapsed_ms) = query::execute_query(
            &s.mmap,
            &s.index,
            &s.delta,
            &filters,
            sort.as_ref(),
            &self.cancel_flag,
            &mut on_progress,
        )?;

        let is_filtered = filters.iter().any(query::is_filter_active);
        s.filters = filters;
        s.sort = sort.clone();
        s.active_rows = active_rows;
        s.distinct_rows_cache.clear();

        let visible_rows = s
            .active_rows
            .as_ref()
            .map(|r| r.len() as u64)
            .unwrap_or(s.index.total_rows);

        Ok(QueryResultInfo {
            visible_rows,
            total_rows: s.index.total_rows,
            is_filtered,
            sort,
            elapsed_ms,
        })
    }

    pub fn get_distinct_values(
        &self,
        col_idx: usize,
        search: &str,
        limit: usize,
    ) -> Result<DistinctValuesResponse, String> {
        let mut guard = self.session.write();
        let s = guard.as_mut().ok_or("No file is currently open")?;

        // Excel shows every value of the column being filtered, even if that
        // column already has a filter applied. Only filters on *other* columns
        // narrow the checklist. Using the fully-filtered `active_rows` here was
        // why an active column lost all of its other dropdown options.
        let own_filter_active = s
            .filters
            .iter()
            .any(|f| f.col_idx == col_idx && query::is_filter_active(f));

        let mut own_rows: Option<Vec<u32>> = None;
        if own_filter_active {
            let other_filters: Vec<ColumnFilter> = s
                .filters
                .iter()
                .filter(|f| f.col_idx != col_idx)
                .cloned()
                .collect();
            let other_filters_active = other_filters.iter().any(query::is_filter_active);

            if other_filters_active {
                if let Some(rows) = s.distinct_rows_cache.get(&col_idx) {
                    own_rows = Some(rows.clone());
                } else {
                    let cancel = AtomicBool::new(false);
                    let (rows, _) = query::execute_query(
                        &s.mmap,
                        &s.index,
                        &s.delta,
                        &other_filters,
                        None,
                        &cancel,
                        |_| {},
                    )?;
                    let rows = rows.unwrap_or_else(|| (0..s.index.total_rows as u32).collect());
                    s.distinct_rows_cache.insert(col_idx, rows.clone());
                    own_rows = Some(rows);
                }
            }
            // If no other filter is active, `None` means "scan every row".
        }

        let active_rows = if own_filter_active {
            own_rows.as_deref()
        } else {
            s.active_rows.as_deref()
        };

        Ok(query::get_distinct_values(
            &s.mmap,
            &s.index,
            &s.delta,
            active_rows,
            col_idx,
            search,
            limit,
        ))
    }

    pub fn jump_to_row(&self, row_number_1based: u64, by_original: bool) -> Result<JumpRowResult, String> {
        let guard = self.session.read();
        let s = guard.as_ref().ok_or("No file is currently open")?;

        if s.index.total_rows == 0 {
            return Ok(JumpRowResult {
                found: false,
                view_row: 0,
                orig_row: 0,
            });
        }

        let target_0 = row_number_1based.saturating_sub(1);

        if let Some(ref active) = s.active_rows {
            if active.is_empty() {
                return Ok(JumpRowResult {
                    found: false,
                    view_row: 0,
                    orig_row: 0,
                });
            }
            if by_original {
                let target_u32 = target_0.min(u32::MAX as u64) as u32;
                // If no sort is applied, active is sorted ascending, so binary search works!
                if s.sort.is_none() {
                    if let Ok(idx) = active.binary_search(&target_u32) {
                        return Ok(JumpRowResult {
                            found: true,
                            view_row: idx as u64,
                            orig_row: target_0,
                        });
                    }
                    return Ok(JumpRowResult {
                        found: false,
                        view_row: 0,
                        orig_row: target_0,
                    });
                } else {
                    if let Some((idx, _)) = active.iter().enumerate().find(|(_, &r)| r == target_u32)
                    {
                        return Ok(JumpRowResult {
                            found: true,
                            view_row: idx as u64,
                            orig_row: target_0,
                        });
                    }
                    return Ok(JumpRowResult {
                        found: false,
                        view_row: 0,
                        orig_row: target_0,
                    });
                }
            } else {
                let clamped = target_0.min((active.len() - 1) as u64);
                return Ok(JumpRowResult {
                    found: true,
                    view_row: clamped,
                    orig_row: active[clamped as usize] as u64,
                });
            }
        } else {
            let clamped = target_0.min(s.index.total_rows - 1);
            Ok(JumpRowResult {
                found: true,
                view_row: clamped,
                orig_row: clamped,
            })
        }
    }

    pub fn edit_cell(
        &self,
        orig_row: u64,
        col_idx: usize,
        new_value: String,
    ) -> Result<CellEditResult, String> {
        let mut guard = self.session.write();
        let s = guard.as_mut().ok_or("No file is currently open")?;

        let (base_val, _) = read_merged_cell(
            &s.mmap,
            &s.index.checkpoints,
            CHECKPOINT_STRIDE,
            orig_row,
            col_idx,
            s.index.delimiter,
            s.index.encoding,
            &s.delta,
        )
        .ok_or("Row out of bounds")?;

        s.delta.apply_edit(orig_row, col_idx, base_val, new_value.clone());
        s.distinct_rows_cache.clear();
        let is_modified = s.delta.is_cell_modified(orig_row, col_idx);
        Ok(CellEditResult {
            edit_state: s.delta.state_info(),
            orig_row,
            col_idx,
            value: new_value,
            is_modified,
        })
    }

    pub fn undo(&self) -> Result<Option<CellEditResult>, String> {
        let mut guard = self.session.write();
        let s = guard.as_mut().ok_or("No file is currently open")?;
        if let Some((orig_row, col_idx, value, is_modified)) = s.delta.undo() {
            s.distinct_rows_cache.clear();
            Ok(Some(CellEditResult {
                edit_state: s.delta.state_info(),
                orig_row,
                col_idx,
                value,
                is_modified,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn redo(&self) -> Result<Option<CellEditResult>, String> {
        let mut guard = self.session.write();
        let s = guard.as_mut().ok_or("No file is currently open")?;
        if let Some((orig_row, col_idx, value, is_modified)) = s.delta.redo() {
            s.distinct_rows_cache.clear();
            Ok(Some(CellEditResult {
                edit_state: s.delta.state_info(),
                orig_row,
                col_idx,
                value,
                is_modified,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn discard_edits(&self) -> Result<EditStateInfo, String> {
        let mut guard = self.session.write();
        let s = guard.as_mut().ok_or("No file is currently open")?;
        s.delta.clear();
        s.distinct_rows_cache.clear();
        Ok(s.delta.state_info())
    }

    pub fn save_file<F>(&self, target_path_opt: Option<&str>, mut on_progress: F) -> Result<FileInfo, String>
    where
        F: FnMut(f64),
    {
        let mut guard = self.session.write();
        let s = guard.as_mut().ok_or("No file is currently open")?;

        let target_path = target_path_opt
            .map(PathBuf::from)
            .unwrap_or_else(|| s.original_path.clone());

        let parent = target_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temp_name = format!(
            ".gridscale_save_{}_{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        let temp_path = parent.join(temp_name);

        if let Err(e) =
            export::save_full_csv_with_delta(&s.mmap, &s.index, &s.delta, &temp_path, &mut on_progress)
        {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }

        // Critical on Windows: drop existing Mmap before replacing the target file
        let old_delim = s.index.delimiter;
        let old_has_header = s.index.has_header;
        let old_filters = s.filters.clone();
        let old_sort = s.sort.clone();

        // Replace mmap with an empty/dummy or drop session before rename
        *guard = None;

        if let Err(e) = std::fs::rename(&temp_path, &target_path) {
            // Try copy fallback if cross-device
            if std::fs::copy(&temp_path, &target_path).is_err() {
                let _ = std::fs::remove_file(&temp_path);
                return Err(format!("Failed to replace target file: {e}"));
            }
            let _ = std::fs::remove_file(&temp_path);
        }
        drop(guard);

        // Re-open the newly saved file and restore active filters/sort if any
        let path_str = target_path.to_string_lossy().to_string();
        let mut info = self.open_file(&path_str, Some(old_delim), old_has_header, |_, _| {})?;
        if !old_filters.is_empty() || old_sort.is_some() {
            let q = self.apply_query(old_filters, old_sort, |_| {})?;
            info.visible_rows = q.visible_rows;
            info.is_filtered = q.is_filtered;
            info.sort = q.sort;
        }
        Ok(info)
    }

    pub fn find_next(
        &self,
        query_str: &str,
        start_view_row: u64,
        start_col: usize,
        backward: bool,
    ) -> Result<FindMatch, String> {
        self.cancel_flag.store(false, Ordering::Relaxed);
        let guard = self.session.read();
        let s = guard.as_ref().ok_or("No file is currently open")?;
        Ok(query::find_next_match(
            &s.mmap,
            &s.index,
            &s.delta,
            s.active_rows.as_deref(),
            query_str,
            start_view_row,
            start_col,
            backward,
            &self.cancel_flag,
        ))
    }

    pub fn export_view<F>(
        &self,
        dest_path: &str,
        format: &str,
        mut on_progress: F,
    ) -> Result<ExportResult, String>
    where
        F: FnMut(f64),
    {
        self.cancel_flag.store(false, Ordering::Relaxed);
        let guard = self.session.read();
        let s = guard.as_ref().ok_or("No file is currently open")?;
        let dest = Path::new(dest_path);

        if format.eq_ignore_ascii_case("xlsx") {
            export::export_view_to_xlsx(
                &s.mmap,
                &s.index,
                &s.delta,
                s.active_rows.as_deref(),
                dest,
                &self.cancel_flag,
                &mut on_progress,
            )
        } else {
            export::export_view_to_csv(
                &s.mmap,
                &s.index,
                &s.delta,
                s.active_rows.as_deref(),
                dest,
                &self.cancel_flag,
                &mut on_progress,
            )
        }
    }
}

fn build_file_info(s: &CsvSession) -> FileInfo {
    let delim_str = match s.index.delimiter {
        b',' => "Comma (,)",
        b'\t' => "Tab (\\t)",
        b';' => "Semicolon (;)",
        b'|' => "Pipe (|)",
        _ => "Custom",
    }
    .to_string();

    let file_name = s
        .original_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| s.original_path.to_string_lossy().to_string());

    let visible_rows = s
        .active_rows
        .as_ref()
        .map(|r| r.len() as u64)
        .unwrap_or(s.index.total_rows);

    FileInfo {
        path: s.original_path.to_string_lossy().to_string(),
        file_name,
        file_size_bytes: s.file_size_bytes,
        total_rows: s.index.total_rows,
        visible_rows,
        delimiter: delim_str,
        encoding: s.index.encoding_name.clone(),
        has_header: s.index.has_header,
        columns: s.index.columns.clone(),
        load_time_ms: s.load_time_ms,
        is_filtered: s.filters.iter().any(query::is_filter_active),
        sort: s.sort.clone(),
    }
}
