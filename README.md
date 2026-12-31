# GridScale CSV

![Rust](https://img.shields.io/badge/-Rust-000000?style=flat-square&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/-Tauri_v2-24C8DB?style=flat-square&logo=tauri&logoColor=white)
![React](https://img.shields.io/badge/-React-61DAFB?style=flat-square&logo=react&logoColor=black)
![TypeScript](https://img.shields.io/badge/-TypeScript-3178C6?style=flat-square&logo=typescript&logoColor=white)

High-speed, zero-install desktop CSV viewer and editor built with **Rust + Tauri v2 + React/TypeScript** to open and filter **5M–10M+ row** CSV files smoothly in an Excel-style interface.

## Key Features
- **Handles 5M–10M+ Rows**: Memory-mapped I/O (`memmap2`) + SIMD sparse row-offset indexing (`memchr`) keeps RAM usage lean and Jump-to-Row (`Ctrl+G`) sub-5ms.
- **Excel-Style Column Filters & Sorting**:
  - Click any column's `▼` button to sort A–Z / Z–A (numeric-aware), apply condition filters (`Equals`, `Contains`, `Greater Than`, `Between`, `Is Blank`, etc.), or filter via a searchable value checklist (top 500 values + live search for high-cardinality columns).
  - Filter dropdowns always show the column's full value list, even when that column is already filtered — matching Excel's behavior.
- **Multiple Files in Multiple Windows**:
  - Press `Ctrl+N` or use the `+` toolbar button to open another independent window. Each window can have its own file, filters, sort, and edits.
  - The native window title shows the open file name (with a `*` marker for unsaved edits).
- **Read-Only Default + Safe Edit Mode**:
  - Opens in **Read-Only Mode** by default to protect multi-gigabyte files from accidental edits.
  - Toggle **Edit Mode** to edit cells inline (`F2` / double-click / formula bar) with Undo/Redo (`Ctrl+Z` / `Ctrl+Y`) and crash-safe atomic saving (`Save` / `Save As`).
- **Export**: Export any filtered/sorted/edited view to `.csv` or Excel `.xlsx` (when ≤ 1,048,575 data rows).

## Building Standalone Executables

### Linux (CachyOS / Arch)
```bash
npm install
npx tauri build
```
Standalone binary output: `src-tauri/target/release/gridscale-csv` (plus `.deb` / `.rpm` / `.AppImage` bundles in `src-tauri/target/release/bundle/`).

### Windows (`.exe`)
Run via GitHub Actions (`.github/workflows/release.yml`) or on Windows:
```bash
npm install
npx tauri build
```
Or cross-compile from Linux with `cargo-xwin`:
```bash
npm run build
cd src-tauri && cargo xwin build --release --target x86_64-pc-windows-msvc --features custom-protocol
```
> **Note:** When building directly with `cargo` (instead of `npx tauri build`), always pass `--features custom-protocol`. Without it Tauri builds a development binary that tries to load the frontend from `http://localhost:1420`, which fails with "localhost not found".
