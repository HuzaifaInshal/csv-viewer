import React, { useRef, useState } from "react";
import {
  FolderOpen,
  Lock,
  Pencil,
  Save,
  Undo2,
  Redo2,
  Download,
  Search,
  ArrowDownToLine,
  Settings2,
  Table2,
  ChevronUp,
  ChevronDown,
  RotateCcw,
  Plus,
} from "lucide-react";
import { AppMode, EditStateInfo, FileInfo } from "../types/csv";

interface ToolbarProps {
  fileInfo: FileInfo | null;
  mode: AppMode;
  editState: EditStateInfo;
  onOpenFile: () => void;
  onNewWindow: () => void;
  onToggleMode: (mode: AppMode) => void;
  onSave: () => void;
  onSaveAs: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onDiscardEdits: () => void;
  onJumpToRow: (rowNum: number, byOriginal: boolean) => void;
  onFind: (query: string, backward: boolean) => void;
  onExport: (format: "csv" | "xlsx") => void;
  onOpenParseSettings: () => void;
  jumpInputRef: React.RefObject<HTMLInputElement | null>;
  findInputRef: React.RefObject<HTMLInputElement | null>;
}

export const Toolbar: React.FC<ToolbarProps> = ({
  fileInfo,
  mode,
  editState,
  onOpenFile,
  onNewWindow,
  onToggleMode,
  onSave,
  onSaveAs,
  onUndo,
  onRedo,
  onDiscardEdits,
  onJumpToRow,
  onFind,
  onExport,
  onOpenParseSettings,
  jumpInputRef,
  findInputRef,
}) => {
  const [jumpText, setJumpText] = useState("");
  const [jumpByOrig, setJumpByOrig] = useState(false);
  const [findText, setFindText] = useState("");
  const [exportOpen, setExportOpen] = useState(false);
  const exportRef = useRef<HTMLDivElement>(null);

  const handleJumpSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const cleaned = jumpText.replace(/,/g, "").trim();
    const n = Number(cleaned);
    if (!Number.isFinite(n) || n < 1) return;
    onJumpToRow(Math.floor(n), jumpByOrig);
  };

  const handleFindSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (findText.trim()) {
      onFind(findText, false);
    }
  };

  return (
    <div className={`toolbar ${mode === "edit" ? "edit-mode" : ""}`}>
      <div className="toolbar-group">
        <div className="brand-pill">
          <Table2 size={18} />
          <span>GridScale CSV</span>
        </div>

        <button
          className="btn btn-primary"
          onClick={onOpenFile}
          title="Open CSV File (Ctrl+O)"
        >
          <FolderOpen size={15} />
          <span>Open CSV</span>
        </button>

        <button
          className="btn"
          onClick={onNewWindow}
          title="Open a new window for another file (Ctrl+N)"
        >
          <Plus size={15} />
          <span>New Window</span>
        </button>

        {fileInfo && (
          <button
            className="btn btn-icon"
            onClick={onOpenParseSettings}
            title="Delimiter & Header Settings"
          >
            <Settings2 size={15} />
          </button>
        )}
      </div>

      {fileInfo && (
        <>
          <div className="toolbar-divider" />

          {/* Read-Only / Write Mode Switch */}
          <div className="toolbar-group">
            <div className="mode-switch" title="Switch between safe Read-Only viewing and Edit Mode">
              <button
                type="button"
                className={`mode-btn ${mode === "readonly" ? "active-readonly" : ""}`}
                onClick={() => onToggleMode("readonly")}
              >
                <Lock size={12} />
                <span>Read-Only</span>
              </button>
              <button
                type="button"
                className={`mode-btn ${mode === "edit" ? "active-edit" : ""}`}
                onClick={() => onToggleMode("edit")}
              >
                <Pencil size={12} />
                <span>Edit Mode</span>
              </button>
            </div>
          </div>

          {mode === "edit" && (
            <div className="toolbar-group">
              <button
                className="btn btn-icon"
                onClick={onUndo}
                disabled={!editState.canUndo}
                title="Undo (Ctrl+Z)"
              >
                <Undo2 size={15} />
              </button>
              <button
                className="btn btn-icon"
                onClick={onRedo}
                disabled={!editState.canRedo}
                title="Redo (Ctrl+Y)"
              >
                <Redo2 size={15} />
              </button>
              <button
                className="btn btn-edit-save"
                onClick={onSave}
                disabled={editState.unsavedCount === 0}
                title="Save Changes Safely (Ctrl+S)"
              >
                <Save size={14} />
                <span>
                  Save{editState.unsavedCount > 0 ? ` (${editState.unsavedCount})` : ""}
                </span>
              </button>
              <button
                className="btn"
                onClick={onSaveAs}
                title="Save a Copy As..."
              >
                <span>Save As</span>
              </button>
              {editState.unsavedCount > 0 && (
                <button
                  className="btn btn-icon"
                  onClick={onDiscardEdits}
                  title="Discard Unsaved Edits"
                >
                  <RotateCcw size={14} />
                </button>
              )}
            </div>
          )}

          <div className="toolbar-divider" />

          {/* Jump to Row */}
          <form className="compact-input-group" onSubmit={handleJumpSubmit}>
            <span className="compact-label" title="Jump to any row (Ctrl+G)">
              <ArrowDownToLine size={13} style={{ marginRight: 4 }} />
              Row
            </span>
            <input
              ref={jumpInputRef}
              type="text"
              inputMode="numeric"
              className="compact-input mono"
              placeholder={`1 - ${fileInfo.visibleRows.toLocaleString()}`}
              value={jumpText}
              onChange={(e) => setJumpText(e.target.value)}
            />
            {fileInfo.isFiltered && (
              <select
                className="compact-select"
                value={jumpByOrig ? "orig" : "view"}
                onChange={(e) => setJumpByOrig(e.target.value === "orig")}
                title="Jump by Filtered View Row or Original CSV Row"
              >
                <option value="view">View #</option>
                <option value="orig">CSV #</option>
              </select>
            )}
            <button type="submit" className="compact-go-btn">
              Go
            </button>
          </form>

          {/* Find in CSV */}
          <form className="compact-input-group" onSubmit={handleFindSubmit}>
            <span className="compact-label" title="Find text (Ctrl+F)">
              <Search size={13} />
            </span>
            <input
              ref={findInputRef}
              type="text"
              className="compact-input"
              style={{ width: 135 }}
              placeholder="Find in sheet..."
              value={findText}
              onChange={(e) => setFindText(e.target.value)}
            />
            <button
              type="button"
              className="compact-go-btn"
              onClick={() => findText.trim() && onFind(findText, true)}
              title="Previous Match"
              style={{ padding: "0 6px" }}
            >
              <ChevronUp size={14} />
            </button>
            <button
              type="submit"
              className="compact-go-btn"
              title="Next Match"
              style={{ padding: "0 6px" }}
            >
              <ChevronDown size={14} />
            </button>
          </form>

          {/* Export */}
          <div className="toolbar-group" style={{ position: "relative", marginLeft: "auto" }} ref={exportRef}>
            <button
              className="btn"
              onClick={() => setExportOpen((v) => !v)}
              title="Export current filtered/edited view"
            >
              <Download size={14} />
              <span>Export</span>
            </button>
            {exportOpen && (
              <>
                <div
                  className="popover-backdrop"
                  onClick={() => setExportOpen(false)}
                />
                <div
                  style={{
                    position: "absolute",
                    top: "100%",
                    right: 0,
                    marginTop: 4,
                    width: 220,
                    background: "#ffffff",
                    border: "1px solid var(--border-strong)",
                    borderRadius: 8,
                    boxShadow: "var(--shadow-lg)",
                    padding: 6,
                    zIndex: 120,
                    display: "flex",
                    flexDirection: "column",
                    gap: 4,
                  }}
                >
                  <button
                    className="btn"
                    style={{ justifyContent: "flex-start", border: "none" }}
                    onClick={() => {
                      setExportOpen(false);
                      onExport("csv");
                    }}
                  >
                    Export View as CSV (.csv)
                  </button>
                  <button
                    className="btn"
                    style={{ justifyContent: "flex-start", border: "none" }}
                    disabled={fileInfo.visibleRows >= 1048576}
                    title={
                      fileInfo.visibleRows >= 1048576
                        ? "Excel limit is 1,048,575 data rows. Apply a filter first."
                        : "Export to Excel Workbook"
                    }
                    onClick={() => {
                      setExportOpen(false);
                      onExport("xlsx");
                    }}
                  >
                    Export View as Excel (.xlsx)
                  </button>
                </div>
              </>
            )}
          </div>
        </>
      )}
    </div>
  );
};
