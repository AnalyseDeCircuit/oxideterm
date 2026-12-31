// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SqliteDatabase, SqliteTableStructure, ddl::ident, query::qualified, search::literal};
use anyhow::{Result, ensure};
use rusqlite::{TransactionBehavior, params_from_iter, types::Value};
use std::{collections::HashSet, sync::atomic::Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MockPreset {
    Auto,
    AutoIncrement,
    FullName,
    Email,
    Phone,
    Url,
    Uuid,
    IpAddress,
    Timestamp,
    Date,
    Bool,
    Integer,
    Float,
    Price,
    LuhnCard,
    ShortText,
    JsonObject,
    Null,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MockColumnRule {
    pub column_name: String,
    pub preset: MockPreset,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MockGenerationSpec {
    pub table: String,
    pub row_count: usize,
    pub seed: u64,
    pub rules: Vec<MockColumnRule>,
}

fn infer(name: &str, ty: &str) -> MockPreset {
    use MockPreset::*;
    let n = name.to_ascii_lowercase();
    let ty = ty.to_ascii_uppercase();
    if n.contains("uuid") || ty.contains("UUID") {
        Uuid
    } else if n.contains("email") || n.contains("e_mail") {
        Email
    } else if n.contains("phone") || n.contains("mobile") {
        Phone
    } else if n.contains("card") {
        LuhnCard
    } else if n.contains("url") || n.contains("website") {
        Url
    } else if n == "ip" || n.contains("ip_address") || n.ends_with("_ip") {
        IpAddress
    } else if ty.contains("BOOL")
        || n.starts_with("is_")
        || n.starts_with("has_")
        || matches!(n.as_str(), "active" | "enabled")
    {
        Bool
    } else if n.ends_with("_at") || n.contains("timestamp") || ty.contains("TIME") {
        Timestamp
    } else if n.contains("date") || n.contains("birth") || ty.contains("DATE") {
        Date
    } else if n.contains("price") || n.contains("amount") || n.contains("cost") {
        Price
    } else if ty.contains("JSON") || n.contains("json") || matches!(n.as_str(), "metadata" | "meta")
    {
        JsonObject
    } else if ty.contains("INT") {
        Integer
    } else if ["REAL", "FLOAT", "DOUBLE", "DEC", "NUM"]
        .iter()
        .any(|kind| ty.contains(kind))
    {
        Float
    } else if n.ends_with("name") {
        FullName
    } else {
        ShortText
    }
}

pub fn infer_mock_rules(structure: &SqliteTableStructure) -> Vec<MockColumnRule> {
    structure
        .columns
        .iter()
        .filter(|c| !c.generated)
        .map(|c| {
            let preset = if c.primary_key > 0
                && structure.key_columns.len() == 1
                && c.data_type.eq_ignore_ascii_case("INTEGER")
                && structure.rowid_alias.is_some()
                && !structure.indexes.iter().any(|i| i.origin == "pk")
            {
                MockPreset::AutoIncrement
            } else {
                infer(&c.name, &c.data_type)
            };
            MockColumnRule {
                column_name: c.name.clone(),
                preset,
            }
        })
        .collect()
}

struct Generator(u64);
impl Generator {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x6a09_e667_f3bc_c909
        } else {
            seed
        })
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick(&mut self, options: &[&'static str]) -> &'static str {
        options[self.next() as usize % options.len()]
    }
    fn card(&mut self) -> String {
        let mut card = String::from("4");
        let mut sum = 8;
        for i in 1..15 {
            let digit = (self.next() % 10) as u8;
            card.push(char::from(b'0' + digit));
            let weighted = if i % 2 == 0 { digit * 2 } else { digit };
            sum += if weighted >= 10 {
                weighted - 9
            } else {
                weighted
            };
        }
        card.push(char::from(b'0' + (10 - sum % 10) % 10));
        card
    }
    fn value(&mut self, rule: &MockColumnRule, row: usize) -> Value {
        use MockPreset::*;
        let preset = if rule.preset == Auto {
            infer(&rule.column_name, "")
        } else {
            rule.preset
        };
        Value::Text(match preset {
            Null | AutoIncrement => return Value::Null,
            Integer => return Value::Integer((self.next() % 100_000) as i64),
            Bool => return Value::Integer((self.next() & 1) as i64),
            Float => return Value::Real((self.next() % 1_000_000) as f64 / 1000.),
            Price => return Value::Real((1 + self.next() % 99_999) as f64 / 100.),
            FullName | Email => {
                let first = self.pick(&[
                    "Nora", "Kai", "Priya", "Hana", "Mateo", "Owen", "Amara", "Lin",
                ]);
                let last = self.pick(&[
                    "Park", "Rivera", "Murphy", "Wang", "Bennett", "Singh", "Chen", "Ito",
                ]);
                if preset == FullName {
                    format!("{first} {last}")
                } else {
                    let domain = self.pick(&["example.org", "example.net", "example.com"]);
                    format!("{first}.{last}{row}@{domain}").to_ascii_lowercase()
                }
            }
            Phone => format!(
                "+1-{}-555-01{:02}",
                self.pick(&["212", "415", "617", "312"]),
                self.next() % 100
            ),
            Url => format!(
                "https://www.example.org/items/{row}-{:04}",
                self.next() % 10000
            ),
            IpAddress => format!("192.0.2.{}", self.next() % 254 + 1),
            Uuid => {
                let mut bits = (u128::from(self.next()) << 64) | u128::from(self.next());
                bits = (bits & !((15_u128 << 76) | (3_u128 << 62))) | (4 << 76) | (2 << 62);
                let hex = format!("{bits:032x}");
                format!(
                    "{}-{}-{}-{}-{}",
                    &hex[..8],
                    &hex[8..12],
                    &hex[12..16],
                    &hex[16..20],
                    &hex[20..]
                )
            }
            Timestamp | Date => {
                let date = format!(
                    "{}-{:02}-{:02}",
                    2020 + self.next() % 6,
                    1 + self.next() % 12,
                    1 + self.next() % 28
                );
                if preset == Date {
                    date
                } else {
                    format!(
                        "{date}T{:02}:{:02}:{:02}Z",
                        self.next() % 24,
                        self.next() % 60,
                        self.next() % 60
                    )
                }
            }
            LuhnCard => self.card(),
            JsonObject => format!(
                r#"{{"id":{row},"active":{}}}"#,
                self.next().is_multiple_of(2)
            ),
            Auto | ShortText => format!(
                "{} {} {row}",
                self.pick(&["Blue", "Silver", "Quiet", "Golden"]),
                self.pick(&["Harbor", "Ridge", "Grove", "Field"])
            ),
        })
    }
}

fn plan(spec: &MockGenerationSpec) -> Result<(String, Vec<&MockColumnRule>)> {
    ensure!(spec.row_count <= 10_000, "sqlite.work.limit");
    ident(&spec.table)?;
    let mut seen = HashSet::new();
    let mut columns = Vec::new();
    let mut rules = Vec::new();
    for rule in &spec.rules {
        ensure!(
            seen.insert(rule.column_name.to_ascii_lowercase()),
            "sqlite.work.conflict"
        );
        let col = ident(&rule.column_name)?;
        if rule.preset != MockPreset::AutoIncrement {
            columns.push(col);
            rules.push(rule);
        }
    }
    let table = qualified(&spec.table);
    let sql = if columns.is_empty() {
        format!("INSERT INTO {table} DEFAULT VALUES")
    } else {
        format!("INSERT INTO {table} ({}) VALUES", columns.join(", "))
    };
    Ok((sql, rules))
}

pub fn preview_mock_insert_sql(spec: &MockGenerationSpec, preview_rows: usize) -> Result<String> {
    use std::fmt::Write;
    let (sql, rules) = plan(spec)?;
    let mut rng = Generator::new(spec.seed);
    let mut out = String::new();
    for i in 1..=spec.row_count.min(preview_rows) {
        out.push_str(&sql);
        if !rules.is_empty() {
            let values = rules
                .iter()
                .map(|r| literal((&rng.value(r, i)).into()))
                .collect::<Vec<_>>();
            let _ = write!(out, " ({})", values.join(", "));
        }
        out.push_str(";\n");
    }
    Ok(out)
}

impl SqliteDatabase {
    pub fn insert_mock_rows(&mut self, spec: &MockGenerationSpec) -> Result<usize> {
        self.require_idle_writer()?;
        let (mut sql, rules) = plan(spec)?;
        let structure = self.table_structure(&spec.table)?;
        ensure!(
            !structure.is_view
                && spec.rules.iter().all(|r| structure
                    .columns
                    .iter()
                    .any(|c| !c.generated && c.name.eq_ignore_ascii_case(&r.column_name))),
            "sqlite.work.conflict"
        );
        if !rules.is_empty() {
            sql.push_str(&format!(" ({})", vec!["?"; rules.len()].join(", ")));
        }
        let mut rng = Generator::new(spec.seed);
        let cancel = self.cancel.clone();
        let tx = self
            .conn_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut insert = tx.prepare(&sql)?;
        for i in 1..=spec.row_count {
            ensure!(!cancel.load(Ordering::Acquire), "sqlite.work.stopped");
            let values = rules.iter().map(|r| rng.value(r, i));
            ensure!(
                insert.execute(params_from_iter(values))? == 1,
                "sqlite.work.conflict"
            );
        }
        drop(insert);
        ensure!(!cancel.load(Ordering::Acquire), "sqlite.work.stopped");
        tx.commit()?;
        self.invalidate();
        Ok(spec.row_count)
    }
}
