// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use serde_json::json;

#[test]
fn wire_values_use_padded_base64_and_omit_absent_deferred_metadata() {
    for (value, wire) in [
        (
            DbValue::Blob(vec![0xfb, 0xff, 0, 1]),
            json!({"kind":"blob","value":"+/8AAQ=="}),
        ),
        (
            DbValue::Deferred {
                bytes: 8192,
                blob: false,
                preview: Some("abc".into()),
                token: Some("r7".into()),
            },
            json!({"kind":"deferred","value":{"bytes":8192,"blob":false,"preview":"abc","token":"r7"}}),
        ),
        (
            DbValue::Deferred {
                bytes: 4294967296,
                blob: true,
                preview: None,
                token: None,
            },
            json!({"kind":"deferred","value":{"bytes":4294967296_u64,"blob":true}}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&value).unwrap(), wire);
        assert_eq!(serde_json::from_value::<DbValue>(wire).unwrap(), value);
    }
}

#[test]
fn capabilities_preserve_dialect_and_action_gates_on_the_wire() {
    let caps = DbCapabilities {
        engine_id: "postgres".into(),
        engine_name: "PostgreSQL".into(),
        engine_version: Some("16.4".into()),
        has_schemas: true,
        sql_console: true,
        cancel_query: true,
        dialect: DbDialectInfo {
            identifier_quote: "\"".into(),
            parameter_style: "$1".into(),
            supports_returning: true,
            ..Default::default()
        },
        maintenance_actions: vec![DbMaintenanceActionDef {
            id: "analyze".into(),
            label: "ANALYZE".into(),
            requires_write: true,
        }],
        ..Default::default()
    };
    let wire = json!({
        "engineId":"postgres", "engineName":"PostgreSQL", "engineVersion":"16.4",
        "readOnly":false, "hasCatalogs":false, "hasSchemas":true, "lazySchemaTree":false,
        "inlineEdit":false, "insertRow":false, "deleteRow":false, "ddlEdit":false,
        "sqlConsole":true, "multiStatement":false, "explain":false, "cancelQuery":true,
        "erDiagram":false, "importExport":false, "transactions":false,
        "dialect":{"identifierQuote":"\"","parameterStyle":"$1","supportsReturning":true,
                   "extraKeywords":[],"extraFunctions":[]},
        "maintenanceActions":[{"id":"analyze","label":"ANALYZE","requiresWrite":true}]
    });
    assert_eq!(serde_json::to_value(&caps).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<DbCapabilities>(wire).unwrap(),
        caps
    );
}

#[test]
fn errors_keep_protocol_codes_and_optional_editor_coordinates() {
    let mut error = DbError::new(DbErrorCode::SyntaxError, "unexpected token");
    error.line = Some(2);
    error.column = Some(9);
    assert_eq!(
        serde_json::to_value(error).unwrap(),
        json!({"code":"SYNTAX_ERROR","message":"unexpected token","line":2,"column":9})
    );
    assert_eq!(
        serde_json::to_value(DbError::new(DbErrorCode::ReadOnly, "locked")).unwrap(),
        json!({"code":"READ_ONLY","message":"locked"})
    );
}
