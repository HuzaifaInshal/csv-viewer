use ahash::AHashMap;

use super::types::EditStateInfo;

#[derive(Debug, Clone)]
pub struct CellChange {
    pub orig_row: u64,
    pub col_idx: usize,
    pub old_value: String,
    pub new_value: String,
    /// Value originally in the base file before any session edits
    pub base_value: String,
}

#[derive(Debug, Default)]
pub struct DeltaOverlay {
    /// Map of (orig_row, col_idx) -> new_value (only entries differing from base_value)
    edits: AHashMap<(u64, usize), String>,
    /// Quick lookup of which original rows have at least one edit
    edited_rows: AHashMap<u64, Vec<usize>>,
    undo_stack: Vec<CellChange>,
    redo_stack: Vec<CellChange>,
}

impl DeltaOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.edits.clear();
        self.edited_rows.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn state_info(&self) -> EditStateInfo {
        EditStateInfo {
            unsaved_count: self.edits.len(),
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
        }
    }

    pub fn get(&self, orig_row: u64, col_idx: usize) -> Option<&str> {
        self.edits.get(&(orig_row, col_idx)).map(|s| s.as_str())
    }

    pub fn edited_cols_for_row(&self, orig_row: u64) -> Vec<usize> {
        self.edited_rows.get(&orig_row).cloned().unwrap_or_default()
    }

    pub fn has_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    pub fn apply_edit(
        &mut self,
        orig_row: u64,
        col_idx: usize,
        base_value: String,
        new_value: String,
    ) -> bool {
        let current_value = self
            .edits
            .get(&(orig_row, col_idx))
            .cloned()
            .unwrap_or_else(|| base_value.clone());

        if current_value == new_value {
            return false;
        }

        self.set_value(orig_row, col_idx, &base_value, &new_value);
        self.undo_stack.push(CellChange {
            orig_row,
            col_idx,
            old_value: current_value,
            new_value,
            base_value,
        });
        self.redo_stack.clear();
        true
    }

    pub fn undo(&mut self) -> Option<(u64, usize, String, bool)> {
        let change = self.undo_stack.pop()?;
        self.set_value(
            change.orig_row,
            change.col_idx,
            &change.base_value,
            &change.old_value,
        );
        let is_modified = self.edits.contains_key(&(change.orig_row, change.col_idx));
        let val = change.old_value.clone();
        let key = (change.orig_row, change.col_idx);
        self.redo_stack.push(change);
        Some((key.0, key.1, val, is_modified))
    }

    pub fn redo(&mut self) -> Option<(u64, usize, String, bool)> {
        let change = self.redo_stack.pop()?;
        self.set_value(
            change.orig_row,
            change.col_idx,
            &change.base_value,
            &change.new_value,
        );
        let is_modified = self.edits.contains_key(&(change.orig_row, change.col_idx));
        let val = change.new_value.clone();
        let key = (change.orig_row, change.col_idx);
        self.undo_stack.push(change);
        Some((key.0, key.1, val, is_modified))
    }

    fn set_value(&mut self, orig_row: u64, col_idx: usize, base_value: &str, value: &str) {
        if value == base_value {
            self.edits.remove(&(orig_row, col_idx));
            if let Some(cols) = self.edited_rows.get_mut(&orig_row) {
                cols.retain(|&c| c != col_idx);
                if cols.is_empty() {
                    self.edited_rows.remove(&orig_row);
                }
            }
        } else {
            self.edits.insert((orig_row, col_idx), value.to_string());
            let cols = self.edited_rows.entry(orig_row).or_default();
            if !cols.contains(&col_idx) {
                cols.push(col_idx);
            }
        }
    }

    pub fn is_cell_modified(&self, orig_row: u64, col_idx: usize) -> bool {
        self.edits.contains_key(&(orig_row, col_idx))
    }

    pub fn max_edited_col(&self) -> usize {
        self.edits.keys().map(|&(_, c)| c).max().unwrap_or(0)
    }
}
