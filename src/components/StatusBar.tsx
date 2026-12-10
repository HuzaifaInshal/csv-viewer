import React from "react";
import { AppMode, EditStateInfo, FileInfo, SelectedCell } from "../types/csv";

interface StatusBarProps {
  fileInfo: FileInfo | null;
  mode: AppMode;
  editState: EditStateInfo;
  selectedCell: SelectedCell | null;
  lastQueryMs: number | null;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export const StatusBar: React.FC<StatusBarProps> = ({
  fileInfo,
  mode,
  editState,
  selectedCell,
  lastQueryMs,
}) => {
  if (!fileInfo) {
    return (
      <div className="status-bar">
        <div className="status-left">
          <span>Ready • Open a CSV file (5M–10M+ rows supported)</span>
        </div>
        <div className="status-right">
          <span>Default: Read-Only Mode</span>
        </div>
      </div>
    );
  }

  return (
    <div className="status-bar">
      <div className="status-left">
        <span>
          <span className={`status-dot ${mode}`} />
          <strong>{mode === "readonly" ? "Read-Only" : "Edit Mode"}</strong>
          {editState.unsavedCount > 0 && ` • ${editState.unsavedCount.toLocaleString()} unsaved edit(s)`}
        </span>
        <span>
          Showing{" "}
          <strong>{fileInfo.visibleRows.toLocaleString()}</strong>
          {fileInfo.isFiltered
            ? ` of ${fileInfo.totalRows.toLocaleString()} rows`
            : " rows"}
        </span>
        <span>{fileInfo.columns.length} columns</span>
        {lastQueryMs !== null ? (
          <span>Query: {lastQueryMs} ms</span>
        ) : (
          <span>Indexed in {fileInfo.loadTimeMs} ms</span>
        )}
      </div>
      <div className="status-right">
        {selectedCell && (
          <span>
            View Row {(selectedCell.viewRow + 1).toLocaleString()} (CSV #
            {(selectedCell.origRow + 1).toLocaleString()})
          </span>
        )}
        <span>{fileInfo.encoding}</span>
        <span>{fileInfo.delimiter}</span>
        <span>{formatBytes(fileInfo.fileSizeBytes)}</span>
      </div>
    </div>
  );
};
