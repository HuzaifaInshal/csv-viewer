import React from "react";
import { FolderOpen, FileSpreadsheet } from "lucide-react";

interface WelcomeScreenProps {
  onOpenFile: () => void;
  isDragOver: boolean;
}

export const WelcomeScreen: React.FC<WelcomeScreenProps> = ({
  onOpenFile,
  isDragOver,
}) => {
  return (
    <div className="welcome-screen">
      <div className="welcome-card">
        <div
          style={{
            display: "inline-flex",
            padding: 14,
            borderRadius: 14,
            background: "var(--accent-soft)",
            color: "var(--accent)",
            marginBottom: 14,
          }}
        >
          <FileSpreadsheet size={34} />
        </div>
        <h1 style={{ margin: "0 0 8px 0", fontSize: 22, fontWeight: 700 }}>
          GridScale CSV Viewer & Editor
        </h1>
        <p style={{ margin: 0, color: "var(--text-secondary)", fontSize: 14 }}>
          Open massive 5M–10M+ row CSV files smoothly in an Excel-style interface — without Excel’s 1 million row limit.
        </p>

        <div className={`welcome-dropzone ${isDragOver ? "drag-over" : ""}`}>
          <p style={{ margin: "0 0 14px 0", fontWeight: 600, color: "var(--text-primary)" }}>
            Drag & drop a CSV file anywhere here
          </p>
          <button
            className="btn btn-primary"
            style={{ height: 38, padding: "0 20px", fontSize: 13.5 }}
            onClick={onOpenFile}
          >
            <FolderOpen size={16} />
            <span>Browse CSV File...</span>
          </button>
        </div>

        <div className="feature-grid">
          <div className="feature-item">
            <h4>Excel-Style Filters</h4>
            <p>Filter by values, search checkboxes, conditions, or sort A–Z across millions of rows.</p>
          </div>
          <div className="feature-item">
            <h4>Instant Row Jump</h4>
            <p>Jump straight to row 8,500,000 in milliseconds using sparse byte-offset indexing.</p>
          </div>
          <div className="feature-item">
            <h4>Safe Read-Only Default</h4>
            <p>Starts locked in Read-Only mode. Switch to Edit Mode anytime with crash-safe saving.</p>
          </div>
        </div>
      </div>
    </div>
  );
};
