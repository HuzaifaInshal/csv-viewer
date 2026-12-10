export type ColumnType = "text" | "number" | "empty";

export interface ColumnMeta {
  index: number;
  name: string;
  colType: ColumnType;
  suggestedWidth: number;
}

export type SortDirection = "asc" | "desc";

export interface SortSpec {
  colIdx: number;
  direction: SortDirection;
}

export interface FileInfo {
  path: string;
  fileName: string;
  fileSizeBytes: number;
  totalRows: number;
  visibleRows: number;
  delimiter: string;
  encoding: string;
  hasHeader: boolean;
  columns: ColumnMeta[];
  loadTimeMs: number;
  isFiltered: boolean;
  sort: SortSpec | null;
}

export interface GridRow {
  viewRow: number;
  origRow: number;
  cells: string[];
  editedCols: number[];
}

export interface RowSliceResponse {
  startViewRow: number;
  totalVisibleRows: number;
  rows: GridRow[];
}

export type ConditionOp =
  | "none"
  | "equals"
  | "not_equals"
  | "contains"
  | "not_contains"
  | "starts_with"
  | "ends_with"
  | "greater_than"
  | "greater_or_equal"
  | "less_than"
  | "less_or_equal"
  | "between"
  | "is_empty"
  | "is_not_empty";

export interface ConditionFilter {
  op: ConditionOp;
  value1: string;
  value2: string;
  caseSensitive: boolean;
}

export type ValuesFilterMode = "include" | "exclude";

export interface ValuesFilter {
  mode: ValuesFilterMode;
  values: string[];
}

export interface ColumnFilter {
  colIdx: number;
  condition: ConditionFilter | null;
  valuesFilter: ValuesFilter | null;
}

export interface QueryResultInfo {
  visibleRows: number;
  totalRows: number;
  isFiltered: boolean;
  sort: SortSpec | null;
  elapsedMs: number;
}

export interface DistinctValueItem {
  value: string;
  count: number;
}

export interface DistinctValuesResponse {
  colIdx: number;
  items: DistinctValueItem[];
  totalUniqueMatched: number;
  truncated: boolean;
  elapsedMs: number;
}

export interface EditStateInfo {
  unsavedCount: number;
  canUndo: boolean;
  canRedo: boolean;
}

export interface CellEditResult {
  editState: EditStateInfo;
  origRow: number;
  colIdx: number;
  value: string;
  isModified: boolean;
}

export interface FindMatch {
  found: boolean;
  viewRow: number;
  origRow: number;
  colIdx: number;
  value: string;
  elapsedMs: number;
}

export interface ProgressPayload {
  operation: string;
  percent: number;
  message: string;
}

export interface ExportResult {
  path: string;
  rowsExported: number;
  elapsedMs: number;
}

export interface JumpRowResult {
  found: boolean;
  viewRow: number;
  origRow: number;
}

export type AppMode = "readonly" | "edit";

export interface SelectedCell {
  viewRow: number;
  origRow: number;
  colIdx: number;
  value: string;
}
