use gridscale_csv_lib::csv_engine::types::{
    ColumnFilter, ConditionFilter, ConditionOp, SortDirection, SortSpec, ValuesFilter,
    ValuesFilterMode,
};
use gridscale_csv_lib::csv_engine::AppEngine;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::time::Instant;

fn temp_file_path(name: &str) -> PathBuf {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("gridscale_test_{name}_{ts}.csv"))
}

#[test]
fn test_quoted_newlines_trailing_delimiters_and_edits() {
    let path = temp_file_path("quoted");
    let content = "\u{FEFF}id,name,notes,amount\r\n\
        1,\"Alice, Smith\",\"Line 1\r\nLine 2 \"\"quoted\"\"\",100.5\r\n\
        2,Bob,Widget 12\" pipe,\r\n\
        3,\"Charlie\",,\n\
        4,Diana,Final row,42.25";
    fs::write(&path, content.as_bytes()).unwrap();

    let engine = AppEngine::new();
    let info = engine
        .open_file(path.to_str().unwrap(), None, true, |_, _| {})
        .expect("open_file failed");

    assert_eq!(info.total_rows, 4);
    assert_eq!(info.encoding, "UTF-8 BOM");
    assert_eq!(info.columns.len(), 4);
    assert_eq!(info.columns[0].name, "id");

    let slice = engine.get_rows(0, 10).unwrap();
    assert_eq!(slice.rows.len(), 4);
    assert_eq!(slice.rows[0].cells, vec!["1", "Alice, Smith", "Line 1\r\nLine 2 \"quoted\"", "100.5"]);
    assert_eq!(slice.rows[1].cells, vec!["2", "Bob", "Widget 12\" pipe", ""]);
    assert_eq!(slice.rows[2].cells, vec!["3", "Charlie", "", ""]);
    assert_eq!(slice.rows[3].cells, vec!["4", "Diana", "Final row", "42.25"]);

    // Edit cell (row 1, col 3) and test undo/redo + save
    let edit_res = engine.edit_cell(1, 3, "999.99".to_string()).unwrap();
    assert_eq!(edit_res.edit_state.unsaved_count, 1);
    assert!(edit_res.is_modified);

    let after_edit = engine.get_rows(1, 1).unwrap();
    assert_eq!(after_edit.rows[0].cells[3], "999.99");
    assert_eq!(after_edit.rows[0].edited_cols, vec![3]);

    let undo_res = engine.undo().unwrap().unwrap();
    assert!(!undo_res.is_modified);
    assert_eq!(undo_res.edit_state.unsaved_count, 0);

    let redo_res = engine.redo().unwrap().unwrap();
    assert!(redo_res.is_modified);
    assert_eq!(redo_res.value, "999.99");

    // Save in-place
    let saved_info = engine.save_file(None, |_| {}).unwrap();
    assert_eq!(saved_info.total_rows, 4);
    let after_save = engine.get_rows(1, 1).unwrap();
    assert_eq!(after_save.rows[0].cells[3], "999.99");
    assert!(after_save.rows[0].edited_cols.is_empty());

    let _ = fs::remove_file(&path);
}

#[test]
fn test_filters_sort_distinct_jump_and_export() {
    let path = temp_file_path("query");
    let mut csv = String::from("id,region,status,revenue\n");
    for i in 1..=250 {
        let region = match i % 3 {
            0 => "North",
            1 => "South",
            _ => "West",
        };
        let status = if i % 5 == 0 { "Closed" } else { "Open" };
        csv.push_str(&format!("{i},{region},{status},{}\n", i * 10));
    }
    fs::write(&path, csv.as_bytes()).unwrap();

    let engine = AppEngine::new();
    let info = engine
        .open_file(path.to_str().unwrap(), None, true, |_, _| {})
        .unwrap();
    assert_eq!(info.total_rows, 250);

    // Distinct values on region
    let distinct = engine.get_distinct_values(1, "", 500).unwrap();
    assert_eq!(distinct.items.len(), 3);

    // Filter: region != West (Exclude mode), revenue >= 2000, sorted by revenue Desc
    let mut excluded = HashSet::new();
    excluded.insert("West".to_string());

    let filters = vec![
        ColumnFilter {
            col_idx: 1,
            condition: None,
            values_filter: Some(ValuesFilter {
                mode: ValuesFilterMode::Exclude,
                values: excluded,
            }),
        },
        ColumnFilter {
            col_idx: 3,
            condition: Some(ConditionFilter {
                op: ConditionOp::GreaterOrEqual,
                value1: "2000".to_string(),
                value2: String::new(),
                case_sensitive: false,
            }),
            values_filter: None,
        },
    ];
    let sort = Some(SortSpec {
        col_idx: 3,
        direction: SortDirection::Desc,
    });

    let q_res = engine.apply_query(filters, sort, |_| {}).unwrap();
    assert!(q_res.is_filtered);
    assert!(q_res.visible_rows > 0 && q_res.visible_rows < 250);

    // Excel behavior: reopening the Region filter must still list all of its
    // values (ignoring Region's own filter) while honoring other filters.
    let region_distinct = engine.get_distinct_values(1, "", 500).unwrap();
    let region_values: HashSet<String> = region_distinct
        .items
        .into_iter()
        .map(|item| item.value)
        .collect();
    assert_eq!(
        region_values,
        HashSet::from([
            "North".to_string(),
            "South".to_string(),
            "West".to_string()
        ])
    );

    let top = engine.get_rows(0, 5).unwrap();
    // Row 250 -> 250 % 3 == 1 (South), revenue 2500 -> should be first!
    assert_eq!(top.rows[0].cells[0], "250");
    assert_eq!(top.rows[0].cells[3], "2500");

    // Jump to original row 250 (1-based)
    let jump = engine.jump_to_row(250, true).unwrap();
    assert!(jump.found);
    assert_eq!(jump.view_row, 0);

    // Export filtered view to XLSX & CSV
    let xlsx_path = temp_file_path("out_xlsx").with_extension("xlsx");
    let exp_xlsx = engine
        .export_view(xlsx_path.to_str().unwrap(), "xlsx", |_| {})
        .unwrap();
    assert_eq!(exp_xlsx.rows_exported, q_res.visible_rows);
    assert!(fs::metadata(&xlsx_path).unwrap().len() > 1000);

    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&xlsx_path);
}

#[test]
fn test_five_million_rows_performance_and_accuracy() {
    let path = temp_file_path("5m_rows");
    {
        let file = File::create(&path).unwrap();
        let mut w = BufWriter::with_capacity(1024 * 1024, file);
        w.write_all(b"row_id,category,score,tag\n").unwrap();
        for i in 1..=5_000_000u64 {
            let cat = match i % 4 {
                0 => "Alpha",
                1 => "Beta",
                2 => "Gamma",
                _ => "Delta",
            };
            writeln!(w, "{i},{cat},{},tag_{}", (i * 7) % 10000, i % 50).unwrap();
        }
        w.flush().unwrap();
    }

    let engine = AppEngine::new();
    let t_open = Instant::now();
    let info = engine
        .open_file(path.to_str().unwrap(), None, true, |_, _| {})
        .unwrap();
    let open_ms = t_open.elapsed().as_millis();
    assert_eq!(info.total_rows, 5_000_000);

    // Jump near end
    let t_jump = Instant::now();
    let jump = engine.jump_to_row(4_999_995, false).unwrap();
    assert!(jump.found);
    let slice = engine.get_rows(jump.view_row, 5).unwrap();
    let jump_ms = t_jump.elapsed().as_millis();
    assert_eq!(slice.rows[0].cells[0], "4999995");
    assert_eq!(slice.rows[4].cells[0], "4999999");

    // Distinct values on category across 5M rows
    let distinct = engine.get_distinct_values(1, "", 500).unwrap();
    assert_eq!(distinct.items.len(), 4);

    // Parallel filter across 5M rows
    let filters = vec![ColumnFilter {
        col_idx: 1,
        condition: Some(ConditionFilter {
            op: ConditionOp::Equals,
            value1: "Alpha".to_string(),
            value2: String::new(),
            case_sensitive: true,
        }),
        values_filter: None,
    }];
    let q_res = engine.apply_query(filters, None, |_| {}).unwrap();
    assert_eq!(q_res.visible_rows, 1_250_000);

    eprintln!(
        "5M-row benchmark -> open: {open_ms}ms, jump+read: {jump_ms}ms, distinct: {}ms, filter(5M->1.25M): {}ms",
        distinct.elapsed_ms, q_res.elapsed_ms
    );

    let _ = fs::remove_file(&path);
}
