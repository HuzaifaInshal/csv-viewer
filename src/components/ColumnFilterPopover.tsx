import React, { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowDownAZ, ArrowUpZA, X, Loader2, Eraser } from "lucide-react";
import {
  ColumnFilter,
  ColumnMeta,
  ConditionOp,
  DistinctValuesResponse,
  SortDirection,
  SortSpec,
  ValuesFilter,
} from "../types/csv";

interface ColumnFilterPopoverProps {
  column: ColumnMeta;
  anchorRect: { left: number; top: number; bottom: number; right: number };
  existingFilter: ColumnFilter | undefined;
  currentSort: SortSpec | null;
  onApplyFilter: (filter: ColumnFilter | null) => void;
  onApplySort: (sort: SortSpec | null) => void;
  onClose: () => void;
}

const CONDITION_OPTIONS: { value: ConditionOp; label: string }[] = [
  { value: "none", label: "No text/number condition" },
  { value: "equals", label: "Equals" },
  { value: "not_equals", label: "Does not equal" },
  { value: "contains", label: "Contains" },
  { value: "not_contains", label: "Does not contain" },
  { value: "starts_with", label: "Starts with" },
  { value: "ends_with", label: "Ends with" },
  { value: "greater_than", label: "Greater than" },
  { value: "greater_or_equal", label: "Greater than or equal" },
  { value: "less_than", label: "Less than" },
  { value: "less_or_equal", label: "Less than or equal" },
  { value: "between", label: "Between" },
  { value: "is_empty", label: "Is blank" },
  { value: "is_not_empty", label: "Is not blank" },
];

export const ColumnFilterPopover: React.FC<ColumnFilterPopoverProps> = ({
  column,
  anchorRect,
  existingFilter,
  currentSort,
  onApplyFilter,
  onApplySort,
  onClose,
}) => {
  const [condOp, setCondOp] = useState<ConditionOp>(
    existingFilter?.condition?.op ?? "none"
  );
  const [val1, setVal1] = useState(existingFilter?.condition?.value1 ?? "");
  const [val2, setVal2] = useState(existingFilter?.condition?.value2 ?? "");
  const [caseSensitive, setCaseSensitive] = useState(
    existingFilter?.condition?.caseSensitive ?? false
  );

  // Value checklist state:
  // mode = "exclude" means everything is checked EXCEPT `valuesSet`
  // mode = "include" means nothing is checked EXCEPT `valuesSet`
  const [listMode, setListMode] = useState<"include" | "exclude">(
    existingFilter?.valuesFilter?.mode ?? "exclude"
  );
  const [valuesSet, setValuesSet] = useState<Set<string>>(
    () => new Set(existingFilter?.valuesFilter?.values ?? [])
  );

  const [search, setSearch] = useState("");
  const [distinctResp, setDistinctResp] = useState<DistinctValuesResponse | null>(null);
  const [loadingDistinct, setLoadingDistinct] = useState(true);
  const reqIdRef = useRef(0);

  // Close on Escape
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  // Fetch distinct values (debounced when typing)
  useEffect(() => {
    const id = ++reqIdRef.current;
    setLoadingDistinct(true);
    const timer = setTimeout(async () => {
      try {
        const resp = await invoke<DistinctValuesResponse>("get_distinct_values", {
          colIdx: column.index,
          search,
          limit: 500,
        });
        if (reqIdRef.current === id) {
          setDistinctResp(resp);
        }
      } catch {
        // ignore
      } finally {
        if (reqIdRef.current === id) {
          setLoadingDistinct(false);
        }
      }
    }, search ? 180 : 0);

    return () => clearTimeout(timer);
  }, [column.index, search]);

  const popoverPos = useMemo(() => {
    const width = 310;
    const estHeight = 470;
    let left = anchorRect.left;
    if (left + width > window.innerWidth - 10) {
      left = Math.max(10, anchorRect.right - width);
    }
    let top = anchorRect.bottom + 4;
    if (top + estHeight > window.innerHeight - 10) {
      top = Math.max(10, window.innerHeight - estHeight - 10);
    }
    return { left, top };
  }, [anchorRect]);

  const isItemChecked = (val: string) => {
    if (listMode === "exclude") {
      return !valuesSet.has(val);
    }
    return valuesSet.has(val);
  };

  const toggleItem = (val: string) => {
    setValuesSet((prev) => {
      const next = new Set(prev);
      if (next.has(val)) {
        next.delete(val);
      } else {
        next.add(val);
      }
      return next;
    });
  };

  const allDisplayedChecked = useMemo(() => {
    if (!distinctResp || distinctResp.items.length === 0) {
      return listMode === "exclude" && valuesSet.size === 0;
    }
    if (search.trim() === "") {
      return listMode === "exclude" && valuesSet.size === 0;
    }
    return distinctResp.items.every((it) => isItemChecked(it.value));
  }, [distinctResp, listMode, valuesSet, search]);

  const handleToggleSelectAll = () => {
    if (search.trim() !== "" && distinctResp) {
      // When searching, toggling Select All switches to Include of matching items or clears
      if (allDisplayedChecked) {
        setListMode("include");
        setValuesSet(new Set());
      } else {
        setListMode("include");
        setValuesSet(new Set(distinctResp.items.map((i) => i.value)));
      }
      return;
    }

    if (listMode === "exclude" && valuesSet.size === 0) {
      setListMode("include");
      setValuesSet(new Set());
    } else {
      setListMode("exclude");
      setValuesSet(new Set());
    }
  };

  const handleApply = () => {
    const condition =
      condOp === "none"
        ? null
        : {
            op: condOp,
            value1: val1,
            value2: val2,
            caseSensitive,
          };

    let valuesFilter: ValuesFilter | null = null;
    if (listMode === "exclude") {
      if (valuesSet.size > 0) {
        valuesFilter = { mode: "exclude", values: Array.from(valuesSet) };
      }
    } else {
      valuesFilter = { mode: "include", values: Array.from(valuesSet) };
    }

    if (!condition && !valuesFilter) {
      onApplyFilter(null);
    } else {
      onApplyFilter({
        colIdx: column.index,
        condition,
        valuesFilter,
      });
    }
    onClose();
  };

  const handleClearColumn = () => {
    onApplyFilter(null);
    onClose();
  };

  const handleSortClick = (dir: SortDirection) => {
    if (
      currentSort &&
      currentSort.colIdx === column.index &&
      currentSort.direction === dir
    ) {
      onApplySort(null);
    } else {
      onApplySort({ colIdx: column.index, direction: dir });
    }
    onClose();
  };

  const isColSortedAsc =
    currentSort?.colIdx === column.index && currentSort.direction === "asc";
  const isColSortedDesc =
    currentSort?.colIdx === column.index && currentSort.direction === "desc";

  const needsVal1 =
    condOp !== "none" && condOp !== "is_empty" && condOp !== "is_not_empty";
  const needsVal2 = condOp === "between";

  return (
    <>
      <div className="popover-backdrop" onClick={onClose} />
      <div
        className="filter-popover"
        style={{ left: popoverPos.left, top: popoverPos.top }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="popover-header">
          <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {column.name}
          </span>
          <button
            className="col-filter-btn"
            onClick={onClose}
            title="Close"
          >
            <X size={14} />
          </button>
        </div>

        {/* Sort */}
        <div className="popover-section">
          <span className="popover-label">Sort</span>
          <div className="sort-row">
            <button
              className={`btn ${isColSortedAsc ? "active-sort" : ""}`}
              onClick={() => handleSortClick("asc")}
            >
              <ArrowDownAZ size={14} />
              <span>{column.colType === "number" ? "Smallest → Largest" : "Sort A → Z"}</span>
            </button>
            <button
              className={`btn ${isColSortedDesc ? "active-sort" : ""}`}
              onClick={() => handleSortClick("desc")}
            >
              <ArrowUpZA size={14} />
              <span>{column.colType === "number" ? "Largest → Smallest" : "Sort Z → A"}</span>
            </button>
          </div>
        </div>

        {/* Condition Filter */}
        <div className="popover-section">
          <span className="popover-label">Condition Filter</span>
          <select
            className="popover-select"
            value={condOp}
            onChange={(e) => setCondOp(e.target.value as ConditionOp)}
          >
            {CONDITION_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>

          {needsVal1 && (
            <div style={{ display: "flex", gap: 6 }}>
              <input
                type="text"
                className="popover-input"
                placeholder={needsVal2 ? "Min / Start value" : "Value..."}
                value={val1}
                onChange={(e) => setVal1(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") handleApply();
                }}
              />
              {needsVal2 && (
                <input
                  type="text"
                  className="popover-input"
                  placeholder="Max / End value"
                  value={val2}
                  onChange={(e) => setVal2(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") handleApply();
                  }}
                />
              )}
            </div>
          )}

          {needsVal1 && (
            <label
              style={{
                display: "flex",
                alignItems: "center",
                gap: 6,
                fontSize: 11.5,
                color: "var(--text-secondary)",
                cursor: "pointer",
              }}
            >
              <input
                type="checkbox"
                checked={caseSensitive}
                onChange={(e) => setCaseSensitive(e.target.checked)}
              />
              Case sensitive
            </label>
          )}
        </div>

        {/* Distinct Value Checklist */}
        <div className="popover-section" style={{ flex: 1, minHeight: 0 }}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <span className="popover-label">Values</span>
            {distinctResp && (
              <span style={{ fontSize: 11, color: "var(--text-muted)" }}>
                {distinctResp.truncated
                  ? `Top 500 of ${distinctResp.totalUniqueMatched.toLocaleString()}+`
                  : `${distinctResp.totalUniqueMatched.toLocaleString()} unique`}
              </span>
            )}
          </div>

          <input
            type="text"
            className="popover-input"
            placeholder="Search distinct values..."
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />

          <div className="checklist-box">
            <label
              className="check-item"
              style={{ fontWeight: 600, borderBottom: "1px solid #f1f5f9", marginBottom: 2 }}
            >
              <span className="check-item-left">
                <input
                  type="checkbox"
                  checked={allDisplayedChecked}
                  onChange={handleToggleSelectAll}
                />
                <span className="check-item-text">
                  {search.trim() ? "(Select Matching Results)" : "(Select All)"}
                </span>
              </span>
            </label>

            {loadingDistinct && !distinctResp ? (
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  gap: 6,
                  padding: 20,
                  color: "var(--text-secondary)",
                  fontSize: 12,
                }}
              >
                <Loader2 size={14} className="spin" />
                <span>Scanning values...</span>
              </div>
            ) : distinctResp && distinctResp.items.length === 0 ? (
              <div
                style={{
                  padding: 16,
                  textAlign: "center",
                  color: "var(--text-muted)",
                  fontSize: 12,
                }}
              >
                No matching values
              </div>
            ) : (
              distinctResp?.items.map((item) => {
                const checked = isItemChecked(item.value);
                const label = item.value === "" ? "(Blanks)" : item.value;
                return (
                  <label key={item.value} className="check-item" title={label}>
                    <span className="check-item-left">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => toggleItem(item.value)}
                      />
                      <span
                        className="check-item-text"
                        style={
                          item.value === ""
                            ? { fontStyle: "italic", color: "var(--text-muted)" }
                            : undefined
                        }
                      >
                        {label}
                      </span>
                    </span>
                    <span className="check-item-count">
                      {item.count.toLocaleString()}
                    </span>
                  </label>
                );
              })
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="popover-footer">
          <button className="btn" onClick={handleClearColumn}>
            <Eraser size={13} />
            <span>Clear</span>
          </button>
          <div style={{ display: "flex", gap: 6 }}>
            <button className="btn" onClick={onClose}>
              Cancel
            </button>
            <button className="btn btn-primary" onClick={handleApply}>
              Apply
            </button>
          </div>
        </div>
      </div>
    </>
  );
};
