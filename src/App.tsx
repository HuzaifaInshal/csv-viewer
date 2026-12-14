import React, { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { WebviewWindow } from "@tauri-apps/api/webviewWindow";
import { open as openDialog, save as saveDialog, confirm as confirmDialog } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, X } from "lucide-react";
import {
  AppMode,
  CellEditResult,
  ColumnFilter,
  EditStateInfo,
  ExportResult,
  FileInfo,
  FindMatch,
  JumpRowResult,
  ProgressPayload,
  QueryResultInfo,
  SelectedCell,
  SortSpec,
} from "./types/csv";
import { Toolbar } from "./components/Toolbar";
import { FormulaBar } from "./components/FormulaBar";
import { FilterBar } from "./components/FilterBar";
import { VirtualGrid } from "./components/VirtualGrid";
import { StatusBar } from "./components/StatusBar";
import { WelcomeScreen } from "./components/WelcomeScreen";

const DEFAULT_EDIT_STATE: EditStateInfo = {
  unsavedCount: 0,
  canUndo: false,
  canRedo: false,
};

let newWindowCounter = 0;

export const App: React.FC = () => {
  const [fileInfo, setFileInfo] = useState<FileInfo | null>(null);
  const [mode, setMode] = useState<AppMode>("readonly");
  const [editState, setEditState] = useState<EditStateInfo>(DEFAULT_EDIT_STATE);
  const [filters, setFilters] = useState<ColumnFilter[]>([]);
  const [sort, setSort] = useState<SortSpec | null>(null);
  const [dataRevision, setDataRevision] = useState(0);
  const [selectedCell, setSelectedCell] = useState<SelectedCell | null>(null);
  const [lastQueryMs, setLastQueryMs] = useState<number | null>(null);
  const [scrollToRequest, setScrollToRequest] = useState<{
    viewRow: number;
    colIdx?: number;
    nonce: number;
  } | null>(null);

  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [toast, setToast] = useState<{ text: string; isError?: boolean } | null>(null);
  const [isDragOver, setIsDragOver] = useState(false);
  const [parseModalOpen, setParseModalOpen] = useState(false);
  const [parseDelimiter, setParseDelimiter] = useState<string>("auto");
  const [parseHasHeader, setParseHasHeader] = useState<boolean>(true);

  const jumpInputRef = useRef<HTMLInputElement>(null);
  const findInputRef = useRef<HTMLInputElement>(null);
  const toastTimerRef = useRef<number | null>(null);

  const showToast = useCallback((text: string, isError = false) => {
    setToast({ text, isError });
    if (toastTimerRef.current) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToast(null);
    }, isError ? 4500 : 2400);
  }, []);

  // Keep the native window title in sync with the open file.
  useEffect(() => {
    const title = fileInfo
      ? `${fileInfo.fileName}${editState.unsavedCount > 0 ? " *" : ""} — GridScale CSV`
      : "GridScale CSV";
    try {
      getCurrentWindow().setTitle(title).catch(() => {
        // Window may be closing; ignore.
      });
    } catch {
      // Running outside a Tauri window (e.g. plain Vite preview).
    }
  }, [fileInfo?.fileName, editState.unsavedCount]);

  const handleNewWindow = useCallback(async () => {
    const label = `csv-${Date.now().toString(36)}-${++newWindowCounter}`;
    try {
      const win = new WebviewWindow(label, {
        title: "GridScale CSV",
        width: 1380,
        height: 860,
        minWidth: 900,
        minHeight: 580,
        resizable: true,
        dragDropEnabled: true,
      });
      win.once("tauri://error", (event) => {
        showToast(`Unable to open a new window: ${String(event.payload)}`, true);
      });
    } catch (err) {
      showToast(`Unable to open a new window: ${String(err)}`, true);
    }
  }, [showToast]);

  // Listen to backend progress events
  useEffect(() => {
    const unlistenPromise = listen<ProgressPayload>("csv-progress", (ev) => {
      setProgress(ev.payload);
    });
    return () => {
      unlistenPromise.then((u) => u());
    };
  }, []);

  const loadPath = useCallback(
    async (path: string, delimOverride?: string | null, hasHeader = true) => {
      if (editState.unsavedCount > 0) {
        const ok = await confirmDialog(
          `You have ${editState.unsavedCount} unsaved edit(s). Discard them and open the new file?`,
          { title: "Unsaved Changes", kind: "warning" }
        );
        if (!ok) return;
      }

      setProgress({ operation: "open", percent: 5, message: "Opening CSV file..." });
      try {
        const info = await invoke<FileInfo>("open_csv_file", {
          path,
          delimiter: delimOverride ?? null,
          hasHeader,
        });
        setFileInfo(info);
        setMode("readonly"); // Always default to safe Read-Only mode
        setEditState(DEFAULT_EDIT_STATE);
        setFilters([]);
        setSort(null);
        setSelectedCell(null);
        setLastQueryMs(null);
        setDataRevision((r) => r + 1);
        setScrollToRequest({ viewRow: 0, colIdx: 0, nonce: Date.now() });
        showToast(
          `Loaded ${info.totalRows.toLocaleString()} rows in ${info.loadTimeMs} ms`
        );
      } catch (err) {
        showToast(String(err), true);
      } finally {
        setProgress(null);
      }
    },
    [editState.unsavedCount, showToast]
  );

  // Native Tauri drag & drop
  useEffect(() => {
    const unlistenPromise = getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type === "over" || event.payload.type === "enter") {
        setIsDragOver(true);
      } else if (event.payload.type === "leave") {
        setIsDragOver(false);
      } else if (event.payload.type === "drop") {
        setIsDragOver(false);
        const path = event.payload.paths?.[0];
        if (path) {
          loadPath(path);
        }
      }
    });
    return () => {
      unlistenPromise.then((u) => u());
    };
  }, [loadPath]);

  const handleOpenFileDialog = useCallback(async () => {
    const selected = await openDialog({
      multiple: false,
      title: "Open CSV / TSV File",
      filters: [
        { name: "CSV & Text Tables", extensions: ["csv", "tsv", "txt", "dat"] },
        { name: "All Files", extensions: ["*"] },
      ],
    });
    if (typeof selected === "string" && selected) {
      await loadPath(selected);
    }
  }, [loadPath]);

  const runQuery = useCallback(
    async (nextFilters: ColumnFilter[], nextSort: SortSpec | null) => {
      setProgress({
        operation: "query",
        percent: 15,
        message: "Filtering & sorting rows...",
      });
      try {
        const res = await invoke<QueryResultInfo>("apply_query", {
          filters: nextFilters,
          sort: nextSort,
        });
        setFilters(nextFilters);
        setSort(res.sort);
        setLastQueryMs(res.elapsedMs);
        setFileInfo((prev) =>
          prev
            ? {
                ...prev,
                visibleRows: res.visibleRows,
                isFiltered: res.isFiltered,
                sort: res.sort,
              }
            : null
        );
        setDataRevision((r) => r + 1);
        setScrollToRequest({ viewRow: 0, colIdx: selectedCell?.colIdx ?? 0, nonce: Date.now() });
      } catch (err) {
        showToast(String(err), true);
      } finally {
        setProgress(null);
      }
    },
    [selectedCell?.colIdx, showToast]
  );

  const handleApplyColumnFilter = useCallback(
    (colIdx: number, filter: ColumnFilter | null) => {
      const next = filters.filter((f) => f.colIdx !== colIdx);
      if (filter) {
        next.push(filter);
      }
      runQuery(next, sort);
    },
    [filters, sort, runQuery]
  );

  const handleApplySort = useCallback(
    (nextSort: SortSpec | null) => {
      runQuery(filters, nextSort);
    },
    [filters, runQuery]
  );

  const handleClearAllFilters = useCallback(() => {
    runQuery([], null);
  }, [runQuery]);

  const handleToggleMode = useCallback(
    async (targetMode: AppMode) => {
      if (targetMode === mode) return;
      if (targetMode === "readonly" && editState.unsavedCount > 0) {
        const ok = await confirmDialog(
          `You have ${editState.unsavedCount} unsaved edit(s). Switching to Read-Only will keep your edits queued until you save or discard. Continue?`,
          { title: "Switch to Read-Only Mode", kind: "info" }
        );
        if (!ok) return;
      }
      setMode(targetMode);
      showToast(
        targetMode === "edit"
          ? "Edit Mode enabled — double-click any cell or press F2 to edit"
          : "Read-Only Mode enabled"
      );
    },
    [mode, editState.unsavedCount, showToast]
  );

  const handleCommitEdit = useCallback(
    async (origRow: number, colIdx: number, newValue: string) => {
      if (mode !== "edit") return;
      try {
        const res = await invoke<CellEditResult>("edit_cell", {
          origRow,
          colIdx,
          newValue,
        });
        setEditState(res.editState);
        setDataRevision((r) => r + 1);
      } catch (err) {
        showToast(String(err), true);
      }
    },
    [mode, showToast]
  );

  const handleUndo = useCallback(async () => {
    try {
      const res = await invoke<CellEditResult | null>("undo_edit");
      if (res) {
        setEditState(res.editState);
        setDataRevision((r) => r + 1);
      }
    } catch (err) {
      showToast(String(err), true);
    }
  }, [showToast]);

  const handleRedo = useCallback(async () => {
    try {
      const res = await invoke<CellEditResult | null>("redo_edit");
      if (res) {
        setEditState(res.editState);
        setDataRevision((r) => r + 1);
      }
    } catch (err) {
      showToast(String(err), true);
    }
  }, [showToast]);

  const handleDiscardEdits = useCallback(async () => {
    const ok = await confirmDialog(
      `Discard all ${editState.unsavedCount} unsaved edit(s)?`,
      { title: "Discard Unsaved Changes", kind: "warning" }
    );
    if (!ok) return;
    try {
      const st = await invoke<EditStateInfo>("discard_edits");
      setEditState(st);
      setDataRevision((r) => r + 1);
      showToast("All unsaved edits discarded");
    } catch (err) {
      showToast(String(err), true);
    }
  }, [editState.unsavedCount, showToast]);

  const handleSave = useCallback(
    async (targetPath?: string) => {
      if (!fileInfo) return;
      if (!targetPath) {
        const ok = await confirmDialog(
          `Save ${editState.unsavedCount} change(s) directly to "${fileInfo.fileName}"?`,
          { title: "Confirm Save", kind: "info" }
        );
        if (!ok) return;
      }

      setProgress({ operation: "save", percent: 5, message: "Saving CSV safely..." });
      try {
        const updatedInfo = await invoke<FileInfo>("save_csv_file", {
          targetPath: targetPath ?? null,
        });
        setFileInfo(updatedInfo);
        setEditState(DEFAULT_EDIT_STATE);
        setDataRevision((r) => r + 1);
        showToast(`Saved "${updatedInfo.fileName}" cleanly`);
      } catch (err) {
        showToast(String(err), true);
      } finally {
        setProgress(null);
      }
    },
    [fileInfo, editState.unsavedCount, showToast]
  );

  const handleSaveAs = useCallback(async () => {
    if (!fileInfo) return;
    const dest = await saveDialog({
      title: "Save CSV Copy As",
      defaultPath: fileInfo.path.replace(/\.csv$/i, "_edited.csv"),
      filters: [{ name: "CSV File", extensions: ["csv"] }],
    });
    if (dest) {
      await handleSave(dest);
    }
  }, [fileInfo, handleSave]);

  const handleJumpToRow = useCallback(
    async (rowNum: number, byOriginal: boolean) => {
      try {
        const res = await invoke<JumpRowResult>("jump_to_row", {
          rowNumber1based: rowNum,
          byOriginal,
        });
        if (!res.found) {
          showToast(
            `Original CSV row #${rowNum.toLocaleString()} is hidden by active filters`,
            true
          );
          return;
        }
        setScrollToRequest({
          viewRow: res.viewRow,
          colIdx: selectedCell?.colIdx ?? 0,
          nonce: Date.now(),
        });
      } catch (err) {
        showToast(String(err), true);
      }
    },
    [selectedCell?.colIdx, showToast]
  );

  const handleFind = useCallback(
    async (query: string, backward: boolean) => {
      if (!fileInfo) return;
      const startRow = selectedCell ? selectedCell.viewRow : 0;
      const startCol = selectedCell
        ? backward
          ? selectedCell.colIdx
          : selectedCell.colIdx + 1
        : 0;

      try {
        const res = await invoke<FindMatch>("find_next", {
          query,
          startViewRow: startRow,
          startCol,
          backward,
        });
        if (!res.found) {
          showToast(`No matches found for "${query}"`);
          return;
        }
        setScrollToRequest({
          viewRow: res.viewRow,
          colIdx: res.colIdx,
          nonce: Date.now(),
        });
      } catch (err) {
        showToast(String(err), true);
      }
    },
    [fileInfo, selectedCell, showToast]
  );

  const handleExport = useCallback(
    async (format: "csv" | "xlsx") => {
      if (!fileInfo) return;
      const ext = format === "xlsx" ? "xlsx" : "csv";
      const dest = await saveDialog({
        title: `Export Current View as ${ext.toUpperCase()}`,
        defaultPath: fileInfo.path.replace(/\.[^.]+$/, `_export.${ext}`),
        filters: [
          {
            name: format === "xlsx" ? "Excel Workbook" : "CSV File",
            extensions: [ext],
          },
        ],
      });
      if (!dest) return;

      setProgress({
        operation: "export",
        percent: 5,
        message: `Exporting ${fileInfo.visibleRows.toLocaleString()} rows...`,
      });
      try {
        const res = await invoke<ExportResult>("export_view", {
          destPath: dest,
          format,
        });
        showToast(
          `Exported ${res.rowsExported.toLocaleString()} rows in ${res.elapsedMs} ms`
        );
      } catch (err) {
        showToast(String(err), true);
      } finally {
        setProgress(null);
      }
    },
    [fileInfo, showToast]
  );

  // Global keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const ctrl = e.ctrlKey || e.metaKey;
      if (!ctrl) return;

      const key = e.key.toLowerCase();
      if (key === "n") {
        e.preventDefault();
        handleNewWindow();
      } else if (key === "o") {
        e.preventDefault();
        handleOpenFileDialog();
      } else if (key === "g" && fileInfo) {
        e.preventDefault();
        jumpInputRef.current?.focus();
        jumpInputRef.current?.select();
      } else if (key === "f" && fileInfo) {
        e.preventDefault();
        findInputRef.current?.focus();
        findInputRef.current?.select();
      } else if (key === "s" && fileInfo && mode === "edit" && editState.unsavedCount > 0) {
        e.preventDefault();
        handleSave();
      } else if (
        key === "z" &&
        mode === "edit" &&
        !(document.activeElement instanceof HTMLInputElement)
      ) {
        e.preventDefault();
        handleUndo();
      } else if (
        key === "y" &&
        mode === "edit" &&
        !(document.activeElement instanceof HTMLInputElement)
      ) {
        e.preventDefault();
        handleRedo();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    fileInfo,
    mode,
    editState.unsavedCount,
    handleNewWindow,
    handleOpenFileDialog,
    handleSave,
    handleUndo,
    handleRedo,
  ]);

  return (
    <div className="app-shell">
      <Toolbar
        fileInfo={fileInfo}
        mode={mode}
        editState={editState}
        onOpenFile={handleOpenFileDialog}
        onNewWindow={handleNewWindow}
        onToggleMode={handleToggleMode}
        onSave={() => handleSave()}
        onSaveAs={handleSaveAs}
        onUndo={handleUndo}
        onRedo={handleRedo}
        onDiscardEdits={handleDiscardEdits}
        onJumpToRow={handleJumpToRow}
        onFind={handleFind}
        onExport={handleExport}
        onOpenParseSettings={() => {
          if (fileInfo) {
            setParseHasHeader(fileInfo.hasHeader);
            setParseDelimiter("auto");
            setParseModalOpen(true);
          }
        }}
        jumpInputRef={jumpInputRef}
        findInputRef={findInputRef}
      />

      {fileInfo && mode === "edit" && (
        <div className="edit-banner">
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <AlertTriangle size={14} />
            <strong>Edit Mode Active</strong> — Double-click any cell, press F2, or type to edit. Changes are staged safely in memory until you click <strong>Save</strong>.
          </span>
          <span>
            {editState.unsavedCount > 0
              ? `${editState.unsavedCount.toLocaleString()} unsaved change(s)`
              : "No unsaved changes"}
          </span>
        </div>
      )}

      {fileInfo ? (
        <>
          <FormulaBar
            selectedCell={selectedCell}
            columns={fileInfo.columns}
            mode={mode}
            onCommitEdit={handleCommitEdit}
          />
          <FilterBar
            filters={filters}
            sort={sort}
            columns={fileInfo.columns}
            onRemoveFilter={(colIdx) => handleApplyColumnFilter(colIdx, null)}
            onClearSort={() => handleApplySort(null)}
            onClearAll={handleClearAllFilters}
          />
          <VirtualGrid
            fileInfo={fileInfo}
            mode={mode}
            filters={filters}
            sort={sort}
            dataRevision={dataRevision}
            selectedCell={selectedCell}
            scrollToRequest={scrollToRequest}
            onSelectCell={setSelectedCell}
            onCommitEdit={handleCommitEdit}
            onApplyColumnFilter={handleApplyColumnFilter}
            onApplySort={handleApplySort}
            onNotify={(msg) => showToast(msg)}
          />
        </>
      ) : (
        <WelcomeScreen onOpenFile={handleOpenFileDialog} isDragOver={isDragOver} />
      )}

      <StatusBar
        fileInfo={fileInfo}
        mode={mode}
        editState={editState}
        selectedCell={selectedCell}
        lastQueryMs={lastQueryMs}
      />

      {/* Non-blocking Progress Modal */}
      {progress && (
        <div className="progress-overlay">
          <div className="progress-card">
            <div style={{ fontWeight: 700, fontSize: 14 }}>{progress.message}</div>
            <div className="progress-track">
              <div
                className="progress-fill"
                style={{ width: `${Math.min(100, Math.max(4, progress.percent))}%` }}
              />
            </div>
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                fontSize: 12,
                color: "var(--text-secondary)",
              }}
            >
              <span>{Math.round(progress.percent)}%</span>
              <button
                className="btn"
                style={{ height: 26 }}
                onClick={() => invoke("cancel_operation")}
              >
                Cancel
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Reopen Delimiter/Header Modal */}
      {parseModalOpen && fileInfo && (
        <div className="progress-overlay" onClick={() => setParseModalOpen(false)}>
          <div className="modal-card" onClick={(e) => e.stopPropagation()}>
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
                marginBottom: 14,
              }}
            >
              <strong style={{ fontSize: 15 }}>CSV Parsing Settings</strong>
              <button
                className="col-filter-btn"
                onClick={() => setParseModalOpen(false)}
              >
                <X size={15} />
              </button>
            </div>

            <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <label style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                <span className="popover-label">Delimiter</span>
                <select
                  className="popover-select"
                  value={parseDelimiter}
                  onChange={(e) => setParseDelimiter(e.target.value)}
                >
                  <option value="auto">Auto-detect ({fileInfo.delimiter})</option>
                  <option value=",">Comma (,)</option>
                  <option value=";">Semicolon (;)</option>
                  <option value={"\t"}>Tab (\t)</option>
                  <option value="|">Pipe (|)</option>
                </select>
              </label>

              <label style={{ display: "flex", alignItems: "center", gap: 8, cursor: "pointer" }}>
                <input
                  type="checkbox"
                  checked={parseHasHeader}
                  onChange={(e) => setParseHasHeader(e.target.checked)}
                />
                <span>First row contains column headers</span>
              </label>
            </div>

            <div
              style={{
                display: "flex",
                justifyContent: "flex-end",
                gap: 8,
                marginTop: 18,
              }}
            >
              <button className="btn" onClick={() => setParseModalOpen(false)}>
                Cancel
              </button>
              <button
                className="btn btn-primary"
                onClick={() => {
                  setParseModalOpen(false);
                  loadPath(
                    fileInfo.path,
                    parseDelimiter === "auto" ? null : parseDelimiter,
                    parseHasHeader
                  );
                }}
              >
                Reload File
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Toast Notification */}
      {toast && (
        <div className={`toast ${toast.isError ? "error" : ""}`}>{toast.text}</div>
      )}
    </div>
  );
};
export default App;
