use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252};
use memchr::{memchr, memchr2};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::reader::{next_record_bounds, parse_record_fields};
use super::types::{ColumnMeta, ColumnType, CHECKPOINT_STRIDE};

pub struct IndexedCsv {
    pub data_start: usize,
    pub delimiter: u8,
    pub encoding: &'static Encoding,
    pub encoding_name: String,
    pub has_header: bool,
    pub columns: Vec<ColumnMeta>,
    pub checkpoints: Vec<u64>,
    pub total_rows: u64,
    pub line_ending: &'static [u8],
    pub temp_utf8_path: Option<PathBuf>,
}

pub fn detect_bom_and_encoding(sample: &[u8]) -> (usize, &'static Encoding, &'static str, bool) {
    if sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (3, UTF_8, "UTF-8 BOM", false);
    }
    if sample.starts_with(&[0xFF, 0xFE]) {
        return (2, UTF_16LE, "UTF-16 LE", true);
    }
    if sample.starts_with(&[0xFE, 0xFF]) {
        return (2, UTF_16BE, "UTF-16 BE", true);
    }
    // Check whether sample (up to last valid boundary) is valid UTF-8
    let check_len = sample.len().min(65536);
    let slice = &sample[..check_len];
    match std::str::from_utf8(slice) {
        Ok(_) => (0, UTF_8, "UTF-8", false),
        Err(e) => {
            // If error is just an incomplete multi-byte char near the end of sample, still UTF-8
            if e.error_len().is_none() && e.valid_up_to() + 4 >= check_len {
                (0, UTF_8, "UTF-8", false)
            } else {
                (0, WINDOWS_1252, "Windows-1252 / Latin-1", false)
            }
        }
    }
}

/// If a file is UTF-16, transcodes it to a temporary UTF-8 file once so mmap/SIMD works natively.
pub fn maybe_transcode_utf16(
    path: &Path,
    bom_len: usize,
    encoding: &'static Encoding,
) -> Result<PathBuf, String> {
    let temp_dir = std::env::temp_dir();
    let file_name = format!(
        "gridscale_utf8_{}_{}.csv",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let temp_path = temp_dir.join(file_name);

    let mut input = File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
    let mut raw = Vec::new();
    input
        .read_to_end(&mut raw)
        .map_err(|e| format!("Failed to read UTF-16 file: {e}"))?;

    let slice = if raw.len() >= bom_len {
        &raw[bom_len..]
    } else {
        &raw[..]
    };
    let (decoded, _, _) = encoding.decode(slice);
    let out = File::create(&temp_path).map_err(|e| format!("Failed to create temp file: {e}"))?;
    let mut writer = BufWriter::new(out);
    writer
        .write_all(decoded.as_bytes())
        .map_err(|e| format!("Failed to write transcoded UTF-8: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("Failed to flush temp file: {e}"))?;

    Ok(temp_path)
}

pub fn detect_delimiter(sample: &[u8]) -> u8 {
    let candidates = [b',', b'\t', b';', b'|'];
    let max_bytes = sample.len().min(65536);
    let slice = &sample[..max_bytes];

    // Split up to 25 lines respecting quotes
    let mut lines: Vec<&[u8]> = Vec::new();
    let mut pos = 0;
    while pos < slice.len() && lines.len() < 25 {
        let (end, next) = next_record_bounds(slice, pos, b',');
        if end > pos {
            lines.push(&slice[pos..end]);
        }
        if next >= slice.len() {
            break;
        }
        pos = next;
    }

    if lines.is_empty() {
        return b',';
    }

    let mut best_delim = b',';
    let mut best_score: i64 = -1;

    for &delim in &candidates {
        let mut counts = Vec::with_capacity(lines.len());
        for line in &lines {
            counts.push(count_fields_outside_quotes(line, delim));
        }
        let first = counts[0];
        if first <= 1 {
            continue;
        }
        let matching = counts.iter().filter(|&&c| c == first).count() as i64;
        // Prefer high consistency and more lines matching
        let score = matching * 1000 + (first as i64);
        if score > best_score {
            best_score = score;
            best_delim = delim;
        }
    }

    best_delim
}

fn count_fields_outside_quotes(line: &[u8], delim: u8) -> usize {
    let mut count = 1usize;
    let mut in_quotes = false;
    let mut i = 0;
    while i < line.len() {
        let b = line[i];
        if in_quotes {
            if b == b'"' {
                if i + 1 < line.len() && line[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                in_quotes = false;
            }
        } else if b == b'"' && (i == 0 || line[i - 1] == delim) {
            in_quotes = true;
        } else if b == delim {
            count += 1;
        }
        i += 1;
    }
    count
}

pub fn detect_line_ending(sample: &[u8]) -> &'static [u8] {
    if let Some(nl) = memchr(b'\n', &sample[..sample.len().min(65536)]) {
        if nl > 0 && sample[nl - 1] == b'\r' {
            return b"\r\n";
        }
    }
    b"\n"
}

pub fn build_index<F>(
    data: &[u8],
    bom_len: usize,
    encoding: &'static Encoding,
    encoding_name: String,
    delimiter_override: Option<u8>,
    has_header: bool,
    cancel: &AtomicBool,
    progress_bytes: &AtomicU64,
    mut on_progress: F,
) -> Result<IndexedCsv, String>
where
    F: FnMut(f64),
{
    let len = data.len();
    let sample_end = len.min(bom_len + 65536);
    let sample = &data[bom_len.min(len)..sample_end];

    let delimiter = delimiter_override.unwrap_or_else(|| detect_delimiter(sample));
    let line_ending = detect_line_ending(sample);

    if len <= bom_len {
        return Ok(IndexedCsv {
            data_start: bom_len.min(len),
            delimiter,
            encoding,
            encoding_name,
            has_header,
            columns: vec![ColumnMeta {
                index: 0,
                name: "Column 1".to_string(),
                col_type: ColumnType::Empty,
                suggested_width: 140,
            }],
            checkpoints: Vec::new(),
            total_rows: 0,
            line_ending,
            temp_utf8_path: None,
        });
    }

    // Parse header or infer column count from first row
    let (first_end, first_next) = next_record_bounds(data, bom_len, delimiter);
    let first_fields = parse_record_fields(&data[bom_len..first_end], delimiter, encoding);
    let num_cols = first_fields.len().max(1);

    let (data_start, mut col_names): (usize, Vec<String>) = if has_header {
        let names = (0..num_cols)
            .map(|i| {
                let raw = first_fields.get(i).map(|s| s.trim()).unwrap_or("");
                if raw.is_empty() {
                    format!("Column {}", i + 1)
                } else {
                    raw.to_string()
                }
            })
            .collect();
        (first_next, names)
    } else {
        let names = (0..num_cols).map(|i| format!("Column {}", i + 1)).collect();
        (bom_len, names)
    };

    // Fast SIMD checkpoint scan across data[data_start..]
    let mut checkpoints: Vec<u64> = Vec::with_capacity((len / 4096).max(64));
    let mut total_rows: u64 = 0;

    if data_start < len {
        checkpoints.push(data_start as u64);

        let mut i = data_start;
        let mut row_start = data_start;
        let mut in_quotes = false;
        let mut last_progress_report = data_start;

        while i < len {
            if cancel.load(Ordering::Relaxed) {
                return Err("Indexing cancelled".to_string());
            }

            if in_quotes {
                match memchr(b'"', &data[i..]) {
                    Some(off) => {
                        let q = i + off;
                        if q + 1 < len && data[q + 1] == b'"' {
                            i = q + 2;
                        } else {
                            in_quotes = false;
                            i = q + 1;
                        }
                    }
                    None => {
                        break;
                    }
                }
            } else {
                match memchr2(b'"', b'\n', &data[i..]) {
                    Some(off) => {
                        let pos = i + off;
                        if data[pos] == b'\n' {
                            total_rows += 1;
                            let next_start = pos + 1;
                            if next_start < len && (total_rows as usize) % CHECKPOINT_STRIDE == 0 {
                                checkpoints.push(next_start as u64);
                            }
                            row_start = next_start;
                            i = next_start;

                            if pos - last_progress_report >= 8 * 1024 * 1024 {
                                last_progress_report = pos;
                                progress_bytes.store(pos as u64, Ordering::Relaxed);
                                let pct = (pos as f64 / len as f64) * 100.0;
                                on_progress(pct);
                            }
                        } else {
                            if pos == row_start || data[pos - 1] == delimiter {
                                in_quotes = true;
                            }
                            i = pos + 1;
                        }
                    }
                    None => {
                        break;
                    }
                }
            }
        }

        // Trailing final row without newline
        if row_start < len {
            total_rows += 1;
        }
    }

    // Sample first 500 rows to infer column types, column count (if ragged), and suggested widths
    let sample_rows = total_rows.min(500) as usize;
    let mut max_cols = col_names.len();
    let mut num_hits = vec![0usize; max_cols];
    let mut non_empty_hits = vec![0usize; max_cols];
    let mut max_char_lens: Vec<usize> = col_names.iter().map(|n| n.chars().count()).collect();

    let mut scan_pos = data_start;
    for _ in 0..sample_rows {
        if scan_pos >= len {
            break;
        }
        let (end, next) = next_record_bounds(data, scan_pos, delimiter);
        let fields = parse_record_fields(&data[scan_pos..end], delimiter, encoding);
        if fields.len() > max_cols {
            for extra in max_cols..fields.len() {
                col_names.push(format!("Column {}", extra + 1));
                num_hits.push(0);
                non_empty_hits.push(0);
                max_char_lens.push(8);
            }
            max_cols = fields.len();
        }
        for (c, val) in fields.iter().enumerate() {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                non_empty_hits[c] += 1;
                if parse_number(trimmed).is_some() {
                    num_hits[c] += 1;
                }
            }
            let char_len = val.chars().take(60).count();
            if char_len > max_char_lens[c] {
                max_char_lens[c] = char_len;
            }
        }
        scan_pos = next;
    }

    let columns = (0..max_cols)
        .map(|c| {
            let col_type = if non_empty_hits[c] == 0 {
                ColumnType::Empty
            } else if num_hits[c] * 10 >= non_empty_hits[c] * 9 {
                ColumnType::Number
            } else {
                ColumnType::Text
            };
            let width = ((max_char_lens[c] as u32) * 8 + 46).clamp(96, 360);
            ColumnMeta {
                index: c,
                name: col_names[c].clone(),
                col_type,
                suggested_width: width,
            }
        })
        .collect();

    on_progress(100.0);

    Ok(IndexedCsv {
        data_start,
        delimiter,
        encoding,
        encoding_name,
        has_header,
        columns,
        checkpoints,
        total_rows,
        line_ending,
        temp_utf8_path: None,
    })
}

#[inline]
pub fn parse_number(s: &str) -> Option<f64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Support standard numbers and comma-grouped numbers only if simple
    if let Ok(v) = trimmed.parse::<f64>() {
        if v.is_finite() {
            return Some(v);
        }
    }
    None
}
