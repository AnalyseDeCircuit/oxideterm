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
    assert_eq!(
        db.read_columns(rows.identities[0].as_ref().unwrap(), &[1, 0])
            .unwrap(),
        [SqliteValue::Text("x".into()), SqliteValue::Integer(42)]
    );
    // An unselected invalid TEXT value must not be materialized by a cell read.
    db.execute_sql("CREATE TABLE projected(ok, bad); INSERT INTO projected VALUES(7,CAST(zeroblob(300000)||x'FF' AS TEXT))").unwrap();
    let projected = page(&db, "projected");
    let id = projected.identities[0].as_ref().unwrap();
    assert_eq!(db.read_cell(id, 0).unwrap(), SqliteValue::Integer(7));
    assert!(db.read_cell(id, 1).is_err());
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
    // Queue contention is deterministic while the first inspector read runs.
    let (entered, started) = std::sync::mpsc::channel();
    let (resume, paused) = std::sync::mpsc::channel();
    let first = worker.grid_read(GridRead::Inspector, move |_| {
        entered.send(()).unwrap();
        paused.recv().unwrap();
        Ok(1)
    });
    started.recv().unwrap();
    let stale = worker.grid_read(GridRead::Inspector, |_| Ok(2));
    let latest = worker.grid_read(GridRead::Inspector, |_| Ok(3));
    let copy = worker.grid_read(GridRead::Clipboard, |_| Ok(4));
    let foreground = worker.submit(|db| db.execute_sql("SELECT 5"));
    resume.send(()).unwrap();
    assert_eq!(block_on(first).unwrap(), 1);
    assert!(block_on(stale).is_err());
    assert_eq!(block_on(latest).unwrap(), 3);
    assert_eq!(block_on(copy).unwrap(), 4);
    assert_eq!(
        block_on(foreground).unwrap().0.unwrap().results[0].rows[0][0],
        SqliteValue::Integer(5)
    );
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

#[test]
fn designer_preserves_composite_keys_and_referential_actions() {
    let mut db = fixture_db();
    db.execute_sql("PRAGMA foreign_keys=ON").unwrap();
    let spec = CreateTableSpec {
        name: "group\"members".into(),
        columns: ["user", "group"]
            .map(|name| ColumnDefSpec {
                name: name.into(),
                data_type: "INTEGER".into(),
                primary_key: true,
                ..Default::default()
            })
            .into(),
        foreign_keys: vec![ForeignKeySpec {
            columns: vec!["user".into()],
            ref_table: "users".into(),
            ref_columns: vec!["id".into()],
            on_delete: Some("cascade".into()),
            ..Default::default()
        }],
        without_rowid: true,
        ..Default::default()
    };
    let sql = [
        build_create_table_sql(&spec).unwrap(),
        build_rename_table_sql(&spec.name, "members").unwrap(),
        build_add_column_sql(
            "members",
            &ColumnDefSpec {
                name: "status".into(),
                data_type: "TEXT".into(),
                default_value: Some("'a;b'".into()),
                ..Default::default()
            },
        )
        .unwrap(),
        build_rename_column_sql("members", "status", "tag").unwrap(),
        build_create_view_sql(&CreateViewSpec {
            name: "tags".into(),
            select_sql: "SELECT tag FROM members".into(),
            replace: true,
        })
        .unwrap(),
    ]
    .join("\n");
    db.execute_ddl_script(&sql).unwrap();
    let table = db.table_structure("members").unwrap();
    assert_eq!(table.key_columns, ["user", "group"]);
    assert_eq!(table.rowid_alias, None);
    db.execute_sql("INSERT INTO members(user,\"group\") VALUES (1,2),(1,3)")
        .unwrap();
    assert_eq!(
        page(&db, "tags").rows[0][0],
        SqliteValue::Text("a;b".into())
    );
    db.execute_sql("DELETE FROM users WHERE id=1").unwrap();
    assert_eq!(page(&db, "members").total_rows, Some(0));
    assert!(build_rename_column_sql("members", "tag", " ").is_err());
    assert!(
        build_create_view_sql(&CreateViewSpec {
            name: "tags".into(),
            select_sql: "SELECT 1; DROP TABLE members".into(),
            replace: true,
        })
        .is_err()
    );
}

#[test]
fn rebuild_maps_quoted_columns_and_rolls_back_failed_constraints() {
    let mut db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql(
        "PRAGMA foreign_keys=ON;
        CREATE TABLE t(id INTEGER PRIMARY KEY, label TEXT, obsolete INT);
        CREATE UNIQUE INDEX labels ON t(label COLLATE NOCASE DESC) WHERE label <> 'label';
        CREATE INDEX unused ON t(obsolete);
        CREATE VIEW ids AS SELECT id FROM t;
        INSERT INTO t VALUES(3,'abc',9);",
    )
    .unwrap();
    let original = db.table_structure("t").unwrap();
    let mut target = CreateTableSpec {
        name: "t".into(),
        columns: vec![
            ColumnDefSpec {
                name: "id".into(),
                data_type: "INTEGER".into(),
                primary_key: true,
                ..Default::default()
            },
            ColumnDefSpec {
                name: "a\"b".into(),
                data_type: "TEXT".into(),
                ..Default::default()
            },
            ColumnDefSpec {
                name: "added".into(),
                default_value: Some("'ok'".into()),
                ..Default::default()
            },
        ],
        table_checks: vec!["id > 5".into()],
        ..Default::default()
    };
    let renames = [("label".to_owned(), "a\"b".to_owned())];
    let invalid = build_alter_table_rebuild_sql(&original, &target, &renames).unwrap();
    assert!(db.execute_ddl_script(&invalid).is_err());
    assert!(!db.in_transaction());
    assert!(db.pragma_info().unwrap().foreign_keys);
    assert_eq!(page(&db, "t").rows[0][2], SqliteValue::Integer(9));
    target.table_checks.clear();
    let script = build_alter_table_rebuild_sql(&original, &target, &renames).unwrap();
    db.execute_ddl_script(&script).unwrap();
    let rebuilt = page(&db, "t");
    assert_eq!(rebuilt.columns, ["id", "a\"b", "added"]);
    assert_eq!(
        rebuilt.rows[0].as_ref(),
        [
            SqliteValue::Integer(3),
            SqliteValue::Text("abc".into()),
            SqliteValue::Text("ok".into())
        ]
    );
    assert_eq!(page(&db, "ids").rows[0][0], SqliteValue::Integer(3));
    let table = db.table_structure("t").unwrap();
    assert_eq!(table.indexes.len(), 1);
    assert_eq!(table.indexes[0].columns, ["a\"b"]);
    assert!(table.indexes[0].partial);
    assert!(db.execute_sql("INSERT INTO t VALUES(4,'ABC','z')").is_err());
    db.execute_sql("INSERT INTO t VALUES(4,'label','z'),(5,'label','y')")
        .unwrap();
    db.execute_sql("CREATE TRIGGER keep_label AFTER INSERT ON t BEGIN UPDATE t SET added='trigger' WHERE id=new.id; END;").unwrap();
    let blocked = build_alter_table_rebuild_sql(&table, &target, &[]).unwrap();
    assert!(db.execute_ddl_script(&blocked).is_err());
    db.execute_sql("INSERT INTO t VALUES(6,'new','z')").unwrap();
    assert_eq!(
        page(&db, "t").rows[3][2],
        SqliteValue::Text("trigger".into())
    );
    db.execute_sql("BEGIN").unwrap();
    assert_eq!(
        db.execute_ddl_script("DROP TABLE t")
            .unwrap_err()
            .to_string(),
        "sqlite.work.finish_tx"
    );
    db.execute_sql("ROLLBACK").unwrap();
    db.reopen_mode(SqliteOpenMode::ReadOnly).unwrap();
    assert_eq!(
        db.execute_ddl_script("DROP TABLE t")
            .unwrap_err()
            .to_string(),
        "sqlite.work.readonly"
    );
}

#[test]
fn undo_restores_inserts_and_updates_and_discards_abandoned_redo() {
    let db = fixture_db();
    let key = page(&db, "users").identities[0].clone().unwrap();
    let mut batch = PendingEditBatch::default();
    for n in 0..101 {
        batch.stage_cell_update(key.clone(), "status".into(), SqliteValue::Integer(n));
    }
    for _ in 0..100 {
        assert!(batch.undo());
    }
    assert!(!batch.can_undo());
    assert_eq!(
        batch.update_for(&key, "status"),
        Some(&SqliteValue::Integer(0))
    );
    assert!(batch.redo());
    assert_eq!(
        batch.update_for(&key, "status"),
        Some(&SqliteValue::Integer(1))
    );
    let before_delete = batch.grid_lookup();
    batch.toggle_delete_row(key.clone());
    batch.stage_cell_update(key.clone(), "status".into(), SqliteValue::Integer(99));
    let deleted = batch.grid_lookup();
    assert!(deleted.changed(&before_delete, &key));
    assert_eq!(
        batch.update_for(&key, "status"),
        Some(&SqliteValue::Integer(1))
    );
    assert!(!batch.can_redo());
    batch.stage_insert(
        vec!["email".into()],
        vec![SqliteValue::Text("d".into())],
        key.table.schema_version,
    );
    assert!(batch.undo());
    assert_eq!(batch.change_count(), 1);
    assert!(batch.deleted(&key));
    assert!(batch.undo());
    assert!(batch.preview_sql("users").contains("SET \"status\" = 1"));
    assert!(batch.redo() && batch.redo());
    assert!(batch.preview_sql("users").contains("VALUES ('d')"));
    assert!(batch.undo());
    batch.clear();
    assert!(!batch.undo() && !batch.redo() && batch.is_empty());
}

#[test]
fn sql_tools_distinguish_trigger_and_subquery_boundaries_from_quoted_text() {
    let sql = "CREATE TEMP TRIGGER tr AFTER INSERT ON t BEGIN
        UPDATE t SET x=CASE WHEN x=1 THEN 'it''s;ok' END;
        DELETE FROM t WHERE x IS NULL; END;
        /* DELETE; */ UPDATE t SET x=(SELECT x FROM t WHERE id=1);
        DELETE FROM [where;] -- WHERE id=1
        ; ALTER TABLE t DROP COLUMN x; DROP VIEW v; TRUNCATE t;
        SELECT 'DELETE', \"DROP;\", `a;b`; -- ignore";
    assert_eq!(split_sql_statements(sql).len(), 7);
    let findings = classify_sql_risk(sql);
    assert_eq!(
        findings.iter().map(|f| f.reason_key).collect::<Vec<_>>(),
        [
            "sqlite.risk.update_no_where",
            "sqlite.risk.delete_no_where",
            "sqlite.risk.alter_drop",
            "sqlite.risk.drop",
            "sqlite.risk.truncate"
        ]
    );
    assert_eq!(findings[2].level, SqlRiskLevel::Caution);
    let query = "select 'from :n', :n, $1, ?, {{who}}, ?, :n /* ? */ from [select] left join b on 1 where id=2";
    let names = extract_sql_params(query)
        .into_iter()
        .map(|p| p.name)
        .collect::<Vec<_>>();
    assert_eq!(names, ["n", "1", "?1", "who", "?2"]);
    let formatted = format_sql(query);
    assert!(formatted.contains("/* ? */\nFROM [select]\nLEFT JOIN b"));
    let values = [
        ("n".into(), SqliteValue::Integer(7)),
        ("1".into(), SqliteValue::Null),
        ("?1".into(), SqliteValue::Blob(vec![255])),
        ("who".into(), SqliteValue::Text("O'Brien".into())),
        ("?2".into(), SqliteValue::Real(1.25)),
    ]
    .into();
    let filled = substitute_sql_params(&formatted, &values).unwrap();
    assert!(filled.starts_with("SELECT 'from :n', 7, NULL, X'FF', 'O''Brien', 1.25, 7 /* ? */"));
    assert!(substitute_sql_params("SELECT :unknown", &values).is_err());
}

#[test]
fn filter_values_stay_literal_and_ai_schema_excludes_records() {
    let db = fixture_db();
    let filter = build_where_clause(
        &[
            WhereFilterRule {
                column: "email".into(),
                op: FilterOp::Eq,
                value: "' OR 1 --".into(),
            },
            WhereFilterRule {
                column: "status".into(),
                op: FilterOp::In,
                value: "suspended, archived".into(),
            },
        ],
        FilterCombinator::Or,
    );
    let result = db
        .execute_sql(&format!("SELECT id FROM users WHERE {filter}"))
        .unwrap();
    assert_eq!(result.results[0].rows.len(), 1);
    assert_eq!(result.results[0].rows[0][0], SqliteValue::Integer(2));
}

fn workbench_dir() -> SnapshotDir {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("oxide-workbench-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    SnapshotDir::new(path)
}

#[test]
fn snippet_updates_replace_by_id_and_failed_writes_preserve_memory() {
    let dir = workbench_dir();
    let path = dir.path().join("snippets.json");
    let mut store = SqlSnippetStore::load(path.clone()).unwrap();
    let mut snippet = SqlSnippet {
        id: "a".into(),
        title: "query".into(),
        sql: "select 1".into(),
        folder: Some("team".into()),
        updated_at: 2,
    };
    store.upsert(snippet.clone()).unwrap();
    snippet.sql = "select 2".into();
    store.upsert(snippet.clone()).unwrap();
    let mut reopened = SqlSnippetStore::load(path.clone()).unwrap();
    assert_eq!(reopened.entries(), [snippet.clone()]);
    assert!(reopened.delete("a").unwrap());
    assert!(
        SqlSnippetStore::load(path.clone())
            .unwrap()
            .entries()
            .is_empty()
    );
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(store.delete("a").is_err());
    assert_eq!(store.entries(), [snippet]);
}

#[test]
fn mapped_import_and_restore_report_committed_progress_and_reject_partial_writes() {
    let dir = workbench_dir();
    let csv = dir.path().join("rows.CSV");
    std::fs::write(
        &csv,
        "\u{feff}id,notes\r\n01,\"a,\"\"b\"\"\r\nc\"\r\n02,\r\n",
    )
    .unwrap();
    let preview = preview_import_file(&csv).unwrap();
    assert_eq!(preview.headers, ["id", "notes"]);
    assert_eq!(preview.sample_rows[0], ["01", "a,\"b\"\r\nc"]);
    assert_eq!(preview.sample_rows[1], ["02", ""]);
    let mut db = SqliteDatabase::open_in_memory().unwrap();
    let mut options = ImportOptions {
        table: "order".into(),
        create_table: true,
        batch_size: 1,
        mappings: vec![
            ImportColumnMapping {
                source_index: 1,
                target_column: "text".into(),
            },
            ImportColumnMapping {
                source_index: 0,
                target_column: "key".into(),
            },
        ],
    };
    let mut progress = Vec::new();
    let summary = db
        .import_file(&csv, &options, |p| progress.push((p.processed, p.total)))
        .unwrap();
    assert_eq!(summary.inserted, 2);
    assert_eq!(progress, [(1, 2), (2, 2)]);
    assert_eq!(
        page(&db, "order").rows[1][1],
        SqliteValue::Text("02".into())
    );
    let json = dir.path().join("values.json");
    std::fs::write(&json, r#"[{"a":1},{"b":"text","a":2}]"#).unwrap();
    let preview = preview_import_file(&json).unwrap();
    assert_eq!(preview.headers, ["a", "b"]);
    assert_eq!(preview.sample_rows[0], ["1", ""]);
    std::fs::write(&json, r#"[[3,null],[4,"x"]]"#).unwrap();
    options.create_table = false;
    assert!(
        db.import_previewed_file(&json, &preview, &options, |_| {})
            .is_err()
    );
    assert_eq!(page(&db, "order").rows.len(), 2);
    db.import_file(&json, &options, |_| {}).unwrap();
    assert_eq!(
        page(&db, "order").rows[2].as_ref(),
        [SqliteValue::Null, SqliteValue::Integer(3)]
    );
    let dump = dir.path().join("dump.sql");
    std::fs::write(&dump, "BEGIN; CREATE TABLE log(n); CREATE TRIGGER watch AFTER INSERT ON log BEGIN UPDATE log SET n=n+1; END; INSERT INTO log VALUES(6); COMMIT;").unwrap();
    progress.clear();
    assert_eq!(
        db.restore_sql_file(&dump, |n, total| progress.push((n, total)))
            .unwrap(),
        5
    );
    assert_eq!(progress.last(), Some(&(5, 5)));
    assert_eq!(page(&db, "log").rows[0][0], SqliteValue::Integer(7));
    std::fs::write(&dump, "DELETE FROM log; INSERT INTO missing VALUES(0);").unwrap();
    assert!(db.restore_sql_file(&dump, |_, _| {}).is_err());
    assert_eq!(page(&db, "log").rows[0][0], SqliteValue::Integer(7));
    std::fs::write(&csv, "x\n\"unclosed").unwrap();
    assert!(preview_import_file(&csv).is_err());
}

#[test]
fn xlsx_keeps_numeric_and_text_cells_and_handles_sparse_shared_strings() {
    use std::io::{Read, Write};
    let dir = workbench_dir();
    let path = dir.path().join("sheet.xlsx");
    let db = fixture_db();
    let sql = "SELECT 7 AS id, 1.5 AS score, '=A1 & <x>|' || char(10) || 'ok' AS note";
    let result = db.execute_sql(sql).unwrap().results.pop().unwrap();
    let md = format_export(&result, "t", ExportFormat::Markdown).unwrap();
    assert_eq!(
        md,
        "| id | score | note |\n| --- | --- | --- |\n| 7 | 1.5 | =A1 &amp; &lt;x&gt;\\|<br>ok |\n"
    );
    db.export_to_path(
        &path,
        ExportSource::Query(sql.into()),
        "t",
        ExportFormat::Xlsx,
    )
    .unwrap();
    {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut xml = String::new();
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("<c><v>7</v></c><c><v>1.5</v></c>"));
        assert!(xml.contains("=A1 &amp; &lt;x&gt;|"));
    }
    assert_eq!(
        preview_import_file(&path).unwrap().sample_rows[0],
        ["7", "1.5", "=A1 & <x>|\nok"]
    );
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("xl/sharedStrings.xml", opts).unwrap();
    zip.write_all(
        br#"<sst><si><t>name</t></si><si><r><t>A&amp;</t></r><r><t>B</t></r></si></sst>"#,
    )
    .unwrap();
    zip.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
    zip.write_all(br#"<worksheet><sheetData>
        <row><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>mid</t></is></c><c r="C1" t="str"><v>id</v></c></row>
        <row><c r="A2" t="s"><v>1</v></c><c r="C2"><v>5</v></c></row>
        </sheetData></worksheet>"#).unwrap();
    drop(zip.finish().unwrap());
    let preview = preview_import_file(&path).unwrap();
    assert_eq!(preview.headers, ["name", "mid", "id"]);
    assert_eq!(preview.sample_rows[0], ["A&B", "", "5"]);
}

#[test]
fn er_layout_resolves_implicit_keys_and_escapes_moved_cards() {
    let db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql(
        r#"CREATE TABLE "a&b"(id INTEGER PRIMARY KEY, x, y, z);
        CREATE TABLE child("p<id" INTEGER REFERENCES "a&b" ON DELETE CASCADE);
        CREATE TABLE third(x);"#,
    )
    .unwrap();
    let mut graph = db.build_er_graph().unwrap();
    assert_eq!((graph.nodes[0].width, graph.nodes[0].height), (230., 124.));
    for (i, a) in graph.nodes.iter().enumerate() {
        for b in &graph.nodes[i + 1..] {
            assert!(
                a.x + a.width <= b.x
                    || b.x + b.width <= a.x
                    || a.y + a.height <= b.y
                    || b.y + b.height <= a.y
            );
        }
    }
    let edge = &graph.edges[0];
    assert_eq!(
        (
            edge.from_column.as_str(),
            edge.to_column.as_str(),
            edge.on_delete.as_str()
        ),
        ("p<id", "id", "CASCADE")
    );
    graph.nodes[0].x = -80.;
    let svg = export_er_svg(&graph);
    for part in [
        "a&amp;b",
        "p&lt;id",
        "translate(-80 ",
        ">PK<",
        ">FK<",
        "marker-end=\"url(#arrow)\"",
    ] {
        assert!(svg.contains(part), "{part}");
    }
}

#[test]
fn search_escapes_like_and_jumps_by_composite_key_or_unshadowed_rowid() {
    use GlobalSearchMatchKind::*;
    let db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql(
        r"CREATE TABLE item(k TEXT,n INTEGER,item_note,PRIMARY KEY(k,n)) WITHOUT ROWID;
        CREATE INDEX item_idx ON item(n);
        CREATE TRIGGER item_change AFTER UPDATE ON item BEGIN SELECT 1; END;
        CREATE VIEW item_view AS SELECT n FROM item;
        INSERT INTO item VALUES ('a''b',1,'100%_\'),('a''b',2,'100xx\');
        CREATE TABLE logs(rowid,note); INSERT INTO logs VALUES(5,'100%_\'),(5,'100');",
    )
    .unwrap();
    let objects = search_schema_objects(&db.load_schema().unwrap(), "ItEm");
    assert_eq!(
        objects.iter().map(|h| h.kind).collect::<Vec<_>>(),
        [Table, Column, View, Index, Trigger]
    );
    let hits = db.search_database_data(r"%_\", 500).unwrap();
    assert_eq!(hits.len(), 2);
    for (hit, expected) in hits.iter().zip(["item", "logs"]) {
        assert_eq!(hit.table_name.as_deref(), Some(expected));
        let page = db
            .browse_table(&SqliteTableBrowseRequest {
                table: expected.into(),
                where_clause: hit.row_where_clause.clone(),
                sort_column: None,
                sort_direction: SqliteSortDirection::Asc,
                limit: 5,
                offset: 0,
            })
            .unwrap();
        assert_eq!(page.total_rows, Some(1));
        assert_eq!(page.rows[0].last().unwrap().display_raw(), r"100%_\");
    }
    assert_eq!(db.search_database_data("100", 1).unwrap().len(), 1);
    db.execute_sql("CREATE TABLE priority(a,b); INSERT INTO priority VALUES ('x','hit1'),('hit2','hit3'),('hit4','x');").unwrap();
    let hits = db.search_database_data("hit", 2).unwrap();
    assert_eq!(
        hits.iter().map(|h| h.snippet.as_str()).collect::<Vec<_>>(),
        ["hit2", "hit4"]
    );
}

#[test]
fn schema_migrations_replay_in_dependency_order() {
    let src = SqliteDatabase::open_in_memory().unwrap();
    let mut dst = SqliteDatabase::open_in_memory().unwrap();
    src.execute_sql(
        "CREATE TABLE t(id INTEGER PRIMARY KEY, label TEXT NOT NULL DEFAULT 'x,y');
        CREATE INDEX by_label ON t(label);
        CREATE TABLE log(v);
        CREATE VIEW labels AS SELECT label FROM t;
        CREATE TRIGGER track AFTER INSERT ON t BEGIN INSERT INTO log VALUES(new.label); END;",
    )
    .unwrap();
    dst.execute_sql(
        "CREATE TABLE t(id INTEGER PRIMARY KEY); INSERT INTO t VALUES(1);
        CREATE VIEW labels AS SELECT id FROM t; CREATE TABLE obsolete(x);",
    )
    .unwrap();
    let report = compare_sqlite_schemas(&src, &dst).unwrap();
    assert!(
        report
            .items
            .iter()
            .any(|d| d.kind == DiffKind::Modified && d.name == "labels")
    );
    for item in report.items {
        dst.execute_ddl_script(item.migration_sql.as_deref().unwrap())
            .unwrap();
    }
    assert!(compare_sqlite_schemas(&src, &dst).unwrap().items.is_empty());
    dst.execute_sql("INSERT INTO t DEFAULT VALUES").unwrap();
    assert_eq!(
        page(&dst, "log").rows[0][0],
        SqliteValue::Text("x,y".into())
    );
    assert_eq!(page(&dst, "t").rows[0][1], SqliteValue::Text("x,y".into()));
}

#[test]
fn compare_sync_keeps_sparse_rowids_blobs_and_generated_values() {
    let src = SqliteDatabase::open_in_memory().unwrap();
    let mut dst = SqliteDatabase::open_in_memory().unwrap();
    for db in [&src, &dst] {
        db.execute_sql(
            "CREATE TABLE t(a,b,g AS (length(a))); INSERT INTO t(rowid,a,b) VALUES(9,'same',NULL);",
        )
        .unwrap();
    }
    src.execute_sql("INSERT INTO t(rowid,a,b) VALUES(3,'a''b',X'00FF'),(7,NULL,1.0)")
        .unwrap();
    dst.execute_sql("INSERT INTO t(rowid,a,b) VALUES(1,'old',X'00'),(3,'wrong',X'00FF')")
        .unwrap();
    let first = compare_table_data(&src, &dst, "t", 1).unwrap();
    assert_eq!(first.entries[0].kind, RowDiffKind::Modified);
    assert_eq!(first.entries[0].changed_columns, ["a"]);
    let report = compare_table_data(&src, &dst, "t", 20).unwrap();
    assert_eq!(
        (
            report.identical_count,
            report.only_in_source,
            report.only_in_target,
            report.modified
        ),
        (1, 1, 1, 1)
    );
    for entry in report.entries {
        dst.execute_ddl_script(&entry.sync_sql).unwrap();
    }
    let rows = dst
        .execute_sql("SELECT rowid,a,b,g FROM t ORDER BY rowid")
        .unwrap();
    use SqliteValue::*;
    assert_eq!(
        rows.results[0].rows[0].as_ref(),
        [
            Integer(3),
            Text("a'b".into()),
            Blob(vec![0, 255]),
            Integer(3)
        ]
    );
    assert_eq!(
        rows.results[0].rows[1].as_ref(),
        [Integer(7), Null, Real(1.), Null]
    );
    assert_eq!(rows.results[0].rows.len(), 3);
}

#[test]
fn transfer_batches_roll_back_ddl_on_cancel_and_rows_on_late_conflict() {
    use std::sync::atomic::Ordering;
    let src = fixture_db();
    let mut dst = SqliteDatabase::open_in_memory().unwrap();
    let cancel = dst.cancel.clone();
    assert!(
        transfer_table_data(&src, &mut dst, "users", true, 1, |_, _| cancel
            .store(true, Ordering::Release))
        .is_err()
    );
    cancel.store(false, Ordering::Release);
    assert!(dst.load_catalog().unwrap().tables.is_empty());
    let mut events = Vec::new();
    let summary =
        transfer_table_data(&src, &mut dst, "users", true, 2, |n, t| events.push((n, t))).unwrap();
    assert_eq!(events, [(2, 3), (3, 3)]);
    assert!(summary.created_table);
    assert_eq!(page(&dst, "users").rows, page(&src, "users").rows);
    dst.execute_sql("DELETE FROM users WHERE id<3").unwrap();
    assert!(transfer_table_data(&src, &mut dst, "users", false, 1, |_, _| {}).is_err());
    assert_eq!(page(&dst, "users").total_rows, Some(1));
}

#[test]
fn mock_preview_matches_seeded_inserts_with_valid_card_digits_and_uuid_bits() {
    let mut db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql("CREATE TABLE people(id INTEGER PRIMARY KEY,card_number TEXT,uuid TEXT,email TEXT UNIQUE,tag AS (substr(email,1,2)))").unwrap();
    let rules = infer_mock_rules(&db.table_structure("people").unwrap());
    use MockPreset::*;
    assert_eq!(
        rules.iter().map(|r| r.preset).collect::<Vec<_>>(),
        [AutoIncrement, LuhnCard, Uuid, Email]
    );
    let mut spec = MockGenerationSpec {
        table: "people".into(),
        row_count: 4,
        seed: 42,
        rules,
    };
    let preview = preview_mock_insert_sql(&spec, 1).unwrap();
    assert!(preview.contains("4414627546778335"));
    assert_eq!(db.insert_mock_rows(&spec).unwrap(), 4);
    let rows = page(&db, "people");
    for row in &rows.rows {
        let card = row[1].display_raw();
        let checksum: u32 = card
            .chars()
            .rev()
            .enumerate()
            .map(|(i, c)| {
                let n = c.to_digit(10).unwrap();
                if i % 2 == 0 {
                    n
                } else {
                    [0, 2, 4, 6, 8, 1, 3, 5, 7, 9][n as usize]
                }
            })
            .sum();
        assert_eq!((card.len(), checksum % 10), (16, 0));
        let uuid = row[2].display_raw();
        assert_eq!(&uuid[14..15], "4");
        assert!("89ab".contains(&uuid[19..20]));
    }
    db.execute_sql("DELETE FROM people").unwrap();
    db.execute_ddl_script(&preview).unwrap();
    assert_eq!(page(&db, "people").rows, [rows.rows[0].clone()]);
    spec.row_count = 10_001;
    assert!(db.insert_mock_rows(&spec).is_err());
    assert_eq!(page(&db, "people").total_rows, Some(1));
}

#[test]
fn generated_models_preserve_nullable_fields_keys_and_dictionary_escaping() {
    let db = SqliteDatabase::open_in_memory().unwrap();
    db.execute_sql("CREATE TABLE parent(id INTEGER PRIMARY KEY);
        CREATE TABLE sale_items(id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES parent(id), unit_price REAL, note TEXT DEFAULT '<a&b>');").unwrap();
    let tables = [
        db.table_structure("parent").unwrap(),
        db.table_structure("sale_items").unwrap(),
    ];
    use CodegenTarget::*;
    for (target, expected) in [
        (Markdown, "FK → parent.id"),
        (Html, "&lt;a&amp;b&gt;"),
        (Dbml, r#"Ref: "sale_items"."parent_id" > "parent"."id""#),
        (TypeScript, "unitPrice: number | null;"),
        (Go, "UnitPrice *float64"),
        (Rust, "pub unit_price: Option<f64>"),
        (Python, "unit_price: float | None"),
        (Java, "Double unitPrice;"),
        (Prisma, r#"unitPrice Float? @map("unit_price")"#),
        (Sql, "REFERENCES parent(id)"),
    ] {
        let code = generate_schema_code(target, &tables);
        assert!(code.contains(expected), "{target:?}: {code}");
        if target == Sql {
            let copy = SqliteDatabase::open_in_memory().unwrap();
            copy.execute_sql(&code).unwrap();
            assert_eq!(
                copy.table_structure("sale_items").unwrap().foreign_keys,
                tables[1].foreign_keys
            );
        }
    }
}

#[test]
fn trigger_replacement_preserves_body_boundaries_and_diagnostics_count_live_objects() {
    let mut db = fixture_db();
    let mut spec = CreateTriggerSpec {
        name: "stamp".into(),
        table: "users".into(),
        timing: "after".into(),
        event: "insert".into(),
        body_sql: "UPDATE users SET status=CASE WHEN new.id>3 THEN 'new;' ELSE 'old' END \
                   WHERE id=new.id; SELECT 1;"
            .into(),
        replace: true,
    };
    db.execute_ddl_script("CREATE TRIGGER stamp AFTER INSERT ON users BEGIN SELECT 1; END;")
        .unwrap();
    db.execute_ddl_script(&build_create_trigger_sql(&spec).unwrap())
        .unwrap();
    db.execute_sql("INSERT INTO users(email) VALUES ('a@b')")
        .unwrap();
    assert_eq!(
        page(&db, "users").rows[3][2],
        SqliteValue::Text("new;".into())
    );
    let d = db.load_diagnostics().unwrap();
    assert_eq!(
        (
            d.total_tables,
            d.total_views,
            d.total_indexes,
            d.total_triggers
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(
        (d.table_stats[0].row_count, d.table_stats[0].column_count),
        (4, 5)
    );
    assert_eq!(db.wal_checkpoint().unwrap(), (0, -1, -1));
    spec.body_sql = "SELECT 1; END; DROP TABLE users;".into();
    assert!(build_create_trigger_sql(&spec).is_err());
    spec.body_sql = "SELECT 2".into();
    spec.event = "TRUNCATE".into();
    assert!(build_create_trigger_sql(&spec).is_err());
    db.execute_ddl_script(&build_drop_trigger_sql("stamp").unwrap())
        .unwrap();
    assert_eq!(db.load_diagnostics().unwrap().total_triggers, 0);
}

#[test]
fn charts_filter_before_grouping_and_render_distinct_double_resolution_plots() {
    let db = SqliteDatabase::open_in_memory().unwrap();
    let result = db
        .execute_sql(
            "SELECT 'A&B' city, 4 amount, 'in' region UNION ALL SELECT 'A&B',10,'in'
        UNION ALL SELECT 'A&B',999,'out' UNION ALL SELECT 'C',2,'in'",
        )
        .unwrap();
    let result = &result.results[0];
    let mut config = infer_default_chart_config(result).unwrap();
    assert_eq!(
        (config.dimension_col.as_str(), config.measure_col.as_str()),
        ("city", "amount")
    );
    config.title = "A < B".into();
    use ChartAggregation::*;
    for (agg, value, total) in [
        (Sum, 14., 16.),
        (Avg, 7., 9.),
        (Count, 2., 3.),
        (Min, 4., 6.),
        (Max, 10., 12.),
    ] {
        config.aggregation = agg;
        let data = compute_chart_data(result, &config, Some(("region", "in"))).unwrap();
        assert_eq!(
            (data.points[0].count, data.points[0].value, data.total),
            (2, value, total)
        );
    }
    let data = compute_chart_data(result, &config, Some(("region", "in"))).unwrap();
    let dir = workbench_dir();
    let path = dir.path().join("chart.png");
    let mut rendered = Vec::new();
    for &kind in ChartType::ALL {
        config.chart_type = kind;
        let svg = export_chart_svg(&data, &config, 320, 180);
        assert!(
            svg.contains("A &lt; B") && svg.contains("A&amp;B"),
            "{kind:?}"
        );
        export_chart_png(&data, &config, 320, 180, &path).unwrap();
        let png = image::open(&path).unwrap().into_rgba8();
        assert_eq!(png.dimensions(), (640, 360));
        let colored = png
            .pixels()
            .filter(|p| p.0[2].abs_diff(p.0[0]) > 90 && p.0[3] == 255)
            .count();
        assert!(colored > 100, "{kind:?}");
        assert!(!rendered.contains(&png), "duplicate plot: {kind:?}");
        rendered.push(png);
    }
}
