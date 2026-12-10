import React from "react";
import { Filter, X, ArrowUpDown } from "lucide-react";
import { ColumnFilter, ColumnMeta, SortSpec } from "../types/csv";

interface FilterBarProps {
  filters: ColumnFilter[];
  sort: SortSpec | null;
  columns: ColumnMeta[];
  onRemoveFilter: (colIdx: number) => void;
  onClearSort: () => void;
  onClearAll: () => void;
}

function describeCondition(f: ColumnFilter): string[] {
  const parts: string[] = [];
  if (f.condition && f.condition.op !== "none") {
    const opLabels: Record<string, string> = {
      equals: "=",
      not_equals: "≠",
      contains: "contains",
      not_contains: "not contains",
      starts_with: "starts with",
      ends_with: "ends with",
      greater_than: ">",
      greater_or_equal: "≥",
      less_than: "<",
      less_or_equal: "≤",
      between: "between",
      is_empty: "is blank",
      is_not_empty: "is not blank",
    };
    const lbl = opLabels[f.condition.op] ?? f.condition.op;
    if (f.condition.op === "is_empty" || f.condition.op === "is_not_empty") {
      parts.push(lbl);
    } else if (f.condition.op === "between") {
      parts.push(`${lbl} "${f.condition.value1}" & "${f.condition.value2}"`);
    } else {
      parts.push(`${lbl} "${f.condition.value1}"`);
    }
  }
  if (f.valuesFilter) {
    const count = f.valuesFilter.values.length;
    if (f.valuesFilter.mode === "include") {
      parts.push(`${count} value${count === 1 ? "" : "s"} selected`);
    } else {
      parts.push(`excluding ${count} value${count === 1 ? "" : "s"}`);
    }
  }
  return parts;
}

export const FilterBar: React.FC<FilterBarProps> = ({
  filters,
  sort,
  columns,
  onRemoveFilter,
  onClearSort,
  onClearAll,
}) => {
  const activeFilters = filters.filter(
    (f) => (f.condition && f.condition.op !== "none") || f.valuesFilter !== null
  );

  if (activeFilters.length === 0 && !sort) {
    return null;
  }

  return (
    <div className="filter-bar">
      <span
        style={{
          display: "inline-flex",
          alignItems: "center",
          gap: 4,
          fontSize: 11.5,
          fontWeight: 700,
          color: "var(--text-secondary)",
        }}
      >
        <Filter size={12} />
        Active:
      </span>

      {sort && (
        <span className="filter-pill" style={{ background: "#eff6ff", borderColor: "#bfdbfe", color: "#1d4ed8" }}>
          <ArrowUpDown size={11} />
          <span>
            Sort: {columns[sort.colIdx]?.name ?? `Col ${sort.colIdx + 1}`} (
            {sort.direction === "asc" ? "A → Z" : "Z → A"})
          </span>
          <button onClick={onClearSort} title="Clear Sort" style={{ color: "#1d4ed8" }}>
            <X size={12} />
          </button>
        </span>
      )}

      {activeFilters.map((f) => {
        const colName = columns[f.colIdx]?.name ?? `Col ${f.colIdx + 1}`;
        const desc = describeCondition(f).join(" & ");
        return (
          <span key={f.colIdx} className="filter-pill">
            <span>
              {colName}: {desc}
            </span>
            <button onClick={() => onRemoveFilter(f.colIdx)} title="Remove column filter">
              <X size={12} />
            </button>
          </span>
        );
      })}

      <button
        className="btn"
        style={{ height: 22, padding: "0 8px", fontSize: 11.5, marginLeft: "auto" }}
        onClick={onClearAll}
      >
        Clear All Filters
      </button>
    </div>
  );
};
