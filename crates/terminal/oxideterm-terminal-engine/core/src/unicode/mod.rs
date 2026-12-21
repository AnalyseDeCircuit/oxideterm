// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
//! Width policy and classification shared by screen writes and packed history.

use unicode_width::UnicodeWidthChar;

pub mod grapheme;
#[cfg(any(
    all(target_arch = "aarch64", target_feature = "neon"),
    all(target_arch = "x86_64", target_feature = "sse2"),
))]
pub(crate) mod wide;

pub use grapheme::UnicodeWidthPolicy;

#[inline(always)]
pub(crate) fn char_width_fast(c: char) -> Option<usize> {
    let code = c as u32;
    if (0x20..=0x7e).contains(&code)
        || (0x00c0..=0x00ff).contains(&code)
        || (0x0391..=0x03a1).contains(&code)
        || (0x03a3..=0x03ce).contains(&code)
        || (0x0400..=0x045f).contains(&code)
    {
        return Some(1);
    }
    // Common East Asian fullwidth ranges verified exhaustively against unicode_width.
    if (0x4e00..=0x9fff).contains(&code)
        || (0xac00..=0xd7a3).contains(&code)
        || (0x3041..=0x3096).contains(&code)
        || (0x30a0..=0x30ff).contains(&code)
        || (0xff01..=0xff60).contains(&code)
    {
        return Some(2);
    }
    c.width()
}

// In validated UTF-8 these entire lead-byte ranges are independent CJK
// ideographs or precomposed Hangul syllables. Other triples need a scalar check.
#[inline]
pub(crate) fn is_simple_wide_lead(byte: u8) -> bool {
    matches!(byte, 0xe5..=0xe9 | 0xeb..=0xec)
}

/// Ephemeral byte offsets for at most two wide islands. No cell, row or
/// history allocation retains this information after batch dispatch.
#[derive(Clone, Copy)]
pub(crate) struct MeasuredLine<'a> {
    text: &'a str,
    pub(crate) cols: usize,
    pub(crate) wide_count: usize,
    spans: [(u16, u16); 2],
    triples: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct WideRun<'a> {
    text: &'a str,
    triples: bool,
}

impl WideRun<'_> {
    #[inline]
    pub fn decode(self, mut emit: impl FnMut(char)) {
        #[cfg(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        ))]
        let used = wide::decode_blocks(self, &mut emit);
        #[cfg(not(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        )))]
        let used = 0;
        self.text[used..].chars().for_each(emit);
    }

    pub fn append(self, out: &mut String) {
        #[cfg(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        ))]
        let used = wide::append_blocks(self, out);
        #[cfg(not(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        )))]
        let used = 0;
        for c in self.text[used..].chars() {
            out.push(c);
            out.push('\0');
        }
    }
}

pub(crate) enum Run<'a> {
    Narrow(&'a str),
    Wide(WideRun<'a>),
    Fragmented(&'a str),
}

impl<'a> MeasuredLine<'a> {
    pub fn ascii(text: &'a str) -> Self {
        Self { text, cols: text.len(), wide_count: 0, spans: [(0, 0); 2], triples: true }
    }

    pub fn text(self) -> &'a str { self.text }

    pub fn trim_spaces(mut self) -> Self {
        let trimmed = self.text.trim_end_matches(' ');
        self.cols -= self.text.len() - trimmed.len();
        self.text = trimmed;
        self
    }

    #[inline]
    pub fn runs(self, mut emit: impl FnMut(Run<'a>)) {
        let wide = |text| Run::Wide(WideRun { text, triples: self.triples });
        if self.wide_count == 0 {
            return emit(Run::Narrow(self.text));
        }
        if self.cols == self.wide_count * 2 {
            return emit(wide(self.text));
        }
        if self.spans[0].1 == 0 {
            return emit(Run::Fragmented(self.text));
        }
        let mut offset = 0;
        for (start, end) in self.spans {
            if end == 0 { break; }
            let (start, end) = (usize::from(start), usize::from(end));
            if start > offset { emit(Run::Narrow(&self.text[offset..start])); }
            emit(wide(&self.text[start..end]));
            offset = end;
        }
        if offset < self.text.len() { emit(Run::Narrow(&self.text[offset..])); }
    }

    #[inline]
    pub fn glyphs(self, mut emit: impl FnMut(char, usize)) {
        self.runs(|run| match run {
            Run::Narrow(text) => text.chars().for_each(|c| emit(c, 1)),
            Run::Wide(run) => run.decode(|c| emit(c, 2)),
            Run::Fragmented(text) => {
                for c in text.chars() {
                    emit(c, char_width_fast(c).unwrap_or(1));
                }
            },
        });
    }
}

#[inline]
pub(crate) fn measure_utf8_single_row(
    line: &str,
    columns: usize,
    grapheme_cluster: bool,
) -> Option<MeasuredLine<'_>> {
    let bytes = line.as_bytes();
    let mut boundaries = grapheme_cluster.then(|| grapheme::SpanBoundaries::new(line));
    // Consume only a proven prefix. A short or interrupted run resumes the
    // normal width loop without a SIMD eligibility check on every scalar.
    #[cfg(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2"),
    ))]
    let prefix = wide::measure_prefix(line, columns);
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2"),
    )))]
    let prefix = 0;
    let mut i = prefix;
    let mut wide_count = prefix / 3;
    let mut cols = 2 * wide_count;
    let mut spans = [(0, 0); 2];
    let mut count = 0;
    let mut in_wide = prefix != 0;
    let mut triples = true;
    while i < bytes.len() {
        let start = i;
        let before = wide_count;
        let byte = bytes[i];
        if byte < 0x80 {
            if byte == 0 {
                return None;
            }
            cols += 1;
            i += 1;
        } else if byte == 0xc3 {
            // U+00C0..=U+00FF: Latin-1 Supplement letters, all width 1.
            cols += 1;
            i += 2;
        } else if is_simple_wide_lead(byte) {
            cols += 2;
            wide_count += 1;
            i += 3;
        } else {
            let c = line[i..].chars().next().unwrap();
            let width = match char_width_fast(c) {
                Some(w @ (1 | 2)) if c != '\u{10eeee}' => w,
                _ => return None,
            };
            if let Some(boundaries) = &mut boundaries
                && !grapheme::is_grapheme_fast_path_safe(c)
                && !boundaries.independent(c, i + c.len_utf8())
            {
                return None;
            }
            cols += width;
            wide_count += usize::from(width == 2);
            triples &= width != 2 || c.len_utf8() == 3;
            i += c.len_utf8();
        }
        let wide = wide_count != before;
        if wide != in_wide {
            if count < spans.len() && bytes.len() <= u16::MAX as usize {
                if wide {
                    spans[count].0 = start as u16;
                } else {
                    spans[count].1 = start as u16;
                    count += 1;
                }
            } else {
                spans = [(0, 0); 2];
                count = spans.len();
            }
            in_wide = wide;
        }
        if cols > columns {
            return None;
        }
    }
    if in_wide && count < spans.len() {
        spans[count].1 = u16::try_from(i).unwrap_or(0);
    }
    Some(MeasuredLine { text: line, cols, wide_count, spans, triples })
}
