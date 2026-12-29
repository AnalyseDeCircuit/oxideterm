// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn fixture_db() -> SqliteDatabase {
    let db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql(
        "CREATE TABLE users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            email TEXT NOT NULL UNIQUE,
            status TEXT NOT NULL DEFAULT 'active',
            meta TEXT,
            raw BLOB
        );
        CREATE INDEX idx_users_status ON users(status);
        CREATE VIEW active_users AS SELECT id, email FROM users WHERE status = 'active';
        INSERT INTO users (email, status, meta, raw) VALUES
            ('alice@oxide.dev', 'active', '{\"plan\":\"pro\"}', X'CAFE'),
            ('bob@oxide.dev', 'suspended', NULL, NULL),
            ('chen@oxide.dev', 'active', 'plain text', X'0102');",
    )
    .unwrap();
    db
}

#[test]
fn schema_introspection_and_table_browse_preserve_types_filtering_and_sorting() {
    let db = fixture_db();
    let schema = db.load_schema().unwrap();
    assert_eq!(schema.tables.len(), 1);
    assert_eq!(schema.tables[0].name, "users");
    assert_eq!(schema.tables[0].row_count, Some(3));
    assert_eq!(schema.views.len(), 1);
    assert_eq!(schema.views[0].name, "active_users");
    assert_eq!(schema.indexes.len(), 1);
    assert_eq!(schema.indexes[0].name, "idx_users_status");

    let structure = db.table_structure("users").unwrap();
    assert!(structure.has_rowid);
    assert_eq!(structure.columns.len(), 5);
    assert_eq!(structure.columns[0].primary_key, 1);

    let browse = db
        .browse_table(&SqliteTableBrowseRequest {
            table: "users".into(),
            where_clause: Some("status = 'active'".into()),
            sort_column: Some("email".into()),
            sort_direction: SqliteSortDirection::Desc,
            limit: 10,
            offset: 0,
        })
        .unwrap();
    assert_eq!(browse.total_rows, Some(2));
    assert_eq!(browse.rows.len(), 2);
    assert_eq!(
        browse.rows[0][1],
        SqliteValue::Text("chen@oxide.dev".into())
    );
    assert_eq!(
        browse.rows[1][1],
        SqliteValue::Text("alice@oxide.dev".into())
    );
    assert_eq!(browse.rows[1][3].type_name(), "JSON");
    assert_eq!(browse.rows[1][4], SqliteValue::Blob(vec![0xCA, 0xFE]));
}

#[test]
fn read_only_mode_blocks_writes_and_staged_edits_commit_atomically() {
    let mut db = fixture_db();
    db.reopen_mode(SqliteOpenMode::ReadOnly).unwrap();
    assert!(db.execute_sql("DELETE FROM users WHERE id = 1").is_err());

    let mut batch = PendingEditBatch::default();
    batch.stage_cell_update(1, "status".into(), SqliteValue::Text("vip".into()));
    batch.toggle_delete_row(2);
    assert!(db.commit_edits("users", &batch).is_err());

    // Switch to read-write and commit atomically.
    db.reopen_mode(SqliteOpenMode::ReadWrite).unwrap();
    let sql_preview = batch.preview_sql("users");
    assert!(sql_preview.contains("UPDATE \"users\" SET \"status\" = 'vip' WHERE _rowid_ = 1;"));
    assert!(sql_preview.contains("DELETE FROM \"users\" WHERE _rowid_ = 2;"));
    assert_eq!(db.commit_edits("users", &batch).unwrap(), 2);

    let after = db
        .execute_sql("SELECT id, status FROM users ORDER BY id ASC")
        .unwrap()
        .result_set
        .unwrap();
    assert_eq!(after.rows.len(), 2);
    assert_eq!(after.rows[0][1], SqliteValue::Text("vip".into()));
    assert_eq!(after.rows[1][0], SqliteValue::Integer(3));
}

#[test]
fn explain_plan_and_export_formats_handle_nulls_quotes_and_blobs() {
    let db = fixture_db();
    let plan = db
        .explain_query_plan("SELECT * FROM users WHERE status = 'active'")
        .unwrap();
    assert!(!plan.is_empty());

    let result = db
        .execute_sql("SELECT email, meta, raw FROM users ORDER BY id ASC LIMIT 2")
        .unwrap()
        .result_set
        .unwrap();
    let csv = format_export(&result, "users", ExportFormat::Csv);
    assert!(csv.starts_with("email,meta,raw\n"));
    assert!(csv.contains("\"{\"\"plan\"\":\"\"pro\"\"}\""));
    let json = format_export(&result, "users", ExportFormat::Json);
    assert!(json.contains("\"raw\": \"0xCAFE\""));
    assert!(json.contains("\"meta\": null"));
    let inserts = format_export(&result, "users", ExportFormat::SqlInsert);
    assert!(inserts.contains("INSERT INTO \"users\" (\"email\", \"meta\", \"raw\") VALUES ('alice@oxide.dev', '{\"plan\":\"pro\"}', X'CAFE');"));
    assert!(inserts.contains("VALUES ('bob@oxide.dev', NULL, NULL);"));
}

#[test]
fn sql_completion_ranks_tables_columns_and_dot_qualifiers() {
    let db = fixture_db();
    db.execute_sql("CREATE TABLE orders (order_id INTEGER PRIMARY KEY, total REAL);")
        .unwrap();
    let schema = db.load_schema().unwrap();

    // Bare prefix suggests matching table before keywords/columns and reports exact range.
    let sql = "SELECT * FROM us";
    let res = complete_sql(sql, sql.len(), &schema, false, 10).unwrap();
    assert_eq!((res.replace_start, res.replace_end), (14, 16));
    assert_eq!(res.items[0].label, "users");
    assert_eq!(res.items[0].kind, SqlCompletionKind::Table);

    // Dot-qualified prefix restricts candidates strictly to that table's columns.
    let dot_sql = "SELECT users.st FROM users";
    let dot_cursor = "SELECT users.st".len();
    let dot_res = complete_sql(dot_sql, dot_cursor, &schema, false, 10).unwrap();
    assert_eq!((dot_res.replace_start, dot_res.replace_end), (13, 15));
    assert_eq!(dot_res.items.len(), 1);
    assert_eq!(dot_res.items[0].label, "status");
    assert_eq!(dot_res.items[0].kind, SqlCompletionKind::Column);
}

#[test]
fn library_store_deduplicates_pins_and_trims_recent_entries() {
    assert!(is_sqlite_database_filename("analytics.sqlite3"));
    assert!(is_sqlite_database_filename("APP.DB"));
    assert!(!is_sqlite_database_filename("notes.txt"));

    let mut store = SqliteLibraryStore::in_memory();
    let pinned_path = std::path::PathBuf::from("/tmp/pinned.db");
    store
        .record_open(
            pinned_path.clone(),
            Some("Pinned".into()),
            SqliteOpenMode::ReadOnly,
        )
        .unwrap();
    assert!(store.toggle_pin(&pinned_path, None, true).unwrap());
    assert!(store.is_pinned(&pinned_path));

    for i in 0..(MAX_RECENT_SQLITE_DATABASES + 5) {
        store
            .record_open(
                std::path::PathBuf::from(format!("/tmp/recent-{i}.sqlite")),
                None,
                SqliteOpenMode::ReadWrite,
            )
            .unwrap();
    }
    assert_eq!(store.pinned().len(), 1);
    assert_eq!(store.recent().len(), MAX_RECENT_SQLITE_DATABASES);

    // Re-opening an existing path updates it in place rather than duplicating.
    store
        .record_open(
            pinned_path.clone(),
            Some("Pinned v2".into()),
            SqliteOpenMode::ReadWrite,
        )
        .unwrap();
    assert_eq!(store.pinned().len(), 1);
    assert_eq!(store.pinned()[0].name, "Pinned v2");
    assert!(!store.pinned()[0].default_read_only);

    assert!(store.remove(&pinned_path).unwrap());
    assert!(!store.is_pinned(&pinned_path));
}
