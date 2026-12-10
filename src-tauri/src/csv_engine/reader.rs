use encoding_rs::Encoding;
use memchr::{memchr, memchr2};
use std::borrow::Cow;

use super::delta::DeltaOverlay;

/// Finds `(record_content_end, next_record_start)` starting at `row_start`.
/// Respects RFC 4180 quoted fields (including multi-line quoted fields and `""` escapes),
/// while gracefully ignoring stray quotes inside unquoted fields.
#[inline]
pub fn next_record_bounds(data: &[u8], row_start: usize, delimiter: u8) -> (usize, usize) {
    let len = data.len();
    if row_start >= len {
        return (len, len);
    }

    let mut i = row_start;
    let mut in_quotes = false;

    loop {
        if in_quotes {
            match memchr(b'"', &data[i..]) {
                Some(offset) => {
                    let q = i + offset;
                    if q + 1 < len && data[q + 1] == b'"' {
                        i = q + 2;
                    } else {
                        in_quotes = false;
                        i = q + 1;
                    }
                }
                None => return (len, len),
            }
        } else {
            match memchr2(b'"', b'\n', &data[i..]) {
                Some(offset) => {
                    let pos = i + offset;
                    if data[pos] == b'\n' {
                        let content_end = if pos > row_start && data[pos - 1] == b'\r' {
                            pos - 1
                        } else {
                            pos
                        };
                        return (content_end, pos + 1);
                    } else {
                        // Byte is b'"'
                        if pos == row_start || data[pos - 1] == delimiter {
                            in_quotes = true;
                        }
                        i = pos + 1;
                    }
                }
                None => {
                    let content_end = if len > row_start && data[len - 1] == b'\r' {
                        len - 1
                    } else {
                        len
                    };
                    return (content_end, len);
                }
            }
        }
    }
}

#[inline]
pub fn decode_bytes<'a>(bytes: &'a [u8], encoding: &'static Encoding) -> Cow<'a, str> {
    if encoding == encoding_rs::UTF_8 {
        match std::str::from_utf8(bytes) {
            Ok(s) => Cow::Borrowed(s),
            Err(_) => encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(bytes)
                .0,
        }
    } else {
        encoding.decode_without_bom_handling(bytes).0
    }
}

/// Parses a single record's bytes (without trailing `\r\n`/`\n`) into owned Strings.
pub fn parse_record_fields(
    record: &[u8],
    delimiter: u8,
    encoding: &'static Encoding,
) -> Vec<String> {
    let mut fields = Vec::with_capacity(16);
    if record.is_empty() {
        fields.push(String::new());
        return fields;
    }

    let len = record.len();
    let mut pos = 0;

    loop {
        if pos >= len {
            // Trailing delimiter produced an empty final field
            fields.push(String::new());
            break;
        }

        if record[pos] == b'"' {
            // Quoted field
            let mut cur = pos + 1;
            let mut has_escaped_quote = false;
            let mut field_end = len;
            let mut next_pos = len;
            let mut has_next = false;

            while cur < len {
                match memchr(b'"', &record[cur..]) {
                    Some(off) => {
                        let q = cur + off;
                        if q + 1 < len && record[q + 1] == b'"' {
                            has_escaped_quote = true;
                            cur = q + 2;
                        } else {
                            field_end = q;
                            let after = q + 1;
                            if after < len {
                                if record[after] == delimiter {
                                    next_pos = after + 1;
                                    has_next = true;
                                } else if let Some(d_off) = memchr(delimiter, &record[after..]) {
                                    next_pos = after + d_off + 1;
                                    has_next = true;
                                }
                            }
                            break;
                        }
                    }
                    None => {
                        field_end = len;
                        break;
                    }
                }
            }

            let raw = &record[pos + 1..field_end];
            if !has_escaped_quote {
                fields.push(decode_bytes(raw, encoding).into_owned());
            } else {
                let mut unescaped = Vec::with_capacity(raw.len());
                let mut idx = 0;
                while idx < raw.len() {
                    if raw[idx] == b'"' && idx + 1 < raw.len() && raw[idx + 1] == b'"' {
                        unescaped.push(b'"');
                        idx += 2;
                    } else {
                        unescaped.push(raw[idx]);
                        idx += 1;
                    }
                }
                fields.push(decode_bytes(&unescaped, encoding).into_owned());
            }

            if !has_next {
                break;
            }
            pos = next_pos;
        } else {
            // Unquoted field
            match memchr(delimiter, &record[pos..]) {
                Some(off) => {
                    let end = pos + off;
                    fields.push(decode_bytes(&record[pos..end], encoding).into_owned());
                    pos = end + 1;
                    if pos == len {
                        fields.push(String::new());
                        break;
                    }
                }
                None => {
                    fields.push(decode_bytes(&record[pos..len], encoding).into_owned());
                    break;
                }
            }
        }
    }

    fields
}

/// Zero-allocation fast extractor for a single column `target_col` within a record.
/// Returns `Cow::Borrowed` in the common case (UTF-8, unquoted or no escaped quotes).
pub fn extract_column_cow<'a>(
    record: &'a [u8],
    target_col: usize,
    delimiter: u8,
    encoding: &'static Encoding,
) -> Cow<'a, str> {
    let len = record.len();
    if len == 0 {
        return Cow::Borrowed("");
    }

    let mut pos = 0;
    let mut col = 0;

    loop {
        if pos >= len {
            return Cow::Borrowed("");
        }

        if record[pos] == b'"' {
            let mut cur = pos + 1;
            let mut has_escaped_quote = false;
            let mut field_end = len;
            let mut next_pos = len;
            let mut had_delim = false;

            while cur < len {
                match memchr(b'"', &record[cur..]) {
                    Some(off) => {
                        let q = cur + off;
                        if q + 1 < len && record[q + 1] == b'"' {
                            has_escaped_quote = true;
                            cur = q + 2;
                        } else {
                            field_end = q;
                            let after = q + 1;
                            if after < len {
                                if record[after] == delimiter {
                                    next_pos = after + 1;
                                    had_delim = true;
                                } else if let Some(d_off) = memchr(delimiter, &record[after..]) {
                                    next_pos = after + d_off + 1;
                                    had_delim = true;
                                }
                            }
                            break;
                        }
                    }
                    None => break,
                }
            }

            if col == target_col {
                let raw = &record[pos + 1..field_end];
                if !has_escaped_quote {
                    return decode_bytes(raw, encoding);
                } else {
                    let mut unescaped = Vec::with_capacity(raw.len());
                    let mut idx = 0;
                    while idx < raw.len() {
                        if raw[idx] == b'"' && idx + 1 < raw.len() && raw[idx + 1] == b'"' {
                            unescaped.push(b'"');
                            idx += 2;
                        } else {
                            unescaped.push(raw[idx]);
                            idx += 1;
                        }
                    }
                    return Cow::Owned(decode_bytes(&unescaped, encoding).into_owned());
                }
            }

            if !had_delim {
                return Cow::Borrowed("");
            }
            col += 1;
            pos = next_pos;
        } else {
            match memchr(delimiter, &record[pos..]) {
                Some(off) => {
                    let end = pos + off;
                    if col == target_col {
                        return decode_bytes(&record[pos..end], encoding);
                    }
                    col += 1;
                    pos = end + 1;
                }
                None => {
                    if col == target_col {
                        return decode_bytes(&record[pos..len], encoding);
                    }
                    return Cow::Borrowed("");
                }
            }
        }
    }
}

/// Seeks to `orig_row` using `checkpoints` and returns the raw record slice `(content_start, content_end)`.
pub fn locate_row_slice(
    data: &[u8],
    checkpoints: &[u64],
    stride: usize,
    orig_row: u64,
    delimiter: u8,
) -> Option<(usize, usize)> {
    let row_usize = orig_row as usize;
    let cp_idx = row_usize / stride;
    let mut pos = *checkpoints.get(cp_idx)? as usize;
    let rem = row_usize % stride;

    for _ in 0..rem {
        let (_, next) = next_record_bounds(data, pos, delimiter);
        pos = next;
    }

    if pos >= data.len() {
        return None;
    }

    let (end, _) = next_record_bounds(data, pos, delimiter);
    Some((pos, end))
}

/// Reads a single cell value (base file merged with DeltaOverlay).
pub fn read_merged_cell(
    data: &[u8],
    checkpoints: &[u64],
    stride: usize,
    orig_row: u64,
    col_idx: usize,
    delimiter: u8,
    encoding: &'static Encoding,
    delta: &DeltaOverlay,
) -> Option<(String, String)> {
    let (start, end) = locate_row_slice(data, checkpoints, stride, orig_row, delimiter)?;
    let base_val = extract_column_cow(&data[start..end], col_idx, delimiter, encoding).into_owned();
    let current_val = delta
        .get(orig_row, col_idx)
        .map(|s| s.to_string())
        .unwrap_or_else(|| base_val.clone());
    Some((base_val, current_val))
}
