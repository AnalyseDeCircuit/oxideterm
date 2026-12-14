use super::*;
use std::io::Write;

fn prepared(raw: &str) -> AiImportPreparedPayload {
    let input = AiImportInput {
        pasted_text: Some(Zeroizing::new(raw.into())),
        include_passwords: true,
        ..Default::default()
    };
    let AiImportInspection::NeedsAi(p) = inspect_ai_import_input(&input, &HashSet::new()).unwrap()
    else {
        panic!("expected skeleton")
    };
    p
}

#[test]
fn clipboard_opt_in_stages_only_selected_protocol_credentials_and_refreshes_duplicates() {
    let raw = "Here is the export:\n```json\n{\"connections\":[{\"host\":\"desk\",\"password\":\"fixture-private\"}]}\n```\nEnd";
    let names = HashSet::new();
    let no = parse_clipboard_ai_import(raw, &names, false).unwrap();
    assert!(!no.preview.drafts[0].has_password && no.staged_passwords.is_empty());
    let csv = "name,host,protocol,username,password\nA,a,ssh,dev,fixture-one\nB,b,sftp,dev,fixture-two\nC,c,ftps,dev,fixture-three\nD,d,rdp,dev,fixture-four\nE,e,ftp,dev,fixture-five\n";
    let mut local = parse_clipboard_ai_import(csv, &names, true).unwrap();
    assert!(local.preview.drafts.iter().all(|d| d.has_password));
    assert!(!format!("{local:?}").contains("fixture-"));
    assert!(
        !serde_json::to_string(&local.preview)
            .unwrap()
            .contains("fixture-")
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("store.json");
    let mut store = ConnectionStore::load(file.clone()).unwrap();
    let ids = local
        .preview
        .drafts
        .iter()
        .take(4)
        .map(|d| d.id.clone())
        .collect::<Vec<_>>();
    let result = apply_imported_drafts(
        &mut store,
        &local.preview.drafts,
        &ids,
        ConnectionImportDuplicateStrategy::Skip,
        None,
        Some(&local.staged_passwords),
    )
    .unwrap();
    assert_eq!(result.imported, 4, "{:?}", result.errors);
    local.staged_passwords.clear();
    refresh_preview_duplicates(&mut local.preview, &store);
    assert_eq!(
        local
            .preview
            .drafts
            .iter()
            .filter(|d| d.duplicate)
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>(),
        ["A", "B", "C", "D"]
    );
    assert_eq!(
        store
            .get_connection_password(&store.connections()[0].id)
            .unwrap()
            .expose_secret(),
        "fixture-one"
    );
    assert_eq!(
        store
            .get_saved_auth_password(&store.standalone_sftp_profiles()[0].auth)
            .unwrap()
            .expose_secret(),
        "fixture-two"
    );
    assert_eq!(
        store
            .get_ftp_password(&store.ftp_profiles()[0].id)
            .unwrap()
            .unwrap()
            .expose_secret(),
        "fixture-three"
    );
    assert_eq!(
        store
            .get_remote_desktop_credential(&store.remote_desktop_profiles()[0].id)
            .unwrap()
            .unwrap()
            .expose_secret(),
        "fixture-four"
    );
    assert!(!fs::read_to_string(file).unwrap().contains("fixture-"));
}

#[test]
fn skeleton_masks_values_and_mapping_resolves_every_record_and_parent() {
    let p = prepared(
        r#"{"folders":[{"id":1,"title":"Ops"},{"id":2,"title":"West","parent":1}],"rows":[{"address":"internal.example","pwd":"hide-me","folder":2,"type":"desktop"},{"address":"other"},{"address":"third","pwd":"hidden"}]}"#,
    );
    let wire = serde_json::to_string(&p.skeleton).unwrap();
    assert!(wire.contains("array(3)") && wire.contains("address"));
    for secret in ["hide-me", "internal.example", "third", "hidden"] {
        assert!(!wire.contains(secret) && !format!("{p:?}").contains(secret));
    }
    let mut recipe:MappingRecipe=serde_json::from_str(r#"{"format":"json","records_path":"rows","fields":{"host":"address","protocol":"type","password":"pwd"},"protocol_map":{"desktop":"rdp"},"group_lookup":{"groups_path":"folders","group_id_field":"folder","id_field":"id","name_field":"title","parent_id_field":"parent"}}"#).unwrap();
    let result = execute_mapping_recipe(&p, &recipe, true, &HashSet::new()).unwrap();
    let drafts = &result.preview.drafts;
    assert_eq!(drafts[0].group.as_deref(), Some("Imported/Ops/West"));
    assert_eq!(drafts[0].port, 3389);
    assert_eq!(
        result.staged_passwords.get(&drafts[2].id).unwrap().as_str(),
        "hidden"
    );
    recipe.fields.note = Some("pwd".into());
    assert!(matches!(
        execute_mapping_recipe(&p, &recipe, false, &HashSet::new()),
        Err(ConnectionImportError::Parse { .. })
    ));
}

#[test]
fn maps_nested_yaml_and_xml_ini_csv_fields_locally() {
    for (input, recipe, group) in [
        (
            "folders:\n  - label: Root\n    children:\n      - label: Lab\n        items:\n          - addr: node",
            r#"{"format":"yaml","records_path":"folders","fields":{"host":"addr"},"group_tree":{"children_field":"children","group_name_field":"label","items_field":"items"}}"#,
            Some("Imported/Root/Lab"),
        ),
        (
            "<root><item addr=\"node\"/></root>",
            r#"{"format":"xml","records_path":"root.item","fields":{"host":"@addr"}}"#,
            None,
        ),
        (
            "[section]\naddr=node",
            r#"{"format":"ini","fields":{"host":"addr"}}"#,
            None,
        ),
        (
            "addr,label\nnode,test",
            r#"{"format":"csv","fields":{"host":"addr"}}"#,
            None,
        ),
    ] {
        let mapped = execute_mapping_recipe(
            &prepared(input),
            &serde_json::from_str(recipe).unwrap(),
            false,
            &HashSet::new(),
        )
        .unwrap();
        let draft = &mapped.preview.drafts[0];
        assert_eq!(
            (draft.host.as_str(), draft.group.as_deref()),
            ("node", group)
        );
    }
}

#[test]
fn redacts_credentials_before_utf8_truncation_and_masks_free_text() {
    let block = redact_untrusted_text("password: |\n  block-value\nnext: text", 100);
    assert_eq!(block, "[redacted]\nnext: text");
    let raw = "你好\n-----BEGIN OPENSSH PRIVATE KEY-----\nkey-material\n-----END OPENSSH PRIVATE KEY-----\n\"api_key\":\"private-value\"\nssh://user:pw@private.host";
    assert_eq!(redact_untrusted_text(raw, 2), "你好");
    let text = redact_untrusted_text(raw, 1000);
    for value in ["key-material", "private-value", "user:pw"] {
        assert!(!text.contains(value))
    }
    let p = prepared("ssh db.internal as alice password=private-value");
    let wire = serde_json::to_string(&p.skeleton).unwrap();
    assert!(
        !wire.contains("db.internal") && !wire.contains("alice") && !wire.contains("private-value")
    );
    let entries = p
        .resolve_direct_entries(vec![AiDirectImportEntry {
            host: "ref0".into(),
            username: Some("ref1".into()),
            ..Default::default()
        }])
        .unwrap();
    assert_eq!(
        (entries[0].host.as_str(), entries[0].username.as_deref()),
        ("db.internal", Some("alice"))
    );

    // Colon/dash free-text lists must stay free text (not YAML) and split user@host:port cleanly.
    let colon_line = prepared("prod-web: root@10.0.1.5:2222");
    assert_eq!(colon_line.skeleton.detected_container, "text");
    assert_eq!(
        colon_line.skeleton.redacted_free_text.as_deref(),
        Some("ref0: ref1@ref2:2222")
    );
    let resolved = colon_line
        .resolve_direct_entries(vec![AiDirectImportEntry {
            name: Some("ref0".into()),
            username: Some("ref1".into()),
            host: "ref2".into(),
            port: Some(2222),
            ..Default::default()
        }])
        .unwrap();
    assert_eq!(
        (
            resolved[0].name.as_deref(),
            resolved[0].username.as_deref(),
            resolved[0].host.as_str(),
            resolved[0].port
        ),
        (Some("prod-web"), Some("root"), "10.0.1.5", Some(2222))
    );

    let bullet_line = prepared("- prod 10.0.1.5 root");
    assert_eq!(bullet_line.skeleton.detected_container, "text");
    assert_eq!(
        bullet_line.skeleton.redacted_free_text.as_deref(),
        Some("- ref0 ref1 ref2")
    );

    let cjk_line = prepared("IP: 10.0.0.8 用户名: ops 端口: 2222");
    assert_eq!(cjk_line.skeleton.detected_container, "text");
    assert_eq!(
        cjk_line.skeleton.redacted_free_text.as_deref(),
        Some("IP: ref0 用户名: ref1 端口: 2222")
    );

    let uri_line = prepared("ssh://ops:inline-secret@10.0.1.5:2222/var/www");
    let uri_wire = serde_json::to_string(&uri_line.skeleton).unwrap();
    assert!(!uri_wire.contains("inline-secret") && !uri_wire.contains("10.0.1.5"));
    assert_eq!(
        uri_line.skeleton.redacted_free_text.as_deref(),
        Some("ssh://ref0:[redacted]@ref1:2222 path: ref2")
    );
    let resolved_uri = uri_line
        .resolve_direct_entries(vec![AiDirectImportEntry {
            username: Some("ref0".into()),
            host: "ref1".into(),
            port: Some(2222),
            initial_remote_path: Some("ref2".into()),
            ..Default::default()
        }])
        .unwrap();
    assert_eq!(
        (
            resolved_uri[0].username.as_deref(),
            resolved_uri[0].host.as_str(),
            resolved_uri[0].initial_remote_path.as_deref()
        ),
        (Some("ops"), "10.0.1.5", Some("/var/www"))
    );

    // Binary headers starting with ASCII magic (e.g. SQLite / Salted__) must expose magic_hex.
    let dir = tempfile::tempdir().unwrap();
    let sqlite_path = dir.path().join("sessions.db");
    fs::write(&sqlite_path, b"SQLite format 3\0\x10\x00\x01\x01\x00\x40").unwrap();
    let bin_input = AiImportInput {
        paths: vec![sqlite_path],
        ..Default::default()
    };
    let AiImportInspection::NeedsAi(bin_payload) =
        inspect_ai_import_input(&bin_input, &HashSet::new()).unwrap()
    else {
        panic!("expected binary skeleton")
    };
    assert_eq!(
        bin_payload.skeleton.magic_hex,
        "53514c69746520666f726d6174203300"
    );
}

#[test]
fn encrypted_inputs_request_password_before_analysis_and_zip_extracts_locally() {
    let mut envelope = AiImportInput {
        pasted_text: Some(Zeroizing::new(
            r#"{"kdf":"sha256","cipher":"aes256_gcm","ciphertext":"opaque-value"}"#.into(),
        )),
        ..Default::default()
    };
    let names = HashSet::new();
    assert!(
        matches!(inspect_ai_import_input(&envelope,&names).unwrap(),AiImportInspection::NeedsPassword{file_name} if file_name=="clipboard")
    );
    envelope.passphrase = Some(Zeroizing::new("local-only".into()));
    let AiImportInspection::NeedsAi(payload) = inspect_ai_import_input(&envelope, &names).unwrap()
    else {
        panic!("expected encrypted skeleton")
    };
    let wire = serde_json::to_string(&payload.skeleton).unwrap();
    assert!(
        wire.contains("cipher:aes256_gcm")
            && !wire.contains("local-only")
            && !wire.contains("opaque-value")
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file(
        "data",
        zip::write::SimpleFileOptions::default()
            .with_aes_encryption(zip::AesMode::Aes256, "fixture-pass"),
    )
    .unwrap();
    zip.write_all(br#"[{"host":"zip-node","password":"private-zip"}]"#)
        .unwrap();
    zip.finish().unwrap();
    let mut input = AiImportInput {
        paths: vec![path],
        include_passwords: true,
        ..Default::default()
    };
    assert!(
        matches!(inspect_ai_import_input(&input,&names).unwrap(),AiImportInspection::NeedsPassword{file_name} if file_name=="data.zip")
    );
    input.passphrase = Some(Zeroizing::new("fixture-pass".into()));
    let AiImportInspection::Direct(result) = inspect_ai_import_input(&input, &names).unwrap()
    else {
        panic!("expected local preview")
    };
    let d = &result.preview.drafts[0];
    assert_eq!(d.host, "zip-node");
    assert_eq!(
        result.staged_passwords.get(&d.id).unwrap().as_str(),
        "private-zip"
    );
}

#[test]
fn openssl_salted_base64_splits_key_and_iv_and_redacts_failure() {
    // OpenSSL enc -aes-256-cbc -md md5 with the eight-byte salt "12345678".
    let p = prepared("U2FsdGVkX18xMjM0NTY3OMyho5lweVM7+WESPTeckCc=");
    let recipe = serde_json::from_str(
        r#"{
        "cipher":"aes256_cbc","input_encoding":"base64",
        "kdf":{"kind":"evp_bytes_to_key_md5","key_len":32},
        "salt":{"kind":"binary_slice","offset":8,"len":8},
        "nonce":{"kind":"derived_iv"},"ciphertext":{"kind":"binary_slice","offset":16}
    }"#,
    )
    .unwrap();
    let decrypt = |pass: &str| execute_decrypt_recipe(&p, &recipe, &Zeroizing::new(pass.into()));
    assert_eq!(decrypt("fixture").unwrap().as_slice(), b"import fixture");
    let err = decrypt("wrong-fixture").unwrap_err();
    assert!(!format!("{err:?}").contains("wrong-fixture"));
}

#[test]
fn xchacha_authenticates_the_full_nonce_and_ciphertext() {
    // libsodium crypto_aead_xchacha20poly1305_ietf_encrypt with an appended tag.
    let p = prepared("6b1b294ae9f02d23715515e4b6aeca83ba9acbe15cc0320ce7a51ea6a6d6");
    let mut recipe: DecryptRecipe = serde_json::from_str(r#"{
        "cipher":"xchacha20_poly1305","input_encoding":"hex","kdf":{"kind":"raw_utf8"},
        "nonce":{"kind":"literal","encoding":"hex","value":"000000000000000000000000000000000000000000000000"},
        "ciphertext":{"kind":"binary_slice","offset":0}
    }"#).unwrap();
    let pass = Zeroizing::new("z".repeat(32));
    assert_eq!(
        execute_decrypt_recipe(&p, &recipe, &pass)
            .unwrap()
            .as_slice(),
        b"import fixture"
    );
    let tampered = prepared("7b1b294ae9f02d23715515e4b6aeca83ba9acbe15cc0320ce7a51ea6a6d6");
    assert!(execute_decrypt_recipe(&tampered, &recipe, &pass).is_err());
    recipe.nonce = Some(RecipeValueSource::Literal {
        value: "00".repeat(12),
        encoding: RecipeEncoding::Hex,
    });
    assert!(execute_decrypt_recipe(&p, &recipe, &pass).is_err());
}

#[test]
fn openssl_argon_variants_and_ecb_padding_follow_the_selected_mode() {
    // Independent OpenSSL kdf and enc outputs, including malformed padding 01 02.
    let pass = Zeroizing::new("fixture".into());
    let mut recipe: DecryptRecipe = serde_json::from_str(
        r#"{
        "cipher":"aes192_cbc","input_encoding":"hex",
        "kdf":{"kind":"argon2i","memory_kib":32,"iterations":2,"parallelism":1,"key_len":24},
        "salt":{"kind":"literal","encoding":"utf8","value":"12345678"},
        "nonce":{"kind":"literal","encoding":"hex","value":"00000000000000000000000000000000"},
        "ciphertext":{"kind":"binary_slice","offset":0}
    }"#,
    )
    .unwrap();
    let decrypt = |ct, spec: &DecryptRecipe| execute_decrypt_recipe(&prepared(ct), spec, &pass);
    assert_eq!(
        decrypt("851d88350ab62d7990cf11eeb87be46e", &recipe)
            .unwrap()
            .as_slice(),
        b"import fixture"
    );
    recipe.cipher = RecipeCipher::Aes128Ctr;
    recipe.kdf = RecipeKdf::Argon2d {
        memory_kib: 32,
        iterations: 2,
        parallelism: 1,
        key_len: 16,
    };
    assert_eq!(
        decrypt("528d984fe870dcaf5bf08b1a5230", &recipe)
            .unwrap()
            .as_slice(),
        b"import fixture"
    );
    recipe.cipher = RecipeCipher::Aes128Ecb;
    recipe.kdf = RecipeKdf::Md5;
    let ct = "d639ff11f4bb05b0866f202e9dd51f2c";
    assert!(decrypt(ct, &recipe).is_err());
    recipe.nonce = None;
    assert_eq!(decrypt(ct, &recipe).unwrap().as_slice(), b"import fixture");
    assert!(decrypt("4af91e2d855200124adbf92c2b522c60", &recipe).is_err());
}

#[test]
fn mapping_decrypts_only_opted_in_rows_with_shared_salt_and_distinct_ivs() {
    let p = prepared(
        r#"{"meta":{"salt":"12345678"},"rows":[
        {"addr":"a","blob":"ddveWkm8eCKnXbKkQ0y1lQ==","iv":"00000000000000000000000000000000","alias":"one","meta":{"salt":"shadowed"}},
        {"addr":"b","blob":""},
        {"addr":"c","blob":"UUU/3vRWV9r8Y+Jmy09Vmw==","iv":"01010101010101010101010101010101"}
    ]}"#,
    );
    let mut recipe: MappingRecipe = serde_json::from_str(
        r#"{
        "format":"json","records_path":"rows","fields":{"host":"addr","password":"blob"},
        "password_decrypt":{"cipher":"aes256_cbc","input_encoding":"base64","kdf":{"kind":"sha256"},
            "salt":{"kind":"json_path","path":"$.meta.salt","encoding":"utf8"},
            "nonce":{"kind":"json_path","path":"iv","encoding":"hex"},
            "ciphertext":{"kind":"binary_slice","offset":0}}
    }"#,
    )
    .unwrap();
    let names = HashSet::new();
    let skipped = execute_mapping_recipe(&p, &recipe, false, &names).unwrap();
    assert!(skipped.staged_passwords.is_empty());
    assert!(!skipped.preview.drafts[0].has_password);
    assert!(execute_mapping_recipe(&p, &recipe, true, &names).is_err());
    let run = |spec: &MappingRecipe, pass: &str| {
        execute_mapping_recipe_with_passphrase(
            &p,
            spec,
            true,
            Some(&Zeroizing::new(pass.into())),
            &names,
        )
    };
    let wrong = run(&recipe, "wrong-fixture").unwrap_err();
    assert!(wrong.is_ai_password_decryption_failure());
    assert!(!format!("{wrong:?}").contains("wrong-fixture"));
    let check_rows = |recipe: &MappingRecipe| {
        let result = run(recipe, "fixture").unwrap();
        let staged = result
            .preview
            .drafts
            .iter()
            .map(|d| {
                (
                    d.host.as_str(),
                    result.staged_passwords.get(&d.id).map(|s| s.as_str()),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            staged,
            [("a", Some("one")), ("b", None), ("c", Some("two"))]
        );
    };
    check_rows(&recipe);
    recipe.fields.password = None;
    recipe.password_decrypt.as_mut().unwrap().ciphertext = RecipeValueSource::JsonPath {
        path: "blob".into(),
        encoding: RecipeEncoding::Base64,
    };
    check_rows(&recipe);
    for alias in ["alias", "blob"] {
        recipe.fields.note = Some(alias.into());
        assert!(run(&recipe, "fixture").is_err());
    }
}

#[test]
fn gcm_known_vector_rejects_tampering_and_excessive_cost() {
    let p = prepared(
        r#"{"ct":"0388dace60b6a392f328c2b971b2fe78","tag":"ab6e47d42cec13bdf53a67b21257bddf"}"#,
    );
    let mut recipe:DecryptRecipe=serde_json::from_str(r#"{"cipher":"aes128_gcm","kdf":{"kind":"raw_utf8"},"nonce":{"kind":"literal","value":"000000000000000000000000","encoding":"hex"},"ciphertext":{"kind":"json_path","path":"ct","encoding":"hex"},"tag":{"kind":"json_path","path":"tag","encoding":"hex"}}"#).unwrap();
    let pass = Zeroizing::new("\0".repeat(16));
    assert_eq!(
        execute_decrypt_recipe(&p, &recipe, &pass)
            .unwrap()
            .as_slice(),
        [0; 16]
    );
    let wrong = Zeroizing::new("secret-wrong-key".into());
    let err = execute_decrypt_recipe(&p, &recipe, &wrong).unwrap_err();
    assert!(!format!("{err:?}").contains("secret-wrong-key"));
    for kdf in [
        RecipeKdf::Scrypt {
            log_n: 19,
            r: 8,
            p: 1,
            key_len: 16,
        },
        RecipeKdf::Argon2id {
            memory_kib: 262145,
            iterations: 2,
            parallelism: 1,
            key_len: 16,
        },
        RecipeKdf::Pbkdf2Sha256 {
            iterations: 2000001,
            key_len: 16,
        },
    ] {
        recipe.kdf = kdf;
        assert!(
            execute_decrypt_recipe(&p, &recipe, &pass)
                .unwrap_err()
                .to_string()
                .contains("KDF cost")
        );
    }
}
