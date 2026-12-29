use gpui::SharedString;
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataGridAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DataGridCellKind {
    Null,
    Bool,
    Int,
    Float,
    Decimal,
    Text,
    Json,
    Binary,
    Timestamp,
}

impl DataGridCellKind {
    pub fn is_numeric(self) -> bool {
        matches!(self, Self::Int | Self::Float | Self::Decimal)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataGridCell {
    pub kind: DataGridCellKind,
    pub display: SharedString,
    pub raw: Option<SharedString>,
}

impl DataGridCell {
    pub fn from_json(value: &Value) -> Self {
        use DataGridCellKind::*;
        match value {
            Value::Null => Self {
                kind: Null,
                display: "NULL".into(),
                raw: None,
            },
            Value::Bool(b) => Self::new(Bool, if *b { "true" } else { "false" }.into()),
            Value::Number(n) => Self::new(
                if n.is_i64() || n.is_u64() { Int } else { Float },
                n.to_string().into(),
            ),
            Value::String(s) => Self::new(Text, s.clone().into()),
            Value::Object(obj) => {
                let tag = obj.get("$type").and_then(Value::as_str);
                match tag {
                    Some("null") => return Self::from_json(&Value::Null),
                    Some("binary" | "blob") => {
                        let preview = obj
                            .get("preview")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .or_else(|| {
                                obj.get("byteLength")
                                    .and_then(Value::as_u64)
                                    .map(blob_label)
                            });
                        if let Some(preview) = preview {
                            return Self::new(Binary, preview.into());
                        }
                        if !obj.contains_key("value") {
                            return Self::new(Binary, "[BLOB]".into());
                        }
                    }
                    _ => {}
                }
                // Never round-trip exact numeric strings through floating point.
                if let Some(payload) = obj.get("value") {
                    let kind = match tag {
                        Some("int" | "bigint" | "uint") => Int,
                        Some("decimal") => Decimal,
                        Some("float") => Float,
                        Some("bool") => Bool,
                        Some("timestamp" | "date" | "time") => Timestamp,
                        Some("json") => return Self::new(Json, payload.to_string().into()),
                        Some("text") => Text,
                        Some("binary" | "blob") => Binary,
                        _ => return Self::new(Json, value.to_string().into()),
                    };
                    let raw = match payload {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    return Self::new(kind, raw.into());
                }
                Self::new(Json, value.to_string().into())
            }
            Value::Array(_) => Self::new(Json, value.to_string().into()),
        }
    }

    pub fn new_typed(
        kind: DataGridCellKind,
        display: SharedString,
        raw: Option<SharedString>,
    ) -> Self {
        Self { kind, display, raw }
    }

    fn new(kind: DataGridCellKind, raw: SharedString) -> Self {
        Self {
            kind,
            display: single_line(&raw, 256),
            raw: Some(raw),
        }
    }

    pub(crate) fn copy_text(&self) -> &str {
        if self.kind == DataGridCellKind::Null {
            "NULL"
        } else {
            self.raw.as_deref().unwrap_or(&self.display)
        }
    }
}

pub(crate) fn single_line(raw: &SharedString, limit: usize) -> SharedString {
    // Bound shaping work even for multi-megabyte JSON; share ordinary strings.
    let end = raw.char_indices().nth(limit).map(|(i, _)| i);
    let prefix = &raw[..end.unwrap_or(raw.len())];
    if end.is_none() && !prefix.contains(['\n', '\r', '\t']) {
        return raw.clone();
    }
    let mut line = prefix.replace("\r\n", " ").replace(['\n', '\r', '\t'], " ");
    if end.is_some() {
        line.pop();
        line.push('…');
    }
    line.into()
}

fn blob_label(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        if size < 1024.0 {
            return if unit == "B" {
                format!("[BLOB {bytes} B]")
            } else {
                format!("[BLOB {size:.1} {unit}]")
            };
        }
        size /= 1024.0;
    }
    unreachable!("a u64 byte count fits in EiB")
}

#[derive(Clone, Debug)]
pub struct DataGridColumn {
    pub key: SharedString,
    pub label: SharedString,
    pub data_type: Option<SharedString>,
    pub width: f32,
    pub min_width: f32,
    pub max_width: f32,
    pub align: DataGridAlign,
    pub sortable: bool,
    pub is_primary_key: bool,
    pub is_foreign_key: bool,
    pub is_unique: bool,
    pub not_null: bool,
    pub fk_display: Option<SharedString>,
    pub fk_target: Option<SharedString>,
    pub editable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DataGridSortDirection {
    Asc,
    Desc,
}

impl DataGridSortDirection {
    pub fn next(current: Option<Self>) -> Option<Self> {
        match current {
            None => Some(Self::Asc),
            Some(Self::Asc) => Some(Self::Desc),
            Some(Self::Desc) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataGridSort {
    pub column: SharedString,
    pub direction: DataGridSortDirection,
}

#[derive(Default)]
pub struct DataGridSnapshot {
    pub columns: Vec<DataGridColumn>,
    pub rows: Vec<Vec<DataGridCell>>,
    pub row_keys: Vec<Option<Value>>,
    pub sort: Option<DataGridSort>,
    pub empty_label: SharedString,
    pub show_row_numbers: bool,
}

pub enum DataGridEvent {
    CopyRequested {
        rows: std::ops::RangeInclusive<usize>,
        columns: Vec<usize>,
    },
    SelectionCleared,
    SortChanged(Option<DataGridSort>),
    RowSelected {
        row: usize,
        key: Option<Value>,
    },
    CellSelected {
        row: usize,
        col: usize,
    },
    CellActivated {
        row: usize,
        col: usize,
        column_key: SharedString,
        cell: DataGridCell,
    },
    CellEdited {
        row: usize,
        col: usize,
        value: Option<SharedString>,
    },
    ForeignKeyJump {
        row: usize,
        col: usize,
        column_key: SharedString,
        cell: DataGridCell,
    },
    CellContextMenu {
        row: usize,
        col: usize,
        position: gpui::Point<gpui::Pixels>,
    },
    HeaderContextMenu {
        col: usize,
        position: gpui::Point<gpui::Pixels>,
    },
    UndoRequested,
    RedoRequested,
}
