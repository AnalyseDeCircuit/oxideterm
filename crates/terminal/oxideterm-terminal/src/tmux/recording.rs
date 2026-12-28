//! Record the composed screen as ordinary cast output, never tmux control
//! traffic. Replay therefore needs neither a server nor a second wire parser.
use std::io::Write;

use base64::{Engine, engine::general_purpose::STANDARD};

use crate::{TerminalCell, TerminalCursorShape, TerminalImageSnapshot, TerminalSnapshot};

#[derive(Default)]
pub(super) struct Recorder {
    rows: Vec<u64>,
    cols: usize,
    cursor: Option<(usize, usize, TerminalCursorShape)>,
    images: Vec<TerminalImageSnapshot>,
}

impl Recorder {
    pub(super) fn started(&self) -> bool {
        self.cursor.is_some()
    }

    pub(super) fn frame(&mut self, mut frame: TerminalSnapshot) -> Vec<u8> {
        let mut out = Vec::new();
        let reset = frame.cols != self.cols || frame.rows != self.rows.len();
        if !self.started() {
            out.extend_from_slice(b"\x1b[?1049h\x1b[?7l");
        }
        if reset {
            self.cols = frame.cols;
            self.rows.resize(frame.rows, 0);
            out.extend_from_slice(b"\x1b[0m\x1b[2J");
        }
        for (y, (signature, row)) in self.rows.iter_mut().zip(frame.lines.iter()).enumerate() {
            if !reset && *signature == row.signature {
                continue;
            }
            *signature = row.signature;
            let _ = write!(out, "\x1b[{};1H\x1b[0m\x1b[2K", y + 1);
            let mut previous: Option<&TerminalCell> = None;
            let mut spacer = false;
            let end = row
                .cells
                .iter()
                .rposition(|cell| {
                    cell.ch != ' '
                        || !cell.zerowidth().is_empty()
                        || cell.attrs != Default::default()
                        || cell.style_origin.background_explicit()
                })
                .map_or(0, |i| i + 1);
            for cell in &row.cells[..end] {
                if spacer {
                    spacer = false;
                    continue;
                }
                spacer = cell.wide;
                if previous.is_none_or(|old| {
                    old.fg != cell.fg || old.bg != cell.bg || old.attrs != cell.attrs
                }) {
                    style(&mut out, cell);
                    previous = Some(cell);
                }
                // Never reinterpret control characters in cell content as host requests.
                let ch = if cell.ch.is_control() { ' ' } else { cell.ch };
                out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                for mark in cell.zerowidth().chars().filter(|ch| !ch.is_control()) {
                    out.extend_from_slice(mark.encode_utf8(&mut [0; 4]).as_bytes());
                }
            }
        }
        // Snapshot descriptors retain no image buffers between frames.
        let changed = reset
            || frame.images.len() != self.images.len()
            || frame.images.iter().zip(&self.images).any(|(a, b)| {
                (
                    a.id,
                    a.version,
                    a.row,
                    a.col,
                    a.rows,
                    a.cols,
                    a.source_x,
                    a.source_y,
                    a.source_width,
                    a.source_height,
                    a.z_index,
                ) != (
                    b.id,
                    b.version,
                    b.row,
                    b.col,
                    b.rows,
                    b.cols,
                    b.source_x,
                    b.source_y,
                    b.source_width,
                    b.source_height,
                    b.z_index,
                )
            });
        if changed && (!frame.images.is_empty() || !self.images.is_empty()) {
            out.extend_from_slice(b"\x1b_Ga=d,d=A,q=2\x1b\\");
            for (index, image) in frame.images.iter_mut().enumerate() {
                if let Some(data) = image.data.take() {
                    let _ = write!(out, "\x1b[{};{}H", image.row + 1, image.col + 1);
                    let mut encoded = [0; 4096];
                    for (i, block) in data.rgba.chunks(3072).enumerate() {
                        let more = usize::from((i + 1) * 3072 < data.rgba.len());
                        if i == 0 {
                            let _ = write!(
                                out,
                                "\x1b_Ga=T,q=2,C=1,f=32,i={},s={},v={},x={},y={},w={},h={},c={},r={},z={},m={more};",
                                index + 1,
                                data.width,
                                data.height,
                                image.source_x,
                                image.source_y,
                                image.source_width,
                                image.source_height,
                                image.cols,
                                image.rows,
                                image.z_index
                            );
                        } else {
                            let _ = write!(out, "\x1b_Gm={more};");
                        }
                        let n = STANDARD.encode_slice(block, &mut encoded).unwrap();
                        out.extend_from_slice(&encoded[..n]);
                        out.extend_from_slice(b"\x1b\\");
                    }
                }
            }
            self.images = frame.images;
        }
        let cursor = (frame.cursor_row, frame.cursor_col, frame.cursor_shape);
        if !out.is_empty() || self.cursor != Some(cursor) {
            self.cursor = Some(cursor);
            let _ = write!(out, "\x1b[0m\x1b[{};{}H", cursor.0 + 1, cursor.1 + 1);
            out.extend_from_slice(match cursor.2 {
                TerminalCursorShape::Hidden => b"\x1b[?25l",
                TerminalCursorShape::Bar => b"\x1b[?25h\x1b[6 q",
                TerminalCursorShape::Underline => b"\x1b[?25h\x1b[4 q",
                _ => b"\x1b[?25h\x1b[2 q",
            });
        }
        out
    }
}

fn style(out: &mut Vec<u8>, cell: &TerminalCell) {
    let (fg, bg, a) = (cell.fg, cell.bg, cell.attrs);
    let _ = write!(
        out,
        "\x1b[0;38;2;{};{};{};48;2;{};{};{}",
        fg.r, fg.g, fg.b, bg.r, bg.g, bg.b
    );
    for (flag, code) in [
        (a.bold(), b'1'),
        (a.dim(), b'2'),
        (a.italic(), b'3'),
        (a.underline(), b'4'),
        (a.strikeout(), b'9'),
    ] {
        if flag {
            out.extend_from_slice(&[b';', code]);
        }
    }
    out.push(b'm');
}
