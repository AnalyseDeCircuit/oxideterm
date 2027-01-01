use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputLine {
    pub text: String,
    pub styles: Vec<StyledRange>,
    pub links: Vec<LinkRange>,
}

impl OutputLine {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// Ranges refer to UTF-8 bytes of the original line, not display columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledRange {
    pub range: Range<usize>,
    pub style: TextStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRange {
    pub range: Range<usize>,
    pub url: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub fg: Option<AnsiColor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnsiColor {
    /// Indices 0..16 retain the terminal's theme-dependent ANSI colors.
    Indexed(u8),
    Rgb(u8, u8, u8),
}
