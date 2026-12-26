use super::*;
fn navigator_document(
    title: &str,
    format: &str,
    source_path: Option<&str>,
) -> oxideterm_ai::RagDocumentResponse {
    oxideterm_ai::RagDocumentResponse {
        id: "doc".to_string(),
        collection_id: "collection".to_string(),
        title: title.to_string(),
        source_path: source_path.map(str::to_string),
        format: format.to_string(),
        chunk_count: 1,
        indexed_at: 0,
        version: 0,
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn navigator_search_matches_title_and_body() {
    let dir = tempfile::tempdir().unwrap();
    let store = oxideterm_ai::RagStore::new(dir.path()).unwrap();
    let _batch = store.begin_import_batch().unwrap();
    let collection = oxideterm_ai::rag_create_collection(
        &store,
        oxideterm_ai::RagCreateCollectionRequest {
            name: "Notes".into(),
            scope: oxideterm_ai::RagDocScopeRequest::Global,
        },
    )
    .unwrap();
    let mut snapshot = KnowledgeNavigatorSnapshot::default();
    for (title, body) in [
        ("Production runbook", "数据库恢复步骤"),
        ("PRODUCTION", "Network recovery"),
        ("Local runbook", "数据库备份"),
    ] {
        let doc = oxideterm_ai::rag_add_document(
            &store,
            oxideterm_ai::RagAddDocumentRequest {
                collection_id: collection.id.clone(),
                title: title.into(),
                content: body.into(),
                format: "markdown".into(),
                source_path: None,
            },
        )
        .unwrap();
        snapshot.replace_row(Arc::new(doc), true);
    }
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let titles = |snapshot: &KnowledgeNavigatorSnapshot| {
        snapshot
            .documents
            .iter()
            .map(|d| d.title.clone())
            .collect::<Vec<_>>()
    };
    snapshot.filter(&store, "prod", &cancel, None).unwrap();
    assert_eq!(titles(&snapshot), ["Production runbook", "PRODUCTION"]);
    snapshot
        .filter(&store, " production  数据库 ", &cancel, None)
        .unwrap();
    assert_eq!(titles(&snapshot), ["Production runbook"]);
    let doc = &snapshot.documents[0];
    let saved = Arc::new(
        oxideterm_ai::rag_save_document(&store, &doc.id, "Changed text".into(), Some(doc.version))
            .unwrap()
            .document,
    );
    snapshot.replace_row(saved.clone(), true);
    snapshot
        .filter(&store, "production 数据库", &cancel, Some(saved))
        .unwrap();
    assert!(snapshot.documents.is_empty());
    snapshot.filter(&store, "  ", &cancel, None).unwrap();
    assert_eq!(
        titles(&snapshot),
        ["Production runbook", "PRODUCTION", "Local runbook"]
    );
    snapshot.filter(&store, "network", &cancel, None).unwrap();
    assert_eq!(titles(&snapshot), ["PRODUCTION"]);
}

#[test]
fn autosave_completion_does_not_quit_without_user_confirmation() {
    let mut workspace = KnowledgeWorkspaceEntity::default();
    workspace.request_app_quit();

    assert!(!workspace.take_pending_app_quit_after_save());
    assert!(workspace.pending_app_quit);

    workspace.confirm_save_before_leaving();
    assert!(workspace.take_pending_app_quit_after_save());
    assert!(!workspace.pending_app_quit);
}

#[test]
fn only_closing_knowledge_tab_invalidates_pending_document_load() {
    let mut workspace = KnowledgeWorkspaceEntity::default();
    workspace.register_tab(TabId(7));
    let generation = workspace.begin_document_load("doc".to_string());
    workspace.close_tab(TabId(8));
    assert_eq!(workspace.tab_id(), Some(TabId(7)));
    assert_eq!(workspace.load_generation, generation);
    workspace.close_tab(TabId(7));
    assert_ne!(workspace.load_generation, generation);
    assert_eq!(workspace.tab_id(), None);
    assert_eq!(workspace.selected_document_id, None);
}

#[test]
fn created_document_is_deduplicated_and_survives_stale_navigator_refresh() {
    let mut existing = navigator_document("Existing", "markdown", None);
    existing.id = "existing".to_string();
    let mut created = navigator_document("Created", "markdown", None);
    created.id = "created".to_string();
    let mut workspace = KnowledgeWorkspaceEntity::default();
    workspace.navigator_snapshot.selected_collection_id = Some("collection".to_string());
    workspace.insert_created_document(existing);
    let stale_generation = workspace.begin_navigator_refresh(true).unwrap();

    workspace.insert_created_document(created.clone());
    workspace.insert_created_document(created);
    assert_eq!(
        workspace
            .navigator_snapshot
            .documents
            .iter()
            .map(|document| document.id.as_str())
            .collect::<Vec<_>>(),
        vec!["existing", "created"]
    );
    let current_generation = workspace.begin_navigator_refresh(true).unwrap();

    assert!(
        !workspace
            .install_navigator_snapshot(stale_generation, KnowledgeNavigatorSnapshot::default(),)
    );
    assert_eq!(
        workspace
            .navigator_snapshot
            .documents
            .iter()
            .map(|document| document.id.as_str())
            .collect::<Vec<_>>(),
        vec!["existing", "created"]
    );
    assert_ne!(stale_generation, current_generation);
}
