fn parser_state_len(state: &ParserState) -> usize {
    match state {
        ParserState::SyncStart(matched) => *matched,
        // The wire prefix is retained for forwarding, not charged to the payload limit.
        ParserState::Osc(data) | ParserState::OscEsc(data) => data.len().saturating_sub(2),
        ParserState::DcsHeader(_) | ParserState::Forward(_) | ParserState::ForwardEsc => 0,
        ParserState::Dcs(data) | ParserState::DcsEsc(data) => data.len() - 2,
        ParserState::Apc(data)
        | ParserState::ApcEsc(data) => data.len(),
        ParserState::Ground | ParserState::Esc | ParserState::DiscardString { .. } | ParserState::DiscardEsc => 0,
    }
}

use oxideterm_terminal_engine_core::stream::{raw_st, utf8_tail_pending};

fn parse_semicolon_params(data: &[u8]) -> HashMap<String, String> {
    split_params(data, b';')
}

fn split_params(data: &[u8], separator: u8) -> HashMap<String, String> {
    data.split(|byte| *byte == separator)
        .filter_map(|part| {
            let index = part.iter().position(|byte| *byte == b'=')?;
            let (key, rest) = part.split_at(index);
            let value = &rest[1..];
            Some((
                String::from_utf8_lossy(key).to_string(),
                String::from_utf8_lossy(value).to_string(),
            ))
        })
        .collect()
}

fn inline_header(header: &[u8]) -> bool {
    header.len() <= 16 * 1024
        && !header.contains(&b':')
        && header
            .split(|b| *b == b';')
            .rev()
            .find_map(|field| field.strip_prefix(b"inline="))
            == Some(b"1")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ItermDimension {
    Auto,
    Pixels(u32),
    Percent(u32),
    Cells(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ItermSizing {
    width: ItermDimension,
    height: ItermDimension,
    preserve: bool,
}

impl ItermSizing {
    fn parse(params: &HashMap<String, String>) -> Result<Self, GraphicsError> {
        let dimension = |name: &str| {
            let value = params.get(name).map_or("auto", String::as_str);
            if value == "auto" {
                return Ok(ItermDimension::Auto);
            }
            if let Some(px) = value.strip_suffix("px") {
                px.parse().map(ItermDimension::Pixels)
            } else if let Some(percent) = value.strip_suffix('%') {
                percent.parse().map(ItermDimension::Percent)
            } else {
                value.parse().map(ItermDimension::Cells)
            }
            .map_err(|_| GraphicsError::UnsupportedImage)
        };
        Ok(Self {
            width: dimension("width")?,
            height: dimension("height")?,
            preserve: !params.get("preserveAspectRatio").is_some_and(|v| v == "0"),
        })
    }

    fn resolve(self, cursor: GraphicsCursor, w: u32, h: u32) -> Result<(u32, u32), GraphicsError> {
        let dimension = |value: ItermDimension, cell: u16, count: usize| {
            let cell = u32::from(cell).max(1);
            let px = match value {
                ItermDimension::Auto => return Ok(None),
                ItermDimension::Pixels(px) => Some(px),
                ItermDimension::Cells(n) => n.checked_mul(cell),
                ItermDimension::Percent(n) => n
                    .checked_mul(cell)
                    .and_then(|n| n.checked_mul(u32::try_from(count).ok()?))
                    .map(|n| n / 100),
            };
            px.filter(|n| *n != 0)
                .map(Some)
                .ok_or(GraphicsError::UnsupportedImage)
        };
        let x = dimension(self.width, cursor.cell_width, cursor.cols)?;
        let y = dimension(self.height, cursor.cell_height, cursor.rows)?;
        if !self.preserve {
            return Ok((x.unwrap_or(w), y.unwrap_or(h)));
        }
        let scale = x
            .map(|n| n as f64 / w as f64)
            .into_iter()
            .chain(y.map(|n| n as f64 / h as f64))
            .reduce(f64::min)
            .unwrap_or(1.);
        Ok((
            (w as f64 * scale).round().max(1.) as u32,
            (h as f64 * scale).round().max(1.) as u32,
        ))
    }
}

fn advance_bytes(
    start_col: usize,
    image_cols: usize,
    image_rows: usize,
    terminal_cols: usize,
) -> Vec<u8> {
    if image_cols == 0 || image_rows == 0 {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    let mut remaining_rows = image_rows;
    let mut col = start_col;
    while remaining_rows > 0 {
        let cols_this_row = image_cols.min(terminal_cols.saturating_sub(col).max(1));
        bytes.extend(std::iter::repeat_n(b' ', cols_this_row));
        remaining_rows -= 1;
        if remaining_rows > 0 {
            bytes.extend_from_slice(b"\r\n");
            col = 0;
        }
    }
    bytes
}
