// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SqliteValue, quote_sqlite_ident};
use anyhow::{Result, ensure};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlParamKind {
    Named,
    PositionalNumber,
    PositionalQuestion,
    Template,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlParamSpec {
    pub token: String,
    pub name: String,
    pub kind: SqlParamKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Word,
    Quoted,
    Comment,
    Param(SqlParamKind),
    Symbol,
}

#[derive(Clone, Copy)]
pub(crate) struct Token<'a> {
    pub start: usize,
    pub text: &'a str,
    pub kind: Kind,
}

impl Token<'_> {
    pub(crate) fn is(self, word: &str) -> bool {
        self.kind == Kind::Word && self.text.eq_ignore_ascii_case(word)
    }
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 128
}

// Every consumer sees the same quote and comment boundaries. Offsets are UTF-8
// byte offsets so substitutions can splice the untouched source verbatim.
pub(crate) fn tokens(sql: &str) -> impl Iterator<Item = Token<'_>> {
    let bytes = sql.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let start = i;
        let c = *bytes.get(i)?;
        i += 1;
        let kind = match c {
            b'-' if bytes.get(i) == Some(&b'-') => {
                i += memchr::memchr(b'\n', &bytes[i..]).unwrap_or(bytes.len() - i);
                Kind::Comment
            }
            b'/' if bytes.get(i) == Some(&b'*') => {
                i += 1;
                i += memchr::memmem::find(&bytes[i..], b"*/").map_or(bytes.len() - i, |n| n + 2);
                Kind::Comment
            }
            b'\'' | b'"' | b'`' | b'[' => {
                let close = if c == b'[' { b']' } else { c };
                while i < bytes.len() {
                    let Some(at) = memchr::memchr(close, &bytes[i..]) else {
                        i = bytes.len();
                        break;
                    };
                    i += at + 1;
                    if close == b']' || bytes.get(i) != Some(&close) {
                        break;
                    }
                    i += 1;
                }
                Kind::Quoted
            }
            b':' | b'$' | b'@' if bytes.get(i).is_some_and(|b| word_byte(*b)) => {
                while i < bytes.len() && word_byte(bytes[i]) {
                    i += 1;
                }
                Kind::Param(
                    if c == b'$' && bytes[start + 1..i].iter().all(u8::is_ascii_digit) {
                        SqlParamKind::PositionalNumber
                    } else {
                        SqlParamKind::Named
                    },
                )
            }
            b'?' => {
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                Kind::Param(if i == start + 1 {
                    SqlParamKind::PositionalQuestion
                } else {
                    SqlParamKind::PositionalNumber
                })
            }
            b'{' if bytes.get(i) == Some(&b'{') => {
                let mut end = i + 1;
                while bytes
                    .get(end)
                    .is_some_and(|b| word_byte(*b) || b.is_ascii_whitespace())
                {
                    end += 1;
                }
                let name = sql[i + 1..end].trim();
                if !name.is_empty() && name.bytes().all(word_byte) && sql[end..].starts_with("}}") {
                    i = end + 2;
                    Kind::Param(SqlParamKind::Template)
                } else {
                    Kind::Symbol
                }
            }
            _ if word_byte(c) => {
                while i < bytes.len() && word_byte(bytes[i]) {
                    i += 1;
                }
                Kind::Word
            }
            _ => Kind::Symbol,
        };
        Some(Token {
            start,
            text: &sql[start..i],
            kind,
        })
    })
}

pub(crate) fn statement_slices(sql: &str) -> impl Iterator<Item = &str> {
    scan_statements(sql, |_: &mut (), _| {}).map(|(stmt, _)| stmt)
}

fn scan_statements<'a: 'v, 'v, T: Default + 'v>(
    sql: &'a str,
    mut visit: impl FnMut(&mut T, Token<'a>) + 'v,
) -> impl Iterator<Item = (&'a str, T)> + 'v {
    let mut iter = tokens(sql).filter(|t| t.kind != Kind::Comment);
    let mut start = 0;
    std::iter::from_fn(move || {
        let mut state = T::default();
        let mut first = true;
        let mut create = false;
        let mut trigger = false;
        let mut body = false;
        let mut after_separator = false;
        for t in iter.by_ref() {
            if t.text == ";" {
                if body {
                    after_separator = true;
                    continue;
                }
                let part = sql[start..t.start].trim();
                start = t.start + 1;
                if !first {
                    return Some((part, state));
                }
                continue;
            }
            visit(&mut state, t);
            if first {
                create = t.is("CREATE");
                first = false;
            } else if create && !t.is("TEMP") && !t.is("TEMPORARY") {
                trigger = t.is("TRIGGER");
                create = false;
            } else if trigger && t.is("BEGIN") {
                body = true;
                trigger = false;
            } else if after_separator && t.is("END") {
                // CASE ... END never starts a statement in a trigger body.
                body = false;
            }
            after_separator = false;
        }
        (!first).then(|| (sql[start..].trim(), state))
    })
}

pub fn split_sql_statements(sql: &str) -> Vec<String> {
    statement_slices(sql).map(str::to_owned).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlRiskLevel {
    Safe,
    Caution,
    Destructive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlRiskFinding {
    pub level: SqlRiskLevel,
    pub statement_preview: String,
    pub reason_key: &'static str,
}

#[derive(Default)]
enum Verb {
    #[default]
    Start,
    With,
    Delete,
    Update,
    Alter,
    AlterTable,
    Finding(SqlRiskLevel, &'static str),
    Other,
}

#[derive(Default)]
struct StatementRisk {
    depth: usize,
    verb: Verb,
}

impl StatementRisk {
    fn observe(&mut self, token: Token<'_>) {
        use SqlRiskLevel::*;
        use Verb::*;
        match token.text {
            "(" => self.depth += 1,
            ")" => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
        if self.depth != 0 || token.kind != Kind::Word {
            return;
        }
        self.verb = match self.verb {
            Start if token.is("WITH") => With,
            Start if token.is("DROP") => Finding(Destructive, "sqlite.risk.drop"),
            Start if token.is("TRUNCATE") => Finding(Destructive, "sqlite.risk.truncate"),
            Start if token.is("ALTER") => Alter,
            Start | With if token.is("UPDATE") => Update,
            Start | With if token.is("DELETE") => Delete,
            With if !token.is("SELECT") && !token.is("INSERT") && !token.is("REPLACE") => With,
            Start | With => Other,
            Alter if token.is("TABLE") => AlterTable,
            Alter => Other,
            AlterTable if token.is("DROP") => Finding(Caution, "sqlite.risk.alter_drop"),
            Update | Delete if token.is("WHERE") => Other,
            _ => return,
        };
    }

    fn finding(self, statement: &str) -> Option<SqlRiskFinding> {
        let (level, reason_key) = match self.verb {
            Verb::Finding(level, key) => (level, key),
            Verb::Delete => (SqlRiskLevel::Destructive, "sqlite.risk.delete_no_where"),
            Verb::Update => (SqlRiskLevel::Destructive, "sqlite.risk.update_no_where"),
            _ => return None,
        };
        Some(SqlRiskFinding {
            level,
            reason_key,
            statement_preview: statement.chars().take(160).collect(),
        })
    }
}

pub fn classify_sql_risk(sql: &str) -> Vec<SqlRiskFinding> {
    scan_statements(sql, StatementRisk::observe)
        .filter_map(|(stmt, risk)| risk.finding(stmt))
        .collect()
}

fn param_spec(t: Token<'_>, kind: SqlParamKind, question: &mut usize) -> SqlParamSpec {
    let name = match kind {
        SqlParamKind::Template => t.text[2..t.text.len() - 2].trim().to_owned(),
        SqlParamKind::PositionalQuestion => {
            *question += 1;
            format!("?{question}")
        }
        _ => t.text[1..].to_owned(),
    };
    SqlParamSpec {
        kind,
        name,
        token: t.text.to_owned(),
    }
}

// Keep byte offsets bound to their original, immutable SQL until the dialog
// is submitted. Changing parameter values never requires retokenizing it.
pub struct ParsedSql {
    source: String,
    params: Vec<SqlParamSpec>,
    occurrences: Vec<(usize, usize)>,
}

impl ParsedSql {
    pub fn params(&self) -> &[SqlParamSpec] {
        &self.params
    }
    pub fn into_source(self) -> String {
        self.source
    }
    pub fn substitute(&self, values: &HashMap<String, SqliteValue>) -> Result<String> {
        render_params(&self.source, &self.params, &self.occurrences, values)
    }
}

#[derive(Default)]
struct Parameters<'a> {
    named: HashMap<&'a str, usize>,
    question: usize,
    specs: Vec<SqlParamSpec>,
}

impl<'a> Parameters<'a> {
    fn add(&mut self, t: Token<'a>) -> Option<usize> {
        let Kind::Param(kind) = t.kind else {
            return None;
        };
        let next = self.specs.len();
        if kind != SqlParamKind::PositionalQuestion {
            let slot = *self.named.entry(t.text).or_insert(next);
            if slot != next {
                return Some(slot);
            }
        }
        self.specs.push(param_spec(t, kind, &mut self.question));
        Some(next)
    }
}

// Substituted SQL must still be checked before execution.
pub fn analyze_sql(source: String) -> (ParsedSql, Vec<SqlRiskFinding>) {
    let mut parameters = Parameters::default();
    let mut occurrences = Vec::new();
    let mut findings = Vec::new();
    for (stmt, risk) in scan_statements(&source, |risk: &mut StatementRisk, t| {
        if let Some(slot) = parameters.add(t) {
            occurrences.push((t.start, slot));
        }
        risk.observe(t);
    }) {
        if let Some(finding) = risk.finding(stmt) {
            findings.push(finding);
        }
    }
    let params = parameters.specs;
    (
        ParsedSql {
            source,
            params,
            occurrences,
        },
        findings,
    )
}

/// Repeated tokens share one prompt. Anonymous placeholders use ?1, ?2, ...
/// independently of numbered $ parameters.
pub fn extract_sql_params(sql: &str) -> Vec<SqlParamSpec> {
    let mut parameters = Parameters::default();
    for t in tokens(sql) {
        parameters.add(t);
    }
    parameters.specs
}

pub fn substitute_sql_params(sql: &str, values: &HashMap<String, SqliteValue>) -> Result<String> {
    let mut parameters = Parameters::default();
    let occurrences = tokens(sql)
        .filter_map(|t| parameters.add(t).map(|i| (t.start, i)))
        .collect::<Vec<_>>();
    render_params(sql, &parameters.specs, &occurrences, values)
}

fn render_params(
    sql: &str,
    params: &[SqlParamSpec],
    occurrences: &[(usize, usize)],
    values: &HashMap<String, SqliteValue>,
) -> Result<String> {
    let mut literals = Vec::with_capacity(params.len());
    for spec in params {
        let value = values
            .get(&spec.name)
            .or_else(|| values.get(&spec.token))
            .ok_or_else(|| anyhow::anyhow!("Missing SQL parameter: {}", spec.name))?;
        ensure!(
            !matches!(value, SqliteValue::Deferred { .. }),
            "sqlite.work.limit"
        );
        literals.push(match value {
            SqliteValue::Real(n) if n.is_finite() => format!("{n:?}"),
            _ => value.predicate_literal(),
        });
    }
    let mut out = String::with_capacity(sql.len());
    let mut start = 0;
    for &(offset, slot) in occurrences {
        out.push_str(&sql[start..offset]);
        let literal = &literals[slot];
        // An adjacent minus and negative literal must not become a line comment.
        if out.ends_with('-') && literal.starts_with('-') {
            out.push(' ');
        }
        out.push_str(literal);
        start = offset + params[slot].token.len();
    }
    out.push_str(&sql[start..]);
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOp {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    Like,
    NotLike,
    In,
    IsNull,
    IsNotNull,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterCombinator {
    And,
    Or,
}

pub fn format_sql(sql: &str) -> String {
    let mut out = String::new();
    let mut previous = String::new();
    let mut end = 0;
    let mut depth = 0usize;
    let mut line_comment = false;
    for t in tokens(sql) {
        let upper = if t.kind == Kind::Word {
            t.text.to_ascii_uppercase()
        } else {
            String::new()
        };
        let word = upper.as_str();
        let prev = previous.as_str();
        let clause = match word {
            "FROM" => prev != "DELETE" && prev != "DISTINCT",
            "JOIN" => !matches!(
                prev,
                "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" | "OUTER" | "NATURAL"
            ),
            "SELECT" | "WHERE" | "GROUP" | "HAVING" | "ORDER" | "LIMIT" | "OFFSET" | "UNION"
            | "INTERSECT" | "EXCEPT" | "INSERT" | "VALUES" | "UPDATE" | "SET" | "DELETE"
            | "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" | "NATURAL" | "WITH" => true,
            _ => false,
        };
        let keyword = clause
            || matches!(
                word,
                "FROM"
                    | "JOIN"
                    | "INTO"
                    | "BY"
                    | "OUTER"
                    | "ON"
                    | "USING"
                    | "AS"
                    | "DISTINCT"
                    | "ALL"
                    | "AND"
                    | "OR"
                    | "NOT"
                    | "LIKE"
                    | "IS"
                    | "IN"
                    | "NULL"
                    | "TRUE"
                    | "FALSE"
                    | "BETWEEN"
                    | "EXISTS"
                    | "ASC"
                    | "DESC"
                    | "CASE"
                    | "WHEN"
                    | "THEN"
                    | "ELSE"
                    | "END"
                    | "RETURNING"
                    | "CONFLICT"
                    | "CREATE"
                    | "VIEW"
                    | "INDEX"
                    | "ALTER"
                    | "TABLE"
                    | "DROP"
                    | "ADD"
                    | "COLUMN"
                    | "RENAME"
                    | "PRIMARY"
                    | "KEY"
                    | "FOREIGN"
                    | "REFERENCES"
                    | "DEFAULT"
                    | "UNIQUE"
                    | "CHECK"
                    | "AUTOINCREMENT"
                    | "WITHOUT"
                    | "ROWID"
                    | "ACTION"
                    | "CASCADE"
                    | "RESTRICT"
                    | "IGNORE"
                    | "ABORT"
                    | "TEMP"
                    | "TEMPORARY"
                    | "EXPLAIN"
                    | "PRAGMA"
                    | "TRANSACTION"
                    | "IMMEDIATE"
                    | "TO"
                    | "DO"
                    | "IF"
                    | "TRIGGER"
                    | "BEGIN"
                    | "COMMIT"
                    | "ROLLBACK"
                    | "RECURSIVE"
                    | "REPLACE"
                    | "CAST"
                    | "COLLATE"
                    | "OVER"
                    | "PARTITION"
                    | "WINDOW"
                    | "FILTER"
                    | "GLOB"
                    | "ESCAPE"
                    | "NULLS"
                    | "FIRST"
                    | "LAST"
            );
        if t.text == ")" {
            depth = depth.saturating_sub(1);
        }
        let continuation =
            matches!(word, "AND" | "OR" | "ON") && prev != "INSERT" && prev != "UPDATE";
        if !out.is_empty() {
            if line_comment || prev == ";" || clause || continuation {
                out.push('\n');
                for _ in 0..depth.min(32) + usize::from(continuation) {
                    out.push_str("  ");
                }
            } else if !matches!(t.text, "," | ";" | ")")
                && prev != "("
                && (t.start > end || prev == ",")
            {
                out.push(' ');
            }
        }
        out.push_str(if keyword { word } else { t.text });
        line_comment = t.kind == Kind::Comment && t.text.starts_with("--");
        end = t.start + t.text.len();
        if t.text == "(" {
            depth += 1;
        }
        if t.kind != Kind::Comment {
            previous = if t.kind == Kind::Word {
                upper
            } else if t.kind == Kind::Symbol {
                t.text.to_owned()
            } else {
                String::new()
            };
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhereFilterRule {
    pub column: String,
    pub op: FilterOp,
    pub value: String,
}

/// Returns the expression for SqliteTableBrowseRequest, without a WHERE prefix.
pub fn build_where_clause(rules: &[WhereFilterRule], combinator: FilterCombinator) -> String {
    use FilterOp::*;
    let literal = crate::model::text_literal;
    rules
        .iter()
        .map(|rule| {
            let col = quote_sqlite_ident(&rule.column);
            let op = match rule.op {
                Eq => "=",
                Ne => "<>",
                Gt => ">",
                Gte => ">=",
                Lt => "<",
                Lte => "<=",
                Like => "LIKE",
                NotLike => "NOT LIKE",
                IsNull => return format!("{col} IS NULL"),
                IsNotNull => return format!("{col} IS NOT NULL"),
                In => {
                    let list = rule
                        .value
                        .split(',')
                        .map(|s| literal(s.trim()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    return format!("{col} IN ({list})");
                }
            };
            format!("{col} {op} {}", literal(&rule.value))
        })
        .collect::<Vec<_>>()
        .join(match combinator {
            FilterCombinator::And => " AND ",
            FilterCombinator::Or => " OR ",
        })
}
