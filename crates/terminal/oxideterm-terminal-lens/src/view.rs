use serde::{Deserialize, Serialize};

pub const MAX_LENS_ROWS: usize = 5000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LensTone {
    #[default]
    Default,
    Muted,
    Accent,
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColumnAlign {
    #[default]
    Left,
    Right,
    Center,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathTarget {
    pub path: String,
    pub line: Option<u32>,
    pub col: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSpan {
    pub text: String,
    pub tone: LensTone,
    pub bold: bool,
    pub mono: bool,
    pub target: Option<PathTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryBadge {
    pub label: String,
    pub tone: LensTone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LensColumn {
    pub id: String,
    pub label: String,
    pub align: ColumnAlign,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LensCell {
    Text(String),
    Badge {
        label: String,
        tone: LensTone,
    },
    Spans(Vec<TextSpan>),
    Path {
        display: String,
        target: Option<PathTarget>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LensTable {
    pub columns: Vec<LensColumn>,
    pub rows: Vec<Vec<LensCell>>,
    pub truncated_rows: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValueEntry {
    pub key: String,
    pub value: String,
    pub tone: LensTone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValueSection {
    pub title: Option<String>,
    pub entries: Vec<KeyValueEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusItem {
    pub badge: String,
    pub tone: LensTone,
    pub title: String,
    pub detail: Option<String>,
    pub target: Option<PathTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusSection {
    pub title: Option<String>,
    pub items: Vec<StatusItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LensNode {
    Table(LensTable),
    KeyValue(Vec<KeyValueSection>),
    StatusList(Vec<StatusSection>),
    Text(Vec<TextSpan>),
    Stack(Vec<LensNode>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LensDocument {
    pub lens_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub summary: Vec<SummaryBadge>,
    pub body: LensNode,
    pub exit_status: Option<i32>,
}
