// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SqliteColumnInfo, SqliteTableStructure, er::relationships, xml};
use std::{collections::HashSet, fmt::Write, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodegenTarget {
    Markdown,
    Html,
    Dbml,
    TypeScript,
    Go,
    Rust,
    Python,
    Java,
    Prisma,
    Sql,
}

use CodegenTarget::*;

impl CodegenTarget {
    pub const ALL: &'static [Self] = &[
        Markdown, Html, Dbml, TypeScript, Go, Rust, Python, Java, Prisma, Sql,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Markdown => "Markdown",
            Html => "HTML",
            Dbml => "DBML",
            TypeScript => "TypeScript",
            Go => "Go",
            Rust => "Rust",
            Python => "Python",
            Java => "Java",
            Prisma => "Prisma",
            Sql => "SQL",
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Markdown => "md",
            Html => "html",
            Dbml => "dbml",
            TypeScript => "ts",
            Go => "go",
            Rust => "rs",
            Python => "py",
            Java => "java",
            Prisma => "prisma",
            Sql => "sql",
        }
    }
}

fn annotation(c: &SqliteColumnInfo) -> String {
    let mut parts = Vec::new();
    if c.primary_key > 0 {
        parts.push("PK".into())
    }
    if c.not_null {
        parts.push("NOT NULL".into())
    }
    if let Some(fk) = &c.foreign_key {
        parts.push(format!("FK → {}", fk.trim_end_matches('.')))
    }
    if let Some(d) = &c.default_value {
        parts.push(format!("DEFAULT {d}"))
    }
    if c.generated {
        parts.push("GENERATED".into())
    }
    parts
        .join(", ")
        .replace(['\n', '\r', '\u{2028}', '\u{2029}'], " ")
        .replace('\\', "／")
}

fn markdown(s: &str) -> String {
    xml(s)
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ")
}

fn dictionary(out: &mut String, t: &SqliteTableStructure, html: bool) {
    if html {
        let _ = writeln!(
            out,
            "<h2>{}</h2><table><thead><tr><th>Column</th><th>Type</th><th>Constraints</th></tr></thead><tbody>",
            xml(&t.name)
        );
    } else {
        let _ = writeln!(
            out,
            "## {}\n\n| Column | Type | Constraints |\n| --- | --- | --- |",
            markdown(&t.name)
        );
    }
    for c in &t.columns {
        let notes = annotation(c);
        if html {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                xml(&c.name),
                xml(&c.data_type),
                xml(&notes)
            );
        } else {
            let _ = writeln!(
                out,
                "| {} | {} | {} |",
                markdown(&c.name),
                markdown(&c.data_type),
                markdown(&notes)
            );
        }
    }
    if html {
        out.push_str("</tbody></table>\n")
    }
}

fn quoted(s: &str) -> String {
    serde_json::to_string(s).expect("strings are JSON encodable")
}

fn dbml_field(table: &str, columns: &[String]) -> String {
    let name = quoted(table);
    if columns.len() == 1 {
        format!("{name}.{}", quoted(&columns[0]))
    } else {
        format!(
            "{name}.({})",
            columns
                .iter()
                .map(|s| quoted(s))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn dbml(out: &mut String, t: &SqliteTableStructure) {
    let _ = writeln!(out, "Table {} {{", quoted(&t.name));
    for c in &t.columns {
        let mut options = Vec::new();
        if c.primary_key > 0 && t.key_columns.len() == 1 {
            options.push("pk".into())
        }
        if c.not_null {
            options.push("not null".into())
        }
        if let Some(default) = &c.default_value {
            options.push(format!("default: `{}`", default.replace('`', "\\`")));
        }
        let ty = if c.data_type.is_empty() {
            "blob".to_owned()
        } else if c
            .data_type
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            c.data_type.clone()
        } else {
            quoted(&c.data_type)
        };
        let _ = write!(out, "  {} {ty}", quoted(&c.name));
        if !options.is_empty() {
            let _ = write!(out, " [{}]", options.join(", "));
        }
        out.push('\n');
    }
    if t.key_columns.len() > 1 {
        let _ = writeln!(
            out,
            "  indexes {{\n    ({}) [pk]\n  }}",
            t.key_columns
                .iter()
                .map(|c| quoted(c))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    out.push_str("}\n");
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
    })
}

fn identifier(raw: &str, target: CodegenTarget, model: bool, used: &mut HashSet<String>) -> String {
    let mut words = String::new();
    let mut lower = false;
    for ch in raw.chars() {
        if !ch.is_ascii_alphanumeric() {
            words.push(' ');
        } else {
            if lower && ch.is_ascii_uppercase() {
                words.push(' ')
            }
            words.push(ch.to_ascii_lowercase());
        }
        lower = ch.is_ascii_lowercase();
    }
    let words: Vec<_> = words.split_whitespace().collect();
    let pascal = model || target == Go;
    let snake = !model && matches!(target, Rust | Python);
    let mut base = if snake {
        words.join("_")
    } else {
        words
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if i == 0 && !pascal {
                    s.to_string()
                } else {
                    capitalize(s)
                }
            })
            .collect::<String>()
    };
    if !base.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        base.insert_str(
            0,
            if model {
                "Model"
            } else if pascal {
                "Field"
            } else {
                "field"
            },
        );
    }
    const RESERVED: &str = "abstract and as assert async await become boolean box break byte case \
        catch char class const continue crate def default del do double dyn elif else enum except \
        extends extern false final finally float fn for from gen global if impl implements import in \
        instanceof int interface is lambda let long loop macro match mod move mut native new nonlocal \
        not null or override package pass priv private protected pub public raise ref return self \
        short static strictfp struct super switch synchronized this throw throws trait transient true \
        try type typeof union unsafe unsized use var virtual void volatile where while with yield \
        Self String Option Vec Int Float Bytes Boolean DateTime Object None True False";
    if RESERVED.split_whitespace().any(|s| s == base) {
        base.push_str(if model {
            "Model"
        } else if snake {
            "_value"
        } else {
            "Value"
        });
    }
    let mut name = base.clone();
    let mut suffix = 2;
    while !used.insert(name.clone()) {
        name = format!("{base}{suffix}");
        suffix += 1;
    }
    name
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Scalar {
    Integer,
    Float,
    Bool,
    Bytes,
    Text,
}
fn scalar(c: &SqliteColumnInfo) -> Scalar {
    let ty = c.data_type.to_ascii_uppercase();
    if ty.contains("BOOL") {
        Scalar::Bool
    } else if ty.contains("INT") {
        Scalar::Integer
    } else if ["FLOAT", "REAL", "DOUBLE", "NUMERIC", "DECIMAL"]
        .iter()
        .any(|s| ty.contains(s))
    {
        Scalar::Float
    } else if ty.contains("BLOB") || ty.is_empty() {
        Scalar::Bytes
    } else {
        Scalar::Text
    }
}

fn field_type(target: CodegenTarget, c: &SqliteColumnInfo) -> String {
    let optional = !c.not_null && c.primary_key == 0;
    let types = match target {
        Rust => ["i64", "f64", "bool", "Vec<u8>", "String"],
        Go => ["int64", "float64", "bool", "[]byte", "string"],
        TypeScript => ["number", "number", "boolean", "Uint8Array", "string"],
        Python => ["int", "float", "bool", "bytes", "str"],
        Java if optional => ["Long", "Double", "Boolean", "byte[]", "String"],
        Java => ["long", "double", "boolean", "byte[]", "String"],
        Prisma => ["Int", "Float", "Boolean", "Bytes", "String"],
        _ => unreachable!(),
    };
    let ty = types[scalar(c) as usize];
    if !optional {
        return ty.into();
    }
    match target {
        Rust => format!("Option<{ty}>"),
        Go if ty != "[]byte" => format!("*{ty}"),
        TypeScript => format!("{ty} | null"),
        Python => format!("{ty} | None"),
        Prisma => format!("{ty}?"),
        _ => ty.into(),
    }
}

fn prisma_default(c: &SqliteColumnInfo) -> Option<String> {
    let d = c.default_value.as_deref()?.trim();
    if d.eq_ignore_ascii_case("NULL") {
        return None;
    }
    Some(match scalar(c) {
        Scalar::Text if d.len() >= 2 && d.starts_with('\'') && d.ends_with('\'') => {
            quoted(&d[1..d.len() - 1].replace("''", "'"))
        }
        Scalar::Bool if matches!(d, "1" | "0") => (d == "1").to_string(),
        Scalar::Integer if d.parse::<i32>().is_ok() => d.into(),
        Scalar::Float if d.parse::<f64>().is_ok_and(f64::is_finite) => d.into(),
        _ => format!("dbgenerated({})", quoted(d)),
    })
}

fn model(out: &mut String, target: CodegenTarget, t: &SqliteTableStructure, name: &str) {
    let header = match target {
        Rust => format!("#[derive(Clone, Debug)]\npub struct {name} {{"),
        Go => format!("type {name} struct {{"),
        TypeScript => format!("export interface {name} {{"),
        Python => format!("@dataclass\nclass {name}:"),
        Java => format!("class {name} {{"),
        Prisma => format!("model {name} {{"),
        _ => unreachable!(),
    };
    let _ = writeln!(out, "{header}");
    let mut used = HashSet::new();
    let mut keys = Vec::new();
    for c in &t.columns {
        let field = identifier(&c.name, target, false, &mut used);
        let ty = field_type(target, c);
        let notes = annotation(c);
        if !notes.is_empty() {
            let _ = writeln!(
                out,
                "    {} {notes}",
                if target == Python { "#" } else { "//" }
            );
        }
        let line = match target {
            Rust => format!("pub {field}: {ty},"),
            Go => format!("{field} {ty}"),
            Java => format!("public {ty} {field};"),
            TypeScript => format!("{field}: {ty};"),
            Python => format!("{field}: {ty}"),
            Prisma => {
                let mut s = format!("{field} {ty}");
                if c.primary_key > 0 {
                    keys.push((c.primary_key, field.clone()));
                    if t.key_columns.len() == 1 {
                        s.push_str(" @id");
                        if t.rowid_alias.is_some()
                            && c.data_type.eq_ignore_ascii_case("INTEGER")
                            && c.default_value.is_none()
                            && !t.indexes.iter().any(|i| i.origin == "pk")
                        {
                            s.push_str(" @default(autoincrement())");
                        }
                    }
                }
                if let Some(d) = prisma_default(c) {
                    let _ = write!(s, " @default({d})");
                }
                if c.name != field {
                    let _ = write!(s, " @map({})", quoted(&c.name));
                }
                s
            }
            _ => unreachable!(),
        };
        let _ = writeln!(out, "    {line}");
    }
    if target == Prisma {
        keys.sort_by_key(|k| k.0);
        if keys.len() > 1 {
            let _ = writeln!(
                out,
                "    @@id([{}])",
                keys.into_iter().map(|k| k.1).collect::<Vec<_>>().join(", ")
            );
        } else if keys.is_empty() {
            out.push_str("    @@ignore\n")
        }
        if name != t.name {
            let _ = writeln!(out, "    @@map({})", quoted(&t.name));
        }
    }
    if target != Python {
        out.push_str("}\n")
    }
}

pub fn generate_schema_code(
    target: CodegenTarget,
    structures: &[Arc<SqliteTableStructure>],
) -> String {
    let mut out = String::from(match target {
        Html => {
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>SQLite</title><style>body{font:15px system-ui;color:#172b44;margin:3rem}table{border-collapse:collapse}th,td{text-align:left;border-bottom:1px solid #cdd6e2;padding:.6rem 1rem}th{background:#edf3fa}</style></head><body>\n"
        }
        Python => "from dataclasses import dataclass\n\n",
        Go => "package models\n\n",
        _ => "",
    });
    let mut used = HashSet::new();
    for t in structures {
        match target {
            Markdown | Html => dictionary(&mut out, t, target == Html),
            Sql => {
                for ddl in std::iter::once(t.ddl.as_str())
                    .chain(t.indexes.iter().filter_map(|i| i.ddl.as_deref()))
                {
                    let _ = writeln!(out, "{};", ddl.trim_end().trim_end_matches(';'));
                }
            }
            Dbml => dbml(&mut out, t),
            _ => model(
                &mut out,
                target,
                t,
                &identifier(&t.name, target, true, &mut used),
            ),
        }
        out.push('\n');
    }
    if target == Html {
        out.push_str("</body></html>\n")
    }
    if target == Dbml {
        let edges = relationships(structures);
        let mut edges = edges.as_slice();
        for t in structures {
            for group in t.foreign_keys.chunk_by(|a, b| a.id == b.id) {
                let (fk, tail) = edges.split_at(group.len());
                edges = tail;
                if fk.iter().any(|e| e.to_column.is_empty()) {
                    continue;
                }
                let from = fk.iter().map(|e| e.from_column.clone()).collect::<Vec<_>>();
                let to = fk.iter().map(|e| e.to_column.clone()).collect::<Vec<_>>();
                let _ = writeln!(
                    out,
                    "Ref: {} > {}",
                    dbml_field(&t.name, &from),
                    dbml_field(&fk[0].to_table, &to)
                );
            }
        }
    }
    out
}
