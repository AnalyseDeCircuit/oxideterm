// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Size and shape validation for untrusted inspection and database results.
#[derive(Debug, thiserror::Error)]
#[error("invalid plugin preview payload")]
pub struct InvalidPreview;

#[derive(serde::Deserialize)]
pub struct InspectionField {
    pub key: String,
    pub value: String,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinarySection {
    pub name: String,
    pub offset: Option<u64>,
    pub size: u64,
    pub address: u64,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectionPage {
    pub kind: String,
    index: u32,
    pub objects: Vec<String>,
    pub fields: Vec<InspectionField>,
    #[serde(default)]
    pub details: Vec<InspectionField>,
    #[serde(default)]
    pub sections: Vec<BinarySection>,
    pub size: Option<u64>,
    not_before: Option<i64>,
    not_after: Option<i64>,
}

impl InspectionPage {
    pub fn validity_status(&self, now: i64) -> &'static str {
        if now < self.not_before.unwrap_or(i64::MAX) {
            "not_yet_valid"
        } else if now > self.not_after.unwrap_or(i64::MIN) {
            "expired"
        } else {
            "within_validity"
        }
    }

    pub fn parse(
        value: serde_json::Value,
        index: u32,
        certificate: bool,
    ) -> Result<Self, InvalidPreview> {
        let page: Self = serde_json::from_value(value).map_err(|_| InvalidPreview)?;
        const KEYS: &[&str] = &[
            "subject",
            "issuer",
            "not_before",
            "not_after",
            "domains",
            "public_key_algorithm",
            "signature_algorithm",
            "sha256",
            "sha1",
            "key_usage",
            "extended_key_usage",
            "version",
            "serial",
            "constraints",
            "extensions",
            "critical_extensions",
            "format",
            "architecture",
            "bitness",
            "byte_order",
            "entry_point",
            "entry_file_offset",
            "file_size",
        ];
        if page.kind != if certificate { "certificate" } else { "binary" }
            || page.index != index
            || page.objects.is_empty()
            || page.objects.len() > 64
            || index as usize >= page.objects.len()
            || page.objects.iter().any(|name| name.len() > 1024)
            || page.fields.len() + page.details.len() > 64
            || page
                .fields
                .iter()
                .chain(&page.details)
                .any(|field| !KEYS.contains(&field.key.as_str()) || field.value.len() > 16384)
            || page.sections.len() > 1024
            || page
                .sections
                .iter()
                .any(|section| section.name.len() > 1024)
        {
            return Err(InvalidPreview);
        }
        if certificate {
            if page
                .not_before
                .zip(page.not_after)
                .is_none_or(|(before, after)| before > after)
                || !page.sections.is_empty()
                || page.size.is_some()
            {
                return Err(InvalidPreview);
            }
        } else {
            let size = page
                .size
                .filter(|size| *size <= 10 * 1024 * 1024)
                .ok_or(InvalidPreview)?;
            if page.sections.iter().any(|section| {
                section
                    .offset
                    .is_some_and(|offset| offset > size || section.size > size - offset)
            }) {
                return Err(InvalidPreview);
            }
        }
        Ok(page)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePage {
    kind: String,
    pub page: u32,
    pub page_count: u32,
    pub tables: Vec<String>,
    pub selected_table: Option<String>,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub row_count: u64,
}

impl TablePage {
    pub fn parse(
        value: serde_json::Value,
        page: u32,
        selected: Option<&str>,
    ) -> Result<Self, InvalidPreview> {
        let data: Self = serde_json::from_value(value).map_err(|_| InvalidPreview)?;
        let unique = data.tables.iter().collect::<std::collections::HashSet<_>>();
        if data.kind != "table"
            || data.page != page
            || data.page_count == 0
            || data.page_count > 100_000
            || page >= data.page_count
            || data.page_count as u64 != data.row_count.div_ceil(50).max(1)
            || data.tables.len() > 256
            || unique.len() != data.tables.len()
            || data.columns.len() > 64
            || data.rows.len() > 50
            || data
                .tables
                .iter()
                .chain(&data.columns)
                .any(|text| text.len() > 1024)
            || data.rows.iter().any(|row| {
                row.len() != data.columns.len()
                    || row.iter().flatten().any(|cell| cell.len() > 4096)
            })
            || data
                .rows
                .iter()
                .flatten()
                .flatten()
                .map(String::len)
                .sum::<usize>()
                > 4 * 1024 * 1024
            || selected.is_some_and(|name| data.selected_table.as_deref() != Some(name))
        {
            return Err(InvalidPreview);
        }
        match &data.selected_table {
            Some(name) if data.tables.contains(name) && !data.columns.is_empty() => {}
            None if data.tables.is_empty()
                && data.columns.is_empty()
                && data.rows.is_empty()
                && data.row_count == 0 => {}
            _ => return Err(InvalidPreview),
        }
        let expected = data.row_count.saturating_sub(u64::from(page) * 50).min(50) as usize;
        if data.rows.len() != expected {
            return Err(InvalidPreview);
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inspection_payload_bounds_match_the_selected_object_and_source() {
        let certificate = json!({"kind":"certificate","index":0,"objects":["Example"],"fields":[{"key":"subject","value":"CN=Example"}],"notBefore":100,"notAfter":200});
        let page = InspectionPage::parse(certificate.clone(), 0, true)
            .unwrap_or_else(|_| panic!("valid certificate"));
        assert_eq!(page.fields[0].value, "CN=Example");
        for (now, status) in [
            (99, "not_yet_valid"),
            (100, "within_validity"),
            (200, "within_validity"),
            (201, "expired"),
        ] {
            assert_eq!(page.validity_status(now), status);
        }
        for (key, value) in [
            ("notAfter", json!(99)),
            ("notBefore", json!(null)),
            ("index", json!(1)),
            ("size", json!(100)),
            ("fields", json!([{"key":"private_key","value":"rejected"}])),
        ] {
            let mut invalid = certificate.clone();
            invalid[key] = value;
            assert!(InspectionPage::parse(invalid, 0, true).is_err(), "{key}");
        }
        let binary = json!({"kind":"binary","index":0,"objects":["X86_64"],"fields":[{"key":"format","value":"ELF"}],"size":512,"sections":[{"name":".text","offset":256,"size":256,"address":4194304},{"name":".bss","offset":null,"size":4096,"address":4194560}]});
        let page = InspectionPage::parse(binary.clone(), 0, false)
            .unwrap_or_else(|_| panic!("valid binary"));
        assert_eq!(page.sections[0].offset, Some(256));
        assert_eq!(page.sections[1].name, ".bss");
        for offset in [257, u64::MAX] {
            let mut invalid = binary.clone();
            invalid["sections"][0]["offset"] = json!(offset);
            assert!(InspectionPage::parse(invalid, 0, false).is_err());
        }
    }

    #[test]
    fn table_preview_validates_plugin_rows_and_requested_table() {
        let value = json!({"kind":"table","page":0,"pageCount":1,"tables":["items"],"selectedTable":"items","columns":["id","name"],"rows":[["42",null]],"rowCount":1});
        let page = TablePage::parse(value.clone(), 0, Some("items"))
            .unwrap_or_else(|_| panic!("valid page"));
        assert_eq!(page.columns, ["id", "name"]);
        assert_eq!(page.rows, vec![vec![Some("42".into()), None]]);
        for (key, invalid) in [
            ("rows", json!([["42"]])),
            ("rows", json!([["42", "a".repeat(4097)]])),
            ("rowCount", json!(51)),
            ("tables", json!(["items", "items"])),
            ("selectedTable", json!("different")),
            ("page", json!(1)),
        ] {
            let mut malformed = value.clone();
            malformed[key] = invalid;
            assert!(
                TablePage::parse(malformed, 0, Some("items")).is_err(),
                "{key}"
            );
        }
    }
}
