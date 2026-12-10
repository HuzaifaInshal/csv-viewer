use rust_xlsxwriter::Workbook;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::delta::DeltaOverlay;
use super::indexer::IndexedCsv;
use super::reader::{locate_row_slice, next_record_bounds, parse_record_fields};
use super::types::{ExportResult, CHECKPOINT_STRIDE, MAX_EXCEL_ROWS};

pub fn write_csv_field<W: Write>(
    w: &mut W,
    val: &str,
    delimiter: u8,
) -> std::io::Result<()> {
    let needs_quotes = val.as_bytes().iter().any(|&b| {
        b == delimiter || b == b'"' || b == b'\n' || b == b'\r'
    });
    if !needs_quotes {
        w.write_all(val.as_bytes())
    } else {
        w.write_all(b"\"")?;
        for b in val.bytes() {
            if b == b'"' {
                w.write_all(b"\"\"")?;
            } else {
                w.write_all(&[b])?;
            }
        }
        w.write_all(b"\"")
    }
}

pub fn save_full_csv_with_delta<F>(
    data: &[u8],
    index: &IndexedCsv,
    delta: &DeltaOverlay,
    dest_path: &Path,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(f64),
{
    let file = File::create(dest_path)
        .map_err(|e| format!("Could not create destination file: {e}"))?;
    let mut w = BufWriter::with_capacity(1024 * 1024, file);
    let num_cols = index.columns.len().max(delta.max_edited_col() + 1);

    // Write header if original had a header
    if index.has_header {
        for (i, col) in index.columns.iter().enumerate() {
            if i > 0 {
                w.write_all(&[index.delimiter])
                    .map_err(|e| format!("Write error: {e}"))?;
            }
            write_csv_field(&mut w, &col.name, index.delimiter)
                .map_err(|e| format!("Write error: {e}"))?;
        }
        w.write_all(index.line_ending)
            .map_err(|e| format!("Write error: {e}"))?;
    }

    let has_edits = delta.has_edits();
    let mut pos = index.data_start;
    let total = index.total_rows;

    for orig_row in 0..total {
        let (rec_end, next_pos) = next_record_bounds(data, pos, index.delimiter);
        let row_edits = if has_edits {
            delta.edited_cols_for_row(orig_row)
        } else {
            Vec::new()
        };

        if row_edits.is_empty() && index.encoding == encoding_rs::UTF_8 {
            // Fast raw copy for unmodified UTF-8 rows
            w.write_all(&data[pos..rec_end])
                .map_err(|e| format!("Write error: {e}"))?;
        } else {
            let mut fields = parse_record_fields(&data[pos..rec_end], index.delimiter, index.encoding);
            let max_c = fields.len().max(
                row_edits
                    .iter()
                    .copied()
                    .max()
                    .map(|m| m + 1)
                    .unwrap_or(0),
            );
            if fields.len() < max_c {
                fields.resize(max_c.min(num_cols.max(max_c)), String::new());
            }
            for c in row_edits {
                if let Some(v) = delta.get(orig_row, c) {
                    fields[c] = v.to_string();
                }
            }
            for (i, val) in fields.iter().enumerate() {
                if i > 0 {
                    w.write_all(&[index.delimiter])
                        .map_err(|e| format!("Write error: {e}"))?;
                }
                write_csv_field(&mut w, val, index.delimiter)
                    .map_err(|e| format!("Write error: {e}"))?;
            }
        }

        if orig_row + 1 < total || next_pos <= data.len() {
            w.write_all(index.line_ending)
                .map_err(|e| format!("Write error: {e}"))?;
        }

        if orig_row % 100_000 == 0 && total > 0 {
            on_progress((orig_row as f64 / total as f64) * 100.0);
        }
        pos = next_pos;
    }

    w.flush().map_err(|e| format!("Failed to flush output: {e}"))?;
    on_progress(100.0);
    Ok(())
}

pub fn export_view_to_csv<F>(
    data: &[u8],
    index: &IndexedCsv,
    delta: &DeltaOverlay,
    active_rows: Option<&[u32]>,
    dest_path: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<ExportResult, String>
where
    F: FnMut(f64),
{
    let start = Instant::now();
    let total_visible = active_rows
        .map(|r| r.len() as u64)
        .unwrap_or(index.total_rows);

    let file =
        File::create(dest_path).map_err(|e| format!("Failed to create export file: {e}"))?;
    let mut w = BufWriter::with_capacity(1024 * 1024, file);
    let delim = b','; // Standard RFC4180 comma CSV export

    for (i, col) in index.columns.iter().enumerate() {
        if i > 0 {
            w.write_all(&[delim])
                .map_err(|e| format!("Write error: {e}"))?;
        }
        write_csv_field(&mut w, &col.name, delim).map_err(|e| format!("Write error: {e}"))?;
    }
    w.write_all(b"\n")
        .map_err(|e| format!("Write error: {e}"))?;

    let has_edits = delta.has_edits();
    for view_row in 0..total_visible {
        if view_row % 50_000 == 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err("Export cancelled".to_string());
            }
            if total_visible > 0 {
                on_progress((view_row as f64 / total_visible as f64) * 100.0);
            }
        }

        let orig_row = active_rows
            .map(|r| r[view_row as usize] as u64)
            .unwrap_or(view_row);
        if let Some((rec_start, rec_end)) = locate_row_slice(
            data,
            &index.checkpoints,
            CHECKPOINT_STRIDE,
            orig_row,
            index.delimiter,
        ) {
            let mut fields = parse_record_fields(
                &data[rec_start..rec_end],
                index.delimiter,
                index.encoding,
            );
            if has_edits {
                for c in delta.edited_cols_for_row(orig_row) {
                    if let Some(ed) = delta.get(orig_row, c) {
                        if c >= fields.len() {
                            fields.resize(c + 1, String::new());
                        }
                        fields[c] = ed.to_string();
                    }
                }
            }
            for (i, val) in fields.iter().enumerate() {
                if i > 0 {
                    w.write_all(&[delim])
                        .map_err(|e| format!("Write error: {e}"))?;
                }
                write_csv_field(&mut w, val, delim).map_err(|e| format!("Write error: {e}"))?;
            }
        }
        w.write_all(b"\n")
            .map_err(|e| format!("Write error: {e}"))?;
    }

    w.flush().map_err(|e| format!("Flush error: {e}"))?;
    on_progress(100.0);
    Ok(ExportResult {
        path: dest_path.to_string_lossy().to_string(),
        rows_exported: total_visible,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

pub fn export_view_to_xlsx<F>(
    data: &[u8],
    index: &IndexedCsv,
    delta: &DeltaOverlay,
    active_rows: Option<&[u32]>,
    dest_path: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<ExportResult, String>
where
    F: FnMut(f64),
{
    let start = Instant::now();
    let total_visible = active_rows
        .map(|r| r.len() as u64)
        .unwrap_or(index.total_rows);

    if total_visible as usize >= MAX_EXCEL_ROWS {
        return Err(format!(
            "Excel (.xlsx) supports at most {} data rows (+ 1 header). Your current view has {} rows — apply a filter first or export as CSV.",
            MAX_EXCEL_ROWS - 1,
            total_visible
        ));
    }

    let mut workbook = Workbook::new();
    let worksheet = workbook.add_worksheet();
    let bold = rust_xlsxwriter::Format::new().set_bold();

    for (c, col) in index.columns.iter().enumerate() {
        worksheet
            .write_string_with_format(0, c as u16, &col.name, &bold)
            .map_err(|e| format!("XLSX write error: {e}"))?;
    }

    let has_edits = delta.has_edits();
    for view_row in 0..total_visible {
        if view_row % 10_000 == 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err("Export cancelled".to_string());
            }
            if total_visible > 0 {
                on_progress((view_row as f64 / total_visible as f64) * 100.0);
            }
        }

        let orig_row = active_rows
            .map(|r| r[view_row as usize] as u64)
            .unwrap_or(view_row);
        if let Some((rec_start, rec_end)) = locate_row_slice(
            data,
            &index.checkpoints,
            CHECKPOINT_STRIDE,
            orig_row,
            index.delimiter,
        ) {
            let mut fields = parse_record_fields(
                &data[rec_start..rec_end],
                index.delimiter,
                index.encoding,
            );
            if has_edits {
                for c in delta.edited_cols_for_row(orig_row) {
                    if let Some(ed) = delta.get(orig_row, c) {
                        if c >= fields.len() {
                            fields.resize(c + 1, String::new());
                        }
                        fields[c] = ed.to_string();
                    }
                }
            }
            let excel_row = (view_row + 1) as u32;
            for (c, val) in fields.iter().enumerate() {
                worksheet
                    .write_string(excel_row, c as u16, val)
                    .map_err(|e| format!("XLSX write error: {e}"))?;
            }
        }
    }

    workbook
        .save(dest_path)
        .map_err(|e| format!("Failed to save XLSX file: {e}"))?;
    on_progress(100.0);

    Ok(ExportResult {
        path: dest_path.to_string_lossy().to_string(),
        rows_exported: total_visible,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}
