use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const CHECKPOINT_STRIDE: usize = 64;
pub const BLOCK_CHECKPOINTS: usize = 64; // 64 * 64 = 4,096 rows per parallel block
pub const MAX_EXCEL_ROWS: usize = 1_048_576;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    Text,
    Number,
    Empty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnMeta {
    pub index: usize,
    pub name: String,
    pub col_type: ColumnType,
    pub suggested_width: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub path: String,
    pub file_name: String,
    pub file_size_bytes: u64,
    pub total_rows: u64,
    pub visible_rows: u64,
    pub delimiter: String,
    pub encoding: String,
    pub has_header: bool,
    pub columns: Vec<ColumnMeta>,
    pub load_time_ms: u64,
    pub is_filtered: bool,
    pub sort: Option<SortSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridRow {
    pub view_row: u64,
    pub orig_row: u64,
    pub cells: Vec<String>,
    pub edited_cols: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowSliceResponse {
    pub start_view_row: u64,
    pub total_visible_rows: u64,
    pub rows: Vec<GridRow>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SortSpec {
    pub col_idx: usize,
    pub direction: SortDirection,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConditionOp {
    None,
    Equals,
    NotEquals,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
    Between,
    IsEmpty,
    IsNotEmpty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionFilter {
    pub op: ConditionOp,
    pub value1: String,
    pub value2: String,
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ValuesFilterMode {
    Include,
    Exclude,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValuesFilter {
    pub mode: ValuesFilterMode,
    pub values: HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnFilter {
    pub col_idx: usize,
    pub condition: Option<ConditionFilter>,
    pub values_filter: Option<ValuesFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResultInfo {
    pub visible_rows: u64,
    pub total_rows: u64,
    pub is_filtered: bool,
    pub sort: Option<SortSpec>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistinctValueItem {
    pub value: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistinctValuesResponse {
    pub col_idx: usize,
    pub items: Vec<DistinctValueItem>,
    pub total_unique_matched: usize,
    pub truncated: bool,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditStateInfo {
    pub unsaved_count: usize,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellEditResult {
    pub edit_state: EditStateInfo,
    pub orig_row: u64,
    pub col_idx: usize,
    pub value: String,
    pub is_modified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindMatch {
    pub found: bool,
    pub view_row: u64,
    pub orig_row: u64,
    pub col_idx: usize,
    pub value: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressPayload {
    pub operation: String,
    pub percent: f64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub path: String,
    pub rows_exported: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JumpRowResult {
    pub found: bool,
    pub view_row: u64,
    pub orig_row: u64,
}
