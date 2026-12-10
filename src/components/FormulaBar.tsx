import React, { useEffect, useState } from "react";
import { Copy, Check } from "lucide-react";
import { AppMode, ColumnMeta, SelectedCell } from "../types/csv";

interface FormulaBarProps {
  selectedCell: SelectedCell | null;
  columns: ColumnMeta[];
  mode: AppMode;
  onCommitEdit: (origRow: number, colIdx: number, newValue: string) => void;
}

export const FormulaBar: React.FC<FormulaBarProps> = ({
  selectedCell,
  columns,
  mode,
  onCommitEdit,
}) => {
  const [draft, setDraft] = useState("");
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    setDraft(selectedCell?.value ?? "");
  }, [selectedCell]);

  const colName = selectedCell
    ? columns[selectedCell.colIdx]?.name ?? `Col ${selectedCell.colIdx + 1}`
    : "";

  const refLabel = selectedCell
    ? `Row ${(selectedCell.viewRow + 1).toLocaleString()} • ${colName}`
    : "No cell selected";

  const handleCopy = async () => {
    if (!selectedCell) return;
    try {
      await navigator.clipboard.writeText(selectedCell.value);
      setCopied(true);
      setTimeout(() => setCopied(false), 1200);
    } catch {
      // ignore
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter" && selectedCell && mode === "edit") {
      onCommitEdit(selectedCell.origRow, selectedCell.colIdx, draft);
      e.currentTarget.blur();
    } else if (e.key === "Escape") {
      setDraft(selectedCell?.value ?? "");
      e.currentTarget.blur();
    }
  };

  return (
    <div className="formula-bar">
      <div className="cell-ref-box" title={refLabel}>
        {refLabel}
      </div>
      <span className="fx-badge">fx</span>
      <input
        type="text"
        className="formula-input"
        value={draft}
        readOnly={mode !== "edit" || !selectedCell}
        placeholder={
          selectedCell
            ? mode === "edit"
              ? "Edit cell value and press Enter..."
              : "Read-Only cell preview"
            : "Click any cell to inspect its full contents"
        }
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={handleKeyDown}
        onBlur={() => {
          if (selectedCell && mode === "edit" && draft !== selectedCell.value) {
            onCommitEdit(selectedCell.origRow, selectedCell.colIdx, draft);
          }
        }}
      />
      {selectedCell && (
        <button
          className="btn btn-icon"
          style={{ height: 24 }}
          onClick={handleCopy}
          title="Copy cell value (Ctrl+C)"
        >
          {copied ? <Check size={13} color="#107c41" /> : <Copy size={13} />}
        </button>
      )}
    </div>
  );
};
