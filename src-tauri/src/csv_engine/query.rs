use ahash::AHashMap;
use rayon::prelude::*;
use std::borrow::Cow;
use std::cmp::Ordering as CmpOrdering;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use super::delta::DeltaOverlay;
use super::indexer::{parse_number, IndexedCsv};
use super::reader::{extract_column_cow, locate_row_slice, next_record_bounds, parse_record_fields};
use super::types::{
    ColumnFilter, ColumnType, ConditionFilter, ConditionOp, DistinctValueItem,
    DistinctValuesResponse, FindMatch, SortDirection, SortSpec, ValuesFilter, ValuesFilterMode,
    BLOCK_CHECKPOINTS, CHECKPOINT_STRIDE,
};

struct CompiledCondition {
    op: ConditionOp,
    val1: String,
    val1_lower: String,
    val2_lower: String,
    num1: Option<f64>,
    num2: Option<f64>,
    case_sensitive: bool,
}

impl CompiledCondition {
    fn from_filter(f: &ConditionFilter) -> Self {
        Self {
            op: f.op,
            val1: f.value1.clone(),
            val1_lower: f.value1.to_lowercase(),
            val2_lower: f.value2.to_lowercase(),
            num1: parse_number(&f.value1),
            num2: parse_number(&f.value2),
            case_sensitive: f.case_sensitive,
        }
    }

    #[inline]
    fn matches(&self, cell: &str) -> bool {
        match self.op {
            ConditionOp::None => true,
            ConditionOp::IsEmpty => cell.trim().is_empty(),
            ConditionOp::IsNotEmpty => !cell.trim().is_empty(),
            ConditionOp::Equals => {
                if let (Some(n1), Some(cn)) = (self.num1, parse_number(cell)) {
                    if (cn - n1).abs() < 1e-12 {
                        return true;
                    }
                }
                if self.case_sensitive {
                    cell == self.val1
                } else {
                    cell.eq_ignore_ascii_case(&self.val1) || cell.to_lowercase() == self.val1_lower
                }
            }
            ConditionOp::NotEquals => {
                if let (Some(n1), Some(cn)) = (self.num1, parse_number(cell)) {
                    if (cn - n1).abs() < 1e-12 {
                        return false;
                    }
                }
                if self.case_sensitive {
                    cell != self.val1
                } else {
                    !(cell.eq_ignore_ascii_case(&self.val1)
                        || cell.to_lowercase() == self.val1_lower)
                }
            }
            ConditionOp::Contains => {
                if self.case_sensitive {
                    cell.contains(&self.val1)
                } else {
                    contains_ignore_case(cell, &self.val1_lower)
                }
            }
            ConditionOp::NotContains => {
                if self.case_sensitive {
                    !cell.contains(&self.val1)
                } else {
                    !contains_ignore_case(cell, &self.val1_lower)
                }
            }
            ConditionOp::StartsWith => {
                if self.case_sensitive {
                    cell.starts_with(&self.val1)
                } else {
                    cell.to_lowercase().starts_with(&self.val1_lower)
                }
            }
            ConditionOp::EndsWith => {
                if self.case_sensitive {
                    cell.ends_with(&self.val1)
                } else {
                    cell.to_lowercase().ends_with(&self.val1_lower)
                }
            }
            ConditionOp::GreaterThan => match (parse_number(cell), self.num1) {
                (Some(a), Some(b)) => a > b,
                _ => {
                    if self.case_sensitive {
                        cell > self.val1.as_str()
                    } else {
                        cell.to_lowercase() > self.val1_lower
                    }
                }
            },
            ConditionOp::GreaterOrEqual => match (parse_number(cell), self.num1) {
                (Some(a), Some(b)) => a >= b,
                _ => {
                    if self.case_sensitive {
                        cell >= self.val1.as_str()
                    } else {
                        cell.to_lowercase() >= self.val1_lower
                    }
                }
            },
            ConditionOp::LessThan => match (parse_number(cell), self.num1) {
                (Some(a), Some(b)) => a < b,
                _ => {
                    if self.case_sensitive {
                        cell < self.val1.as_str()
                    } else {
                        cell.to_lowercase() < self.val1_lower
                    }
                }
            },
            ConditionOp::LessOrEqual => match (parse_number(cell), self.num1) {
                (Some(a), Some(b)) => a <= b,
                _ => {
                    if self.case_sensitive {
                        cell <= self.val1.as_str()
                    } else {
                        cell.to_lowercase() <= self.val1_lower
                    }
                }
            },
            ConditionOp::Between => match (parse_number(cell), self.num1, self.num2) {
                (Some(a), Some(n1), Some(n2)) => {
                    let lo = n1.min(n2);
                    let hi = n1.max(n2);
                    a >= lo && a <= hi
                }
                _ => {
                    let c_low = cell.to_lowercase();
                    let (lo, hi) = if self.val1_lower <= self.val2_lower {
                        (&self.val1_lower, &self.val2_lower)
                    } else {
                        (&self.val2_lower, &self.val1_lower)
                    };
                    &c_low >= lo && &c_low <= hi
                }
            },
        }
    }
}

#[inline]
fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(needle_lower)
}

struct CompiledColFilter<'a> {
    col_idx: usize,
    condition: Option<CompiledCondition>,
    values_filter: Option<&'a ValuesFilter>,
}

impl<'a> CompiledColFilter<'a> {
    #[inline]
    fn matches(&self, cell: &str) -> bool {
        if let Some(cond) = &self.condition {
            if !cond.matches(cell) {
                return false;
            }
        }
        if let Some(vf) = self.values_filter {
            let in_set = vf.values.contains(cell);
            match vf.mode {
                ValuesFilterMode::Include => {
                    if !in_set {
                        return false;
                    }
                }
                ValuesFilterMode::Exclude => {
                    if in_set {
                        return false;
                    }
                }
            }
        }
        true
    }
}

pub fn is_filter_active(f: &ColumnFilter) -> bool {
    let cond_active = f
        .condition
        .as_ref()
        .map(|c| c.op != ConditionOp::None)
        .unwrap_or(false);
    let vals_active = f.values_filter.is_some();
    cond_active || vals_active
}

pub fn execute_query<F>(
    data: &[u8],
    index: &IndexedCsv,
    delta: &DeltaOverlay,
    filters: &[ColumnFilter],
    sort: Option<&SortSpec>,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<(Option<Vec<u32>>, u64), String>
where
    F: FnMut(f64),
{
    let start = Instant::now();
    let total_rows = index.total_rows;

    let active_filters: Vec<CompiledColFilter> = filters
        .iter()
        .filter(|f| is_filter_active(f))
        .map(|f| CompiledColFilter {
            col_idx: f.col_idx,
            condition: f
                .condition
                .as_ref()
                .filter(|c| c.op != ConditionOp::None)
                .map(CompiledCondition::from_filter),
            values_filter: f.values_filter.as_ref(),
        })
        .collect();

    if active_filters.is_empty() && sort.is_none() {
        on_progress(100.0);
        return Ok((None, start.elapsed().as_millis() as u64));
    }

    let has_edits = delta.has_edits();
    let rows_per_block = (CHECKPOINT_STRIDE * BLOCK_CHECKPOINTS) as u64;
    let num_blocks = if total_rows == 0 {
        0
    } else {
        ((total_rows - 1) / rows_per_block + 1) as usize
    };

    // Step 1: Parallel filter pass
    let mut row_ids: Vec<u32> = if active_filters.is_empty() {
        (0..total_rows as u32).collect()
    } else {
        let done_blocks = AtomicUsize::new(0);
        let block_results: Result<Vec<Vec<u32>>, String> = (0..num_blocks)
            .into_par_iter()
            .map(|b| {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Query cancelled".to_string());
                }

                let start_row = (b as u64) * rows_per_block;
                let end_row = ((b as u64 + 1) * rows_per_block).min(total_rows);
                let cp_start_idx = b * BLOCK_CHECKPOINTS;
                let mut pos = index.checkpoints[cp_start_idx] as usize;

                let mut matched = Vec::with_capacity(256);
                for orig_row in start_row..end_row {
                    let (rec_end, next_pos) = next_record_bounds(data, pos, index.delimiter);
                    let rec = &data[pos..rec_end];

                    let mut row_ok = true;
                    for cf in &active_filters {
                        let cell_cow: Cow<'_, str> = if has_edits {
                            if let Some(edited) = delta.get(orig_row, cf.col_idx) {
                                Cow::Borrowed(edited)
                            } else {
                                extract_column_cow(rec, cf.col_idx, index.delimiter, index.encoding)
                            }
                        } else {
                            extract_column_cow(rec, cf.col_idx, index.delimiter, index.encoding)
                        };

                        if !cf.matches(cell_cow.as_ref()) {
                            row_ok = false;
                            break;
                        }
                    }

                    if row_ok {
                        matched.push(orig_row as u32);
                    }
                    pos = next_pos;
                }

                done_blocks.fetch_add(1, Ordering::Relaxed);
                Ok(matched)
            })
            .collect();

        let blocks = block_results?;
        let total_matched: usize = blocks.iter().map(|v| v.len()).sum();
        let mut flat = Vec::with_capacity(total_matched);
        for mut b in blocks {
            flat.append(&mut b);
        }
        flat
    };

    if cancel.load(Ordering::Relaxed) {
        return Err("Query cancelled".to_string());
    }
    on_progress(if sort.is_some() { 55.0 } else { 100.0 });

    // Step 2: Parallel sort pass (if requested)
    if let Some(sort_spec) = sort {
        let col_idx = sort_spec.col_idx;
        let desc = sort_spec.direction == SortDirection::Desc;
        let col_type = index
            .columns
            .get(col_idx)
            .map(|c| c.col_type)
            .unwrap_or(ColumnType::Text);

        if col_type == ColumnType::Number {
            let mut keys: Vec<(Option<f64>, u32)> = row_ids
                .par_chunks(4096)
                .flat_map(|chunk| {
                    let mut out = Vec::with_capacity(chunk.len());
                    let mut last_cp: usize = usize::MAX;
                    let mut last_row: u64 = 0;
                    let mut cur_pos: usize = 0;

                    for &rid in chunk {
                        let orig_row = rid as u64;
                        let cell_str: Cow<'_, str> = if has_edits {
                            if let Some(ed) = delta.get(orig_row, col_idx) {
                                Cow::Borrowed(ed)
                            } else {
                                read_col_sequential(
                                    data,
                                    &index.checkpoints,
                                    orig_row,
                                    col_idx,
                                    index.delimiter,
                                    index.encoding,
                                    &mut last_cp,
                                    &mut last_row,
                                    &mut cur_pos,
                                )
                            }
                        } else {
                            read_col_sequential(
                                data,
                                &index.checkpoints,
                                orig_row,
                                col_idx,
                                index.delimiter,
                                index.encoding,
                                &mut last_cp,
                                &mut last_row,
                                &mut cur_pos,
                            )
                        };
                        out.push((parse_number(cell_str.as_ref()), rid));
                    }
                    out
                })
                .collect();

            if cancel.load(Ordering::Relaxed) {
                return Err("Query cancelled".to_string());
            }

            keys.par_sort_unstable_by(|a, b| match (a.0, b.0) {
                (Some(na), Some(nb)) => {
                    let ord = na.total_cmp(&nb);
                    let ord = if desc { ord.reverse() } else { ord };
                    ord.then_with(|| a.1.cmp(&b.1))
                }
                (Some(_), None) => CmpOrdering::Less, // blanks/non-numeric always last
                (None, Some(_)) => CmpOrdering::Greater,
                (None, None) => a.1.cmp(&b.1),
            });

            row_ids = keys.into_iter().map(|(_, rid)| rid).collect();
        } else {
            let mut keys: Vec<(bool, String, u32)> = row_ids
                .par_chunks(4096)
                .flat_map(|chunk| {
                    let mut out = Vec::with_capacity(chunk.len());
                    let mut last_cp: usize = usize::MAX;
                    let mut last_row: u64 = 0;
                    let mut cur_pos: usize = 0;

                    for &rid in chunk {
                        let orig_row = rid as u64;
                        let cell_str: Cow<'_, str> = if has_edits {
                            if let Some(ed) = delta.get(orig_row, col_idx) {
                                Cow::Borrowed(ed)
                            } else {
                                read_col_sequential(
                                    data,
                                    &index.checkpoints,
                                    orig_row,
                                    col_idx,
                                    index.delimiter,
                                    index.encoding,
                                    &mut last_cp,
                                    &mut last_row,
                                    &mut cur_pos,
                                )
                            }
                        } else {
                            read_col_sequential(
                                data,
                                &index.checkpoints,
                                orig_row,
                                col_idx,
                                index.delimiter,
                                index.encoding,
                                &mut last_cp,
                                &mut last_row,
                                &mut cur_pos,
                            )
                        };
                        let trimmed = cell_str.trim();
                        let is_empty = trimmed.is_empty();
                        let key = if is_empty {
                            String::new()
                        } else {
                            trimmed.to_lowercase()
                        };
                        out.push((is_empty, key, rid));
                    }
                    out
                })
                .collect();

            if cancel.load(Ordering::Relaxed) {
                return Err("Query cancelled".to_string());
            }

            keys.par_sort_unstable_by(|a, b| match (a.0, b.0) {
                (false, true) => CmpOrdering::Less, // blanks always last
                (true, false) => CmpOrdering::Greater,
                (true, true) => a.2.cmp(&b.2),
                (false, false) => {
                    let ord = a.1.cmp(&b.1);
                    let ord = if desc { ord.reverse() } else { ord };
                    ord.then_with(|| a.2.cmp(&b.2))
                }
            });

            row_ids = keys.into_iter().map(|(_, _, rid)| rid).collect();
        }
    }

    on_progress(100.0);
    Ok((Some(row_ids), start.elapsed().as_millis() as u64))
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn read_col_sequential<'a>(
    data: &'a [u8],
    checkpoints: &[u64],
    orig_row: u64,
    col_idx: usize,
    delimiter: u8,
    encoding: &'static encoding_rs::Encoding,
    last_cp: &mut usize,
    last_row: &mut u64,
    cur_pos: &mut usize,
) -> Cow<'a, str> {
    let cp = (orig_row as usize) / CHECKPOINT_STRIDE;
    if *last_cp != cp || orig_row < *last_row {
        let mut pos = checkpoints.get(cp).copied().unwrap_or(data.len() as u64) as usize;
        let base_row = (cp * CHECKPOINT_STRIDE) as u64;
        for _ in base_row..orig_row {
            let (_, next) = next_record_bounds(data, pos, delimiter);
            pos = next;
        }
        *last_cp = cp;
        *last_row = orig_row;
        *cur_pos = pos;
    } else {
        while *last_row < orig_row {
            let (_, next) = next_record_bounds(data, *cur_pos, delimiter);
            *cur_pos = next;
            *last_row += 1;
        }
    }

    if *cur_pos >= data.len() {
        return Cow::Borrowed("");
    }
    let (end, _) = next_record_bounds(data, *cur_pos, delimiter);
    extract_column_cow(&data[*cur_pos..end], col_idx, delimiter, encoding)
}

pub fn get_distinct_values(
    data: &[u8],
    index: &IndexedCsv,
    delta: &DeltaOverlay,
    active_rows: Option<&[u32]>,
    col_idx: usize,
    search: &str,
    limit: usize,
) -> DistinctValuesResponse {
    let start = Instant::now();
    let search_lower = search.trim().to_lowercase();
    let has_edits = delta.has_edits();
    // Cap per-thread unique map size when cardinality explodes (e.g., 10M unique IDs)
    // to prevent unbounded RAM blowup while still surfacing accurate top values.
    const MAX_PER_THREAD_UNIQUE: usize = 50_000;

    let merged: AHashMap<String, u64> = if let Some(row_ids) = active_rows {
        let maps: Vec<AHashMap<String, u64>> = row_ids
            .par_chunks(8192)
            .map(|chunk| {
                let mut local: AHashMap<String, u64> = AHashMap::new();
                let mut last_cp = usize::MAX;
                let mut last_row = 0u64;
                let mut cur_pos = 0usize;

                for &rid in chunk {
                    let orig_row = rid as u64;
                    let val: Cow<'_, str> = if has_edits {
                        if let Some(ed) = delta.get(orig_row, col_idx) {
                            Cow::Borrowed(ed)
                        } else {
                            read_col_sequential(
                                data,
                                &index.checkpoints,
                                orig_row,
                                col_idx,
                                index.delimiter,
                                index.encoding,
                                &mut last_cp,
                                &mut last_row,
                                &mut cur_pos,
                            )
                        }
                    } else {
                        read_col_sequential(
                            data,
                            &index.checkpoints,
                            orig_row,
                            col_idx,
                            index.delimiter,
                            index.encoding,
                            &mut last_cp,
                            &mut last_row,
                            &mut cur_pos,
                        )
                    };

                    if !search_lower.is_empty() && !contains_ignore_case(val.as_ref(), &search_lower)
                    {
                        continue;
                    }

                    if let Some(c) = local.get_mut(val.as_ref()) {
                        *c += 1;
                    } else if local.len() < MAX_PER_THREAD_UNIQUE {
                        local.insert(val.into_owned(), 1);
                    }
                }
                local
            })
            .collect();

        let mut acc: AHashMap<String, u64> = AHashMap::new();
        for m in maps {
            for (k, v) in m {
                *acc.entry(k).or_insert(0) += v;
            }
        }
        acc
    } else {
        let total_rows = index.total_rows;
        let rows_per_block = (CHECKPOINT_STRIDE * BLOCK_CHECKPOINTS) as u64;
        let num_blocks = if total_rows == 0 {
            0
        } else {
            ((total_rows - 1) / rows_per_block + 1) as usize
        };

        let maps: Vec<AHashMap<String, u64>> = (0..num_blocks)
            .into_par_iter()
            .map(|b| {
                let mut local: AHashMap<String, u64> = AHashMap::new();
                let start_row = (b as u64) * rows_per_block;
                let end_row = ((b as u64 + 1) * rows_per_block).min(total_rows);
                let mut pos = index.checkpoints[b * BLOCK_CHECKPOINTS] as usize;

                for orig_row in start_row..end_row {
                    let (rec_end, next_pos) = next_record_bounds(data, pos, index.delimiter);
                    let val: Cow<'_, str> = if has_edits {
                        if let Some(ed) = delta.get(orig_row, col_idx) {
                            Cow::Borrowed(ed)
                        } else {
                            extract_column_cow(
                                &data[pos..rec_end],
                                col_idx,
                                index.delimiter,
                                index.encoding,
                            )
                        }
                    } else {
                        extract_column_cow(
                            &data[pos..rec_end],
                            col_idx,
                            index.delimiter,
                            index.encoding,
                        )
                    };
                    pos = next_pos;

                    if !search_lower.is_empty() && !contains_ignore_case(val.as_ref(), &search_lower)
                    {
                        continue;
                    }

                    if let Some(c) = local.get_mut(val.as_ref()) {
                        *c += 1;
                    } else if local.len() < MAX_PER_THREAD_UNIQUE {
                        local.insert(val.into_owned(), 1);
                    }
                }
                local
            })
            .collect();

        let mut acc: AHashMap<String, u64> = AHashMap::new();
        for m in maps {
            for (k, v) in m {
                *acc.entry(k).or_insert(0) += v;
            }
        }
        acc
    };

    let total_unique = merged.len();
    let truncated = total_unique > limit;

    let mut items: Vec<DistinctValueItem> = merged
        .into_iter()
        .map(|(value, count)| DistinctValueItem { value, count })
        .collect();

    if total_unique <= limit {
        // Like Excel: sort alphabetically when all unique values fit in the checklist
        items.sort_unstable_by(|a, b| a.value.to_lowercase().cmp(&b.value.to_lowercase()));
    } else {
        // High cardinality: take top `limit` most frequent values, then display neatly
        items.sort_unstable_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
        items.truncate(limit);
        items.sort_unstable_by(|a, b| a.value.to_lowercase().cmp(&b.value.to_lowercase()));
    }

    DistinctValuesResponse {
        col_idx,
        items,
        total_unique_matched: total_unique,
        truncated,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

pub fn find_next_match(
    data: &[u8],
    index: &IndexedCsv,
    delta: &DeltaOverlay,
    active_rows: Option<&[u32]>,
    query: &str,
    start_view_row: u64,
    start_col: usize,
    backward: bool,
    cancel: &AtomicBool,
) -> FindMatch {
    let start = Instant::now();
    let needle = query.trim().to_lowercase();
    if needle.is_empty() || index.total_rows == 0 {
        return FindMatch {
            found: false,
            view_row: 0,
            orig_row: 0,
            col_idx: 0,
            value: String::new(),
            elapsed_ms: 0,
        };
    }

    let visible_total = active_rows
        .map(|r| r.len() as u64)
        .unwrap_or(index.total_rows);
    if visible_total == 0 {
        return FindMatch {
            found: false,
            view_row: 0,
            orig_row: 0,
            col_idx: 0,
            value: String::new(),
            elapsed_ms: 0,
        };
    }

    let has_edits = delta.has_edits();
    let num_cols = index.columns.len();

    let mut cur_row = start_view_row.min(visible_total - 1);
    let mut checked = 0u64;
    let mut first_row_iteration = true;

    while checked < visible_total {
        if cancel.load(Ordering::Relaxed) {
            break;
        }

        let orig_row = active_rows
            .map(|r| r[cur_row as usize] as u64)
            .unwrap_or(cur_row);

        if let Some((rec_start, rec_end)) = locate_row_slice(
            data,
            &index.checkpoints,
            CHECKPOINT_STRIDE,
            orig_row,
            index.delimiter,
        ) {
            let rec = &data[rec_start..rec_end];
            // Quick raw byte pre-check when no edits on this row and UTF-8
            let row_has_edits = has_edits && !delta.edited_cols_for_row(orig_row).is_empty();
            let raw_maybe_matches = row_has_edits
                || index.encoding != encoding_rs::UTF_8
                || !needle.is_ascii()
                || contains_ignore_case(&String::from_utf8_lossy(rec), &needle);

            if raw_maybe_matches {
                let mut fields = parse_record_fields(rec, index.delimiter, index.encoding);
                if fields.len() < num_cols {
                    fields.resize(num_cols, String::new());
                }
                if row_has_edits {
                    for c in delta.edited_cols_for_row(orig_row) {
                        if let Some(ed) = delta.get(orig_row, c) {
                            if c < fields.len() {
                                fields[c] = ed.to_string();
                            }
                        }
                    }
                }

                if backward {
                    let col_end = if first_row_iteration {
                        start_col.min(fields.len())
                    } else {
                        fields.len()
                    };
                    for c in (0..col_end).rev() {
                        if contains_ignore_case(&fields[c], &needle) {
                            return FindMatch {
                                found: true,
                                view_row: cur_row,
                                orig_row,
                                col_idx: c,
                                value: fields[c].clone(),
                                elapsed_ms: start.elapsed().as_millis() as u64,
                            };
                        }
                    }
                } else {
                    let col_start = if first_row_iteration { start_col } else { 0 };
                    for (c, val) in fields.iter().enumerate().skip(col_start) {
                        if contains_ignore_case(val, &needle) {
                            return FindMatch {
                                found: true,
                                view_row: cur_row,
                                orig_row,
                                col_idx: c,
                                value: val.clone(),
                                elapsed_ms: start.elapsed().as_millis() as u64,
                            };
                        }
                    }
                }
            }
        }

        first_row_iteration = false;
        checked += 1;
        if backward {
            cur_row = if cur_row == 0 {
                visible_total - 1
            } else {
                cur_row - 1
            };
        } else {
            cur_row = if cur_row + 1 >= visible_total {
                0
            } else {
                cur_row + 1
            };
        }
    }

    FindMatch {
        found: false,
        view_row: 0,
        orig_row: 0,
        col_idx: 0,
        value: String::new(),
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}
