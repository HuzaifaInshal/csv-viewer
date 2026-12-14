import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Filter, ChevronDown, ArrowUp, ArrowDown } from "lucide-react";
import {
  AppMode,
  ColumnFilter,
  ColumnMeta,
  FileInfo,
  GridRow,
  RowSliceResponse,
  SelectedCell,
  SortSpec,
} from "../types/csv";
import { ColumnFilterPopover } from "./ColumnFilterPopover";

const ROW_HEIGHT = 26;

interface ScrollToRequest {
  viewRow: number;
  colIdx?: number;
  nonce: number;
}

interface VirtualGridProps {
  fileInfo: FileInfo;
  mode: AppMode;
  filters: ColumnFilter[];
  sort: SortSpec | null;
  dataRevision: number;
  selectedCell: SelectedCell | null;
  scrollToRequest: ScrollToRequest | null;
  onSelectCell: (cell: SelectedCell | null) => void;
  onCommitEdit: (origRow: number, colIdx: number, newValue: string) => Promise<void>;
  onApplyColumnFilter: (colIdx: number, filter: ColumnFilter | null) => void;
  onApplySort: (sort: SortSpec | null) => void;
  onNotify: (msg: string) => void;
}

export const VirtualGrid: React.FC<VirtualGridProps> = ({
  fileInfo,
  mode,
  filters,
  sort,
  dataRevision,
  selectedCell,
  scrollToRequest,
  onSelectCell,
  onCommitEdit,
  onApplyColumnFilter,
  onApplySort,
  onNotify,
}) => {
  const viewportRef = useRef<HTMLDivElement>(null);
  const scrollAreaRef = useRef<HTMLDivElement>(null);
  const trackRef = useRef<HTMLDivElement>(null);
  const gridWrapperRef = useRef<HTMLDivElement>(null);

  const [viewportHeight, setViewportHeight] = useState(500);
  const [topRow, setTopRow] = useState(0);
  const [rowCache, setRowCache] = useState<Map<number, GridRow>>(() => new Map());
  const [colWidths, setColWidths] = useState<number[]>([]);
  const [editingCell, setEditingCell] = useState<{
    viewRow: number;
    origRow: number;
    colIdx: number;
    draft: string;
  } | null>(null);

  const [openFilterCol, setOpenFilterCol] = useState<{
    col: ColumnMeta;
    rect: { left: number; top: number; bottom: number; right: number };
  } | null>(null);

  const [isDraggingThumb, setIsDraggingThumb] = useState(false);

  const fetchSeqRef = useRef(0);
  const inflightRangeRef = useRef<{ start: number; end: number; rev: number } | null>(null);
  const topRowRef = useRef(topRow);
  topRowRef.current = topRow;

  const totalVisible = fileInfo.visibleRows;
  const visibleCount = Math.max(1, Math.floor(viewportHeight / ROW_HEIGHT));
  const renderCount = visibleCount + 2;
  const maxTopRow = Math.max(0, totalVisible - visibleCount);

  // Initialize column widths on new file
  useEffect(() => {
    setColWidths(fileInfo.columns.map((c) => c.suggestedWidth || 140));
    setTopRow(0);
    setEditingCell(null);
  }, [fileInfo.path, fileInfo.columns.length]);

  // Clear row cache whenever underlying file/filter/sort/edit revision changes
  useEffect(() => {
    setRowCache(new Map());
    inflightRangeRef.current = null;
    setTopRow((prev) => Math.min(prev, Math.max(0, fileInfo.visibleRows - visibleCount)));
  }, [dataRevision, fileInfo.path, fileInfo.visibleRows, visibleCount]);

  // Observe viewport height
  useEffect(() => {
    const el = viewportRef.current;
    if (!el) return;
    const update = () => {
      setViewportHeight(el.clientHeight || 500);
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Ensure visible rows are fetched
  useEffect(() => {
    if (totalVisible === 0) return;

    const startNeeded = topRow;
    const endNeeded = Math.min(totalVisible - 1, topRow + renderCount - 1);

    let allPresent = true;
    for (let r = startNeeded; r <= endNeeded; r++) {
      if (!rowCache.has(r)) {
        allPresent = false;
        break;
      }
    }
    if (allPresent) return;

    const fetchStart = Math.max(0, startNeeded - 25);
    const fetchCount = Math.min(totalVisible - fetchStart, renderCount + 75);

    const inflight = inflightRangeRef.current;
    if (
      inflight &&
      inflight.rev === dataRevision &&
      inflight.start <= startNeeded &&
      inflight.end >= endNeeded
    ) {
      return;
    }

    const seq = ++fetchSeqRef.current;
    inflightRangeRef.current = {
      start: fetchStart,
      end: fetchStart + fetchCount - 1,
      rev: dataRevision,
    };

    invoke<RowSliceResponse>("get_rows", {
      startViewRow: fetchStart,
      count: fetchCount,
    })
      .then((resp) => {
        if (fetchSeqRef.current !== seq) return;
        setRowCache((prev) => {
          const next = new Map(prev);
          // Bound cache size to ~2500 rows for lean memory
          if (next.size > 2500) {
            next.clear();
          }
          for (const row of resp.rows) {
            next.set(row.viewRow, row);
          }
          return next;
        });
      })
      .catch(() => {
        // ignore transient cancel
      });
  }, [topRow, renderCount, totalVisible, dataRevision, rowCache]);

  // Handle Jump-to-row / Find requests
  useEffect(() => {
    if (!scrollToRequest) return;
    const targetRow = Math.max(0, Math.min(totalVisible - 1, scrollToRequest.viewRow));
    const centeredTop = Math.max(
      0,
      Math.min(maxTopRow, targetRow - Math.floor(visibleCount / 3))
    );
    setTopRow(centeredTop);

    // Fetch target row immediately so selection & FormulaBar update right away
    invoke<RowSliceResponse>("get_rows", {
      startViewRow: Math.max(0, centeredTop),
      count: Math.min(totalVisible - centeredTop, renderCount + 30),
    })
      .then((resp) => {
        setRowCache((prev) => {
          const next = new Map(prev);
          for (const row of resp.rows) {
            next.set(row.viewRow, row);
          }
          return next;
        });
        const matched = resp.rows.find((r) => r.viewRow === targetRow);
        if (matched) {
          const colIdx = scrollToRequest.colIdx ?? selectedCell?.colIdx ?? 0;
          onSelectCell({
            viewRow: matched.viewRow,
            origRow: matched.origRow,
            colIdx,
            value: matched.cells[colIdx] ?? "",
          });
          scrollColumnIntoView(colIdx);
        }
      })
      .catch(() => {});
  }, [scrollToRequest]);

  // Keep selectedCell value synced after edits/undos
  useEffect(() => {
    if (!selectedCell) return;
    const row = rowCache.get(selectedCell.viewRow);
    if (row && row.origRow === selectedCell.origRow) {
      const latestVal = row.cells[selectedCell.colIdx] ?? "";
      if (latestVal !== selectedCell.value) {
        onSelectCell({
          ...selectedCell,
          value: latestVal,
        });
      }
    }
  }, [rowCache, selectedCell, onSelectCell]);

  const gutterWidth = useMemo(() => {
    const digits = Math.max(4, String(fileInfo.totalRows).length);
    if (fileInfo.isFiltered || sort !== null) {
      return Math.max(108, digits * 14 + 28);
    }
    return Math.max(66, digits * 9 + 22);
  }, [fileInfo.totalRows, fileInfo.isFiltered, sort]);

  const scrollColumnIntoView = useCallback(
    (colIdx: number) => {
      const area = scrollAreaRef.current;
      if (!area) return;
      let colLeft = gutterWidth;
      for (let i = 0; i < colIdx; i++) {
        colLeft += colWidths[i] ?? 140;
      }
      const colRight = colLeft + (colWidths[colIdx] ?? 140);
      const visibleLeft = area.scrollLeft + gutterWidth;
      const visibleRight = area.scrollLeft + area.clientWidth;

      if (colLeft < visibleLeft) {
        area.scrollLeft = Math.max(0, colLeft - gutterWidth);
      } else if (colRight > visibleRight) {
        area.scrollLeft = colRight - area.clientWidth + 12;
      }
    },
    [colWidths, gutterWidth]
  );

  // Mouse wheel scrolling. Horizontal trackpad/wheel gestures must never
  // nudge the virtual row position, so they are ignored for vertical scroll.
  const handleWheel = (e: React.WheelEvent) => {
    if (openFilterCol) return;

    const absX = Math.abs(e.deltaX);
    const absY = Math.abs(e.deltaY);

    // Bias towards horizontal: small vertical noise must not scroll rows.
    if (e.shiftKey || (absX > 0 && absX >= absY * 0.5)) {
      // Some browsers only report deltaY with Shift+wheel; translate it into
      // horizontal scrolling ourselves. Otherwise the native scroll area
      // already handles deltaX.
      const area = scrollAreaRef.current;
      if (area && e.shiftKey && absX === 0) {
        area.scrollLeft += e.deltaY;
        e.preventDefault();
      }
      return;
    }

    // Ignore tiny diagonal noise (common with touchpads).
    if (absY < 0.5) return;

    const rowsDelta =
      e.deltaY > 0
        ? Math.max(1, Math.round(e.deltaY / 32) * 3)
        : -Math.max(1, Math.round(Math.abs(e.deltaY) / 32) * 3);
    setTopRow((prev) => Math.max(0, Math.min(maxTopRow, prev + rowsDelta)));
  };

  // Virtual scrollbar geometry
  const trackHeight = trackRef.current?.clientHeight ?? viewportHeight;
  const thumbHeight =
    totalVisible <= visibleCount
      ? trackHeight
      : Math.max(28, Math.min(trackHeight, (visibleCount / totalVisible) * trackHeight));
  const maxThumbTop = Math.max(0, trackHeight - thumbHeight);
  const thumbTop = maxTopRow === 0 ? 0 : (topRow / maxTopRow) * maxThumbTop;

  const handleThumbMouseDown = (e: React.MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
    setIsDraggingThumb(true);
    const startY = e.clientY;
    const startThumbTop = thumbTop;

    const onMove = (me: MouseEvent) => {
      if (maxThumbTop <= 0) return;
      const dy = me.clientY - startY;
      const nextThumbTop = Math.max(0, Math.min(maxThumbTop, startThumbTop + dy));
      const nextRow = Math.round((nextThumbTop / maxThumbTop) * maxTopRow);
      setTopRow(nextRow);
    };

    const onUp = () => {
      setIsDraggingThumb(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const handleTrackClick = (e: React.MouseEvent) => {
    if (!trackRef.current || maxThumbTop <= 0) return;
    const rect = trackRef.current.getBoundingClientRect();
    const clickY = e.clientY - rect.top - thumbHeight / 2;
    const ratio = Math.max(0, Math.min(1, clickY / maxThumbTop));
    setTopRow(Math.round(ratio * maxTopRow));
  };

  // Column resizing
  const startColumnResize = (e: React.MouseEvent, colIdx: number) => {
    e.stopPropagation();
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = colWidths[colIdx] ?? 140;

    const onMove = (me: MouseEvent) => {
      const nextWidth = Math.max(64, Math.min(700, startWidth + (me.clientX - startX)));
      setColWidths((prev) => {
        const copy = [...prev];
        copy[colIdx] = nextWidth;
        return copy;
      });
    };

    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const autoFitColumn = (colIdx: number) => {
    const headerLen = fileInfo.columns[colIdx]?.name.length ?? 8;
    let maxLen = headerLen;
    for (let r = topRow; r < Math.min(totalVisible, topRow + visibleCount); r++) {
      const row = rowCache.get(r);
      if (row) {
        const val = row.cells[colIdx] ?? "";
        maxLen = Math.max(maxLen, Math.min(80, val.length));
      }
    }
    const fitted = Math.max(84, Math.min(520, maxLen * 8 + 44));
    setColWidths((prev) => {
      const copy = [...prev];
      copy[colIdx] = fitted;
      return copy;
    });
  };

  const commitInlineEdit = async (moveDir?: "down" | "right") => {
    if (!editingCell) return;
    const { viewRow, origRow, colIdx, draft } = editingCell;
    setEditingCell(null);
    await onCommitEdit(origRow, colIdx, draft);

    if (moveDir === "down" && viewRow + 1 < totalVisible) {
      moveSelection(viewRow + 1, colIdx);
    } else if (moveDir === "right" && colIdx + 1 < fileInfo.columns.length) {
      moveSelection(viewRow, colIdx + 1);
    }
    gridWrapperRef.current?.focus();
  };

  const moveSelection = useCallback(
    (nextViewRow: number, nextColIdx: number) => {
      const clampedRow = Math.max(0, Math.min(totalVisible - 1, nextViewRow));
      const clampedCol = Math.max(0, Math.min(fileInfo.columns.length - 1, nextColIdx));

      if (clampedRow < topRowRef.current) {
        setTopRow(clampedRow);
      } else if (clampedRow >= topRowRef.current + visibleCount) {
        setTopRow(Math.max(0, clampedRow - visibleCount + 1));
      }
      scrollColumnIntoView(clampedCol);

      const cached = rowCache.get(clampedRow);
      if (cached) {
        onSelectCell({
          viewRow: clampedRow,
          origRow: cached.origRow,
          colIdx: clampedCol,
          value: cached.cells[clampedCol] ?? "",
        });
      } else {
        invoke<RowSliceResponse>("get_rows", {
          startViewRow: clampedRow,
          count: 1,
        }).then((resp) => {
          const r = resp.rows[0];
          if (r) {
            onSelectCell({
              viewRow: r.viewRow,
              origRow: r.origRow,
              colIdx: clampedCol,
              value: r.cells[clampedCol] ?? "",
            });
          }
        });
      }
    },
    [totalVisible, fileInfo.columns.length, visibleCount, rowCache, onSelectCell, scrollColumnIntoView]
  );

  const handleGridKeyDown = async (e: React.KeyboardEvent) => {
    if (editingCell) return; // handled by inline input

    // Copy selected cell
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c") {
      if (selectedCell) {
        e.preventDefault();
        try {
          await navigator.clipboard.writeText(selectedCell.value);
          onNotify("Copied cell value");
        } catch {
          // ignore
        }
      }
      return;
    }

    if (!selectedCell && totalVisible > 0) {
      if (["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(e.key)) {
        e.preventDefault();
        moveSelection(topRow, 0);
      }
      return;
    }

    if (!selectedCell) return;

    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        moveSelection(selectedCell.viewRow + 1, selectedCell.colIdx);
        break;
      case "ArrowUp":
        e.preventDefault();
        moveSelection(selectedCell.viewRow - 1, selectedCell.colIdx);
        break;
      case "ArrowRight":
      case "Tab":
        e.preventDefault();
        moveSelection(selectedCell.viewRow, selectedCell.colIdx + 1);
        break;
      case "ArrowLeft":
        e.preventDefault();
        moveSelection(selectedCell.viewRow, selectedCell.colIdx - 1);
        break;
      case "PageDown":
        e.preventDefault();
        moveSelection(selectedCell.viewRow + Math.max(1, visibleCount - 2), selectedCell.colIdx);
        break;
      case "PageUp":
        e.preventDefault();
        moveSelection(selectedCell.viewRow - Math.max(1, visibleCount - 2), selectedCell.colIdx);
        break;
      case "Home":
        e.preventDefault();
        if (e.ctrlKey || e.metaKey) {
          moveSelection(0, 0);
        } else {
          moveSelection(selectedCell.viewRow, 0);
        }
        break;
      case "End":
        e.preventDefault();
        if (e.ctrlKey || e.metaKey) {
          moveSelection(totalVisible - 1, fileInfo.columns.length - 1);
        } else {
          moveSelection(selectedCell.viewRow, fileInfo.columns.length - 1);
        }
        break;
      case "F2":
      case "Enter":
        if (mode === "edit") {
          e.preventDefault();
          setEditingCell({
            viewRow: selectedCell.viewRow,
            origRow: selectedCell.origRow,
            colIdx: selectedCell.colIdx,
            draft: selectedCell.value,
          });
        }
        break;
      default:
        // Direct typing in Edit Mode starts inline editing like Excel
        if (
          mode === "edit" &&
          e.key.length === 1 &&
          !e.ctrlKey &&
          !e.metaKey &&
          !e.altKey
        ) {
          e.preventDefault();
          setEditingCell({
            viewRow: selectedCell.viewRow,
            origRow: selectedCell.origRow,
            colIdx: selectedCell.colIdx,
            draft: e.key,
          });
        }
        break;
    }
  };

  const totalTableWidth = useMemo(
    () =>
      gutterWidth +
      fileInfo.columns.reduce((sum, _, idx) => sum + (colWidths[idx] ?? 140), 0),
    [gutterWidth, fileInfo.columns, colWidths]
  );

  const filterMap = useMemo(() => {
    const m = new Map<number, ColumnFilter>();
    for (const f of filters) {
      if ((f.condition && f.condition.op !== "none") || f.valuesFilter) {
        m.set(f.colIdx, f);
      }
    }
    return m;
  }, [filters]);

  const visibleRowsList: number[] = [];
  const endRender = Math.min(totalVisible, topRow + renderCount);
  for (let r = topRow; r < endRender; r++) {
    visibleRowsList.push(r);
  }

  return (
    <div
      ref={gridWrapperRef}
      className="grid-wrapper"
      tabIndex={0}
      onWheel={handleWheel}
      onKeyDown={handleGridKeyDown}
    >
      <div className="grid-scroll-area" ref={scrollAreaRef}>
        <div
          className="grid-content-inner"
          style={{ width: Math.max(totalTableWidth, 100) }}
        >
          {/* Sticky Header Row */}
          <div className="grid-header-row" style={{ width: totalTableWidth }}>
            <div className="grid-gutter-header" style={{ width: gutterWidth }}>
              {fileInfo.isFiltered || sort ? "View # / CSV #" : "#"}
            </div>
            {fileInfo.columns.map((col, idx) => {
              const width = colWidths[idx] ?? 140;
              const hasFilter = filterMap.has(col.index);
              const isSortedAsc = sort?.colIdx === col.index && sort.direction === "asc";
              const isSortedDesc = sort?.colIdx === col.index && sort.direction === "desc";

              return (
                <div
                  key={col.index}
                  className={`grid-col-header ${hasFilter ? "filtered" : ""}`}
                  style={{ width }}
                >
                  <div className="col-title-wrap" title={`${col.name} (${col.colType})`}>
                    <span className="col-type-badge">
                      {col.colType === "number" ? "#" : "Aa"}
                    </span>
                    <span className="col-name-text">{col.name}</span>
                    {isSortedAsc && <ArrowUp size={12} color="#107c41" />}
                    {isSortedDesc && <ArrowDown size={12} color="#107c41" />}
                  </div>

                  <button
                    type="button"
                    className={`col-filter-btn ${hasFilter ? "active" : ""}`}
                    title={`Filter & Sort "${col.name}"`}
                    onClick={(e) => {
                      e.stopPropagation();
                      const rect = e.currentTarget.getBoundingClientRect();
                      setOpenFilterCol({ col, rect });
                    }}
                  >
                    {hasFilter ? <Filter size={12} /> : <ChevronDown size={13} />}
                  </button>

                  <div
                    className="col-resize-handle"
                    onMouseDown={(e) => startColumnResize(e, idx)}
                    onDoubleClick={() => autoFitColumn(idx)}
                    title="Drag to resize • Double-click to auto-fit"
                  />
                </div>
              );
            })}
          </div>

          {/* Virtual Rows Viewport */}
          <div className="grid-rows-viewport" ref={viewportRef}>
            {totalVisible === 0 ? (
              <div
                style={{
                  padding: 48,
                  textAlign: "center",
                  color: "var(--text-secondary)",
                }}
              >
                <p style={{ fontSize: 15, fontWeight: 600, margin: "0 0 6px 0" }}>
                  No rows match your current filters
                </p>
                <p style={{ fontSize: 12.5, color: "var(--text-muted)", margin: 0 }}>
                  Clear one or more column filters above to see rows again.
                </p>
              </div>
            ) : (
              visibleRowsList.map((viewRow) => {
                const row = rowCache.get(viewRow);
                const isSelectedRow = selectedCell?.viewRow === viewRow;
                const editedSet = row ? new Set(row.editedCols) : null;

                return (
                  <div
                    key={viewRow}
                    className={`grid-row ${viewRow % 2 === 1 ? "alt" : ""} ${
                      isSelectedRow ? "selected-row" : ""
                    }`}
                    style={{ width: totalTableWidth }}
                  >
                    <div className="grid-gutter-cell" style={{ width: gutterWidth }}>
                      <span>{(viewRow + 1).toLocaleString()}</span>
                      {(fileInfo.isFiltered || sort) && row && (
                        <span
                          className="orig-row-tag"
                          title={`Original CSV Row #${(row.origRow + 1).toLocaleString()}`}
                        >
                          #{(row.origRow + 1).toLocaleString()}
                        </span>
                      )}
                    </div>

                    {fileInfo.columns.map((col, colIdx) => {
                      const width = colWidths[colIdx] ?? 140;
                      const val = row ? row.cells[colIdx] ?? "" : "";
                      const isSelected =
                        selectedCell?.viewRow === viewRow && selectedCell.colIdx === colIdx;
                      const isEditing =
                        editingCell?.viewRow === viewRow && editingCell.colIdx === colIdx;
                      const isModified = editedSet ? editedSet.has(colIdx) : false;

                      return (
                        <div
                          key={colIdx}
                          className={`grid-cell ${
                            col.colType === "number" ? "numeric" : ""
                          } ${isSelected ? "selected-cell" : ""} ${
                            isSelected && mode === "edit" ? "edit-mode-selected" : ""
                          } ${isModified ? "modified-cell" : ""}`}
                          style={{ width }}
                          onClick={() => {
                            if (!row) return;
                            onSelectCell({
                              viewRow,
                              origRow: row.origRow,
                              colIdx,
                              value: val,
                            });
                          }}
                          onDoubleClick={() => {
                            if (!row) return;
                            if (mode === "edit") {
                              setEditingCell({
                                viewRow,
                                origRow: row.origRow,
                                colIdx,
                                draft: val,
                              });
                            } else {
                              onNotify("Switch to Edit Mode to modify cells");
                            }
                          }}
                        >
                          {isEditing ? (
                            <input
                              type="text"
                              autoFocus
                              className="cell-inline-input"
                              value={editingCell.draft}
                              onChange={(e) =>
                                setEditingCell((prev) =>
                                  prev ? { ...prev, draft: e.target.value } : null
                                )
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                  e.preventDefault();
                                  commitInlineEdit("down");
                                } else if (e.key === "Tab") {
                                  e.preventDefault();
                                  commitInlineEdit("right");
                                } else if (e.key === "Escape") {
                                  e.preventDefault();
                                  setEditingCell(null);
                                  gridWrapperRef.current?.focus();
                                }
                              }}
                              onBlur={() => commitInlineEdit()}
                            />
                          ) : (
                            <span className="cell-text-span" title={val}>
                              {row ? val : "…"}
                            </span>
                          )}
                        </div>
                      );
                    })}
                  </div>
                );
              })
            )}
          </div>
        </div>
      </div>

      {/* Custom 64-bit Safe Virtual Vertical Scrollbar */}
      <div
        ref={trackRef}
        className="virtual-vscroll"
        onMouseDown={handleTrackClick}
        title={`Row ${(topRow + 1).toLocaleString()} of ${totalVisible.toLocaleString()}`}
      >
        <div
          className={`virtual-vscroll-thumb ${isDraggingThumb ? "dragging" : ""}`}
          style={{
            height: thumbHeight,
            transform: `translateY(${thumbTop}px)`,
          }}
          onMouseDown={handleThumbMouseDown}
        />
      </div>

      {/* Column Filter & Sort Popover */}
      {openFilterCol && (
        <ColumnFilterPopover
          column={openFilterCol.col}
          anchorRect={openFilterCol.rect}
          existingFilter={filterMap.get(openFilterCol.col.index)}
          currentSort={sort}
          onApplyFilter={(f) => onApplyColumnFilter(openFilterCol.col.index, f)}
          onApplySort={onApplySort}
          onClose={() => setOpenFilterCol(null)}
        />
      )}
    </div>
  );
};
