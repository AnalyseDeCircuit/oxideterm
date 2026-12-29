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
    assert_eq!(schema.tables[0].row_count, None);
    assert_eq!(page(&db, "users").total_rows, Some(3));
    assert_eq!(schema.views.len(), 1);
    assert_eq!(schema.views[0].name, "active_users");
    assert_eq!(schema.indexes.len(), 1);
    assert_eq!(schema.indexes[0].name, "idx_users_status");

    let structure = db.table_structure("users").unwrap();
    assert_eq!(structure.rowid_alias.as_deref(), Some("_rowid_"));
    assert_eq!(structure.key_columns, ["id"]);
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

    assert!(db.execute_sql("PRAGMA query_only=OFF").is_err());
    let mut batch = PendingEditBatch::default();
    let users = page(&db, "users");
    batch.stage_cell_update(
        users.identities[0].clone().unwrap(),
        "status".into(),
        SqliteValue::Text("vip".into()),
    );
    batch.toggle_delete_row(users.identities[1].clone().unwrap());
    assert!(db.commit_edits("users", &batch).is_err());

    // Switch to read-write and commit atomically.
    db.reopen_mode(SqliteOpenMode::ReadWrite).unwrap();
    let sql_preview = batch.preview_sql("users");
    assert!(sql_preview.contains("UPDATE main.\"users\" SET \"status\" = 'vip' WHERE \"id\" = 1;"));
    assert!(sql_preview.contains("DELETE FROM main.\"users\" WHERE \"id\" = 2;"));
    assert_eq!(db.commit_edits("users", &batch).unwrap(), 2);

    let after = db
        .execute_sql("SELECT id, status FROM users ORDER BY id ASC")
        .unwrap()
        .results
        .pop()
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
        .results
        .pop()
        .unwrap();
    let csv = format_export(&result, "users", ExportFormat::Csv).unwrap();
    assert!(csv.starts_with("email,meta,raw\n"));
    assert!(csv.contains("\"{\"\"plan\"\":\"\"pro\"\"}\""));
    let json = format_export(&result, "users", ExportFormat::Json).unwrap();
    assert!(json.contains("\"raw\": \"0xCAFE\""));
    assert!(json.contains("\"meta\": null"));
    let inserts = format_export(&result, "users", ExportFormat::SqlInsert).unwrap();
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

#[test]
fn validate_sqlite_file_path_checks_magic_header_not_extension() {
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = TempDir(std::env::temp_dir().join(format!(
        "oxideterm-sqlite-test-{}-{unique}",
        std::process::id()
    )));
    std::fs::create_dir_all(&dir.0).unwrap();

    // Directory is rejected in both modes.
    assert_eq!(
        validate_sqlite_file_path(&dir.0, SqliteOpenMode::ReadOnly),
        Err(SqlitePathValidationError::IsDirectory)
    );
    assert_eq!(
        validate_sqlite_file_path(&dir.0, SqliteOpenMode::ReadWrite),
        Err(SqlitePathValidationError::IsDirectory)
    );

    // Non-SQLite text and short (<16B) files are rejected upfront without touching them.
    let text_file = dir.0.join("notes.db");
    std::fs::write(&text_file, b"plain text masquerading as a database").unwrap();
    assert_eq!(
        validate_sqlite_file_path(&text_file, SqliteOpenMode::ReadOnly),
        Err(SqlitePathValidationError::NotSqliteFile)
    );
    assert!(SqliteDatabase::open(&text_file, SqliteOpenMode::ReadWrite).is_err());

    let short_file = dir.0.join("tiny.sqlite");
    std::fs::write(&short_file, b"short").unwrap();
    assert_eq!(
        validate_sqlite_file_path(&short_file, SqliteOpenMode::ReadOnly),
        Err(SqlitePathValidationError::NotSqliteFile)
    );

    // Extensionless real SQLite database (e.g. Chrome `History`) succeeds in both modes.
    let extensionless = dir.0.join("History");
    {
        assert!(SqliteDatabase::open(&extensionless, SqliteOpenMode::ReadWrite).is_err());
        assert!(!extensionless.exists());
        let db = SqliteDatabase::create(&extensionless).unwrap();
        assert!(SqliteDatabase::create(&extensionless).is_err());
        db.execute_sql("CREATE TABLE visits (id INTEGER PRIMARY KEY);")
            .unwrap();
    }
    assert_eq!(
        validate_sqlite_file_path(&extensionless, SqliteOpenMode::ReadOnly),
        Ok(())
    );
    assert_eq!(
        validate_sqlite_file_path(&extensionless, SqliteOpenMode::ReadWrite),
        Ok(())
    );

    // Empty 0-byte file is accepted as a freshly initialized SQLite target.
    let empty_file = dir.0.join("empty.dat");
    std::fs::write(&empty_file, b"").unwrap();
    assert_eq!(
        validate_sqlite_file_path(&empty_file, SqliteOpenMode::ReadOnly),
        Ok(())
    );

    // Non-existent path is rejected for read-only but allowed for read-write creation.
    let missing = dir.0.join("new_database.db");
    assert_eq!(
        validate_sqlite_file_path(&missing, SqliteOpenMode::ReadOnly),
        Err(SqlitePathValidationError::NotFound)
    );
    assert_eq!(
        validate_sqlite_file_path(&missing, SqliteOpenMode::ReadWrite),
        Ok(())
    );
}

fn page(db: &SqliteDatabase, table: &str) -> SqliteResultSet {
    db.browse_table(&SqliteTableBrowseRequest {
        table: table.into(),
        sort_column: None,
        sort_direction: SqliteSortDirection::Asc,
        where_clause: None,
        limit: 10,
        offset: 0,
    })
    .unwrap()
}

#[test]
fn row_identity_handles_shadowing_composite_keys_and_atomic_conflicts() {
    use SqliteValue::{Blob, Integer, Text};
    let mut db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql(
        "CREATE TABLE hidden(_ROWID_,v); INSERT INTO hidden VALUES (77,1),(77,2);
        CREATE TABLE blocked(rowid,oid,_rowid_); INSERT INTO blocked VALUES (1,2,3);
        CREATE TABLE pair(a,b,x,y,payload BLOB,PRIMARY KEY(a,b),CHECK(x=y)) WITHOUT ROWID;
        INSERT INTO pair VALUES (1,'a',0,0,NULL),(1,'b',1,1,NULL);",
    )
    .unwrap();
    let hidden = page(&db, "hidden");
    let mut batch = PendingEditBatch::default();
    batch.toggle_delete_row(hidden.identities[0].clone().unwrap());
    db.commit_edits("hidden", &batch).unwrap();
    assert_eq!(
        page(&db, "hidden").rows[0].as_ref(),
        [Integer(77), Integer(2)]
    );
    assert_eq!(page(&db, "blocked").identities, [None]);
    batch.clear();
    let pair = page(&db, "pair");
    let key = pair.identities[0].clone().unwrap();
    batch.stage_cell_update(key.clone(), "a".into(), Integer(0));
    batch.stage_cell_update(key.clone(), "x".into(), Integer(3));
    batch.stage_cell_update(key.clone(), "y".into(), Integer(3));
    batch.stage_cell_update(key, "payload".into(), Blob(vec![0, 255]));
    assert_eq!(db.commit_edits("pair", &batch).unwrap(), 1);
    let pair = page(&db, "pair");
    assert_eq!(
        pair.rows[0].as_ref(),
        [
            Integer(0),
            Text("a".into()),
            Integer(3),
            Integer(3),
            Blob(vec![0, 255])
        ]
    );
    batch.clear();
    batch.toggle_delete_row(pair.identities[0].clone().unwrap());
    batch.toggle_delete_row(pair.identities[1].clone().unwrap());
    db.execute_sql("UPDATE pair SET payload=X'EE' WHERE b='b'")
        .unwrap();
    assert!(db.commit_edits("pair", &batch).is_err());
    let after = page(&db, "pair");
    assert_eq!(after.rows.len(), 2);
    assert_eq!(after.rows[1][4], Blob(vec![238]));
}

#[test]
fn scripts_keep_trigger_boundaries_result_sets_and_transaction_state() {
    let mut db = fixture_db();
    let script = "CREATE TRIGGER tr AFTER INSERT ON users BEGIN UPDATE users SET meta='t;' WHERE id=NEW.id; UPDATE users SET status='ok' WHERE id=NEW.id; END; SELECT ';'; SELECT 2;";
    let trigger = current_statement(script, script.find("status").unwrap());
    assert!(trigger.ends_with("END;"));
    let result = db.execute_sql(script).unwrap();
    assert_eq!(result.statements_executed, 3);
    let first = result.results[0].rerun_sql.as_deref().unwrap();
    assert_eq!(first.trim(), "SELECT ';';");
    assert_eq!(
        db.rerun_cell(first, 0, 0).unwrap(),
        SqliteValue::Text(";".into())
    );
    assert!(
        db.rerun_cell("DELETE FROM users RETURNING id", 0, 0)
            .is_err()
    );
    assert_eq!(result.results[0].rows[0][0], SqliteValue::Text(";".into()));
    assert_eq!(result.results[1].rows[0][0], SqliteValue::Integer(2));
    assert!(db.execute_script("VACUUM", true).is_err());
    let err = db
        .execute_sql("BEGIN; DELETE FROM users; SELECT * FROM missing")
        .unwrap_err();
    assert_eq!(err.to_string(), "#3");
    assert!(db.in_transaction());
    assert_eq!(page(&db, "users").total_rows, Some(0));
    assert!(db.reopen_mode(SqliteOpenMode::ReadOnly).is_err());
    db.execute_sql("ROLLBACK").unwrap();
    assert_eq!(page(&db, "users").total_rows, Some(3));
}

#[test]
fn deferred_values_and_streaming_exports_preserve_full_rows_and_duplicate_columns() {
    let mut db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql(
        "CREATE TABLE t(a DEFAULT 42, b DEFAULT 'x', c BLOB DEFAULT (zeroblob(300000)))",
    )
    .unwrap();
    let mut batch = PendingEditBatch::default();
    let version = db.table_structure("t").unwrap().schema_version;
    batch.stage_insert(vec![], vec![], version);
    batch.stage_insert(
        vec!["a".into(), "b".into()],
        vec![SqliteValue::Null, SqliteValue::Text(String::new())],
        version,
    );
    db.commit_edits("t", &batch).unwrap();
    let rows = page(&db, "t");
    assert_eq!(rows.rows[0][0], SqliteValue::Integer(42));
    assert_eq!(rows.rows[1][0], SqliteValue::Null);
    assert_eq!(rows.rows[1][1], SqliteValue::Text(String::new()));
    assert_eq!(
        rows.rows[0][2],
        SqliteValue::Deferred {
            bytes: 300000,
            blob: true
        }
    );
    assert_eq!(
        db.read_cell(rows.identities[0].as_ref().unwrap(), 2)
            .unwrap(),
        SqliteValue::Blob(vec![0; 300000])
    );
    let sql = "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<5001) SELECT i AS a,i+1 AS a,i+2 AS a_2 FROM n";
    let result = db.execute_sql(sql).unwrap().results.pop().unwrap();
    assert!(result.truncated);
    assert_eq!(result.rows.len(), 5000);
    let path = std::env::temp_dir().join(format!(
        "oxideterm-result-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    db.export(
        &path,
        ExportSource::Query(sql.into()),
        "q",
        ExportFormat::Json,
    )
    .unwrap();
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(values.len(), 5001);
    assert_eq!(
        values[5000],
        serde_json::json!({"a":5001,"a_2":5002,"a_2_2":5003})
    );
}

#[test]
fn worker_interrupt_preserves_connection_and_snapshot_read_only_mode() {
    use futures::executor::block_on;
    let path = std::env::temp_dir().join(format!(
        "oxideterm-worker-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&path).unwrap();
    let file = path.join("copy.db");
    drop(SqliteDatabase::create(&file).unwrap());
    let opened = block_on(DatabaseWorker::open(
        file,
        SqliteOpenMode::ReadOnly,
        Some(SnapshotDir::new(path)),
    ))
    .unwrap();
    let worker = opened.worker;
    let (ready, wait) = std::sync::mpsc::channel();
    let task=worker.submit(move|db|{
        ready.send(()).unwrap();
        db.execute_sql("WITH RECURSIVE cnt(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM cnt WHERE i<10000000) SELECT sum(i) FROM cnt")
    });
    wait.recv().unwrap();
    worker.interrupt();
    let (result, transaction, mode) = block_on(task).unwrap();
    assert!(
        result
            .unwrap_err()
            .root_cause()
            .to_string()
            .contains("interrupt")
    );
    assert!(!transaction);
    assert_eq!(mode, SqliteOpenMode::ReadOnly);
    let (result, _, mode) =
        block_on(worker.submit(|db| db.reopen_mode(SqliteOpenMode::ReadWrite))).unwrap();
    assert!(result.is_err());
    assert_eq!(mode, SqliteOpenMode::ReadOnly);
    let (result, _, _) = block_on(worker.submit(|db| db.execute_sql("SELECT 42"))).unwrap();
    assert_eq!(
        result.unwrap().results[0].rows[0][0],
        SqliteValue::Integer(42)
    );
}
