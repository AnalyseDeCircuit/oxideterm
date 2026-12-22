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

/// Keep the measured prefix even when the remaining text is fragmented.
/// Three ranges fit the existing 64-bit descriptor; keep two on 32-bit.
const WIDE_RANGES: usize = if usize::BITS >= 64 { 3 } else { 2 };

#[derive(Clone, Copy)]
pub(crate) struct MeasuredLine<'a> {
    text: &'a str,
    pub(crate) cols: usize,
    pub(crate) wide_count: usize,
    spans: [(u16, u16); WIDE_RANGES],
    // Number of wide scalars before an unindexed suffix. Zero for complete maps.
    covered_wide: u16,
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
    Fragmented(&'a str, usize),
}

impl<'a> MeasuredLine<'a> {
    pub fn ascii(text: &'a str) -> Self {
        Self { text, cols: text.len(), wide_count: 0, spans: [(0, 0); WIDE_RANGES], covered_wide: 0, triples: true }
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
        let mut offset = 0;
        for (start, end) in self.spans {
            if end == 0 { break; }
            let (start, end) = (usize::from(start), usize::from(end));
            if start > offset { emit(Run::Narrow(&self.text[offset..start])); }
            emit(wide(&self.text[start..end]));
            offset = end;
        }
        if self.covered_wide != 0 || offset == 0 {
            emit(Run::Fragmented(&self.text[offset..], self.wide_count - usize::from(self.covered_wide)));
        } else if offset < self.text.len() {
            emit(Run::Narrow(&self.text[offset..]));
        }
    }

    // Width-one scalars take at least one byte and width-two scalars at
    // least three. Equality proves ASCII + wide triples, even between runs.
    #[inline]
    pub fn ascii_and_triples(self) -> bool {
        self.cols + self.wide_count == self.text.len()
    }

    #[inline]
    pub fn glyphs(self, mut emit: impl FnMut(char, usize)) {
        let simple = self.ascii_and_triples();
        self.runs(|run| match run {
            Run::Narrow(text) if simple => text.bytes().for_each(|b| emit(char::from(b), 1)),
            Run::Narrow(text) => text.chars().for_each(|c| emit(c, 1)),
            Run::Wide(run) => run.decode(|c| emit(c, 2)),
            Run::Fragmented(text, _) => {
                if simple {
                    for c in text.chars() {
                        emit(c, if c.is_ascii() { 1 } else { 2 });
                    }
                } else {
                    for c in text.chars() {
                        emit(c, char_width_fast(c).unwrap_or(1));
                    }
                }
            },
        });
    }
}

// The first byte is known to be non-NUL ASCII. Little-endian order
// keeps any borrow from a NUL above the first stopping byte.
#[inline]
fn ascii_chunk(bytes: &[u8], remaining: usize) -> usize {
    if remaining >= 8 && let Some(chunk) = bytes.first_chunk::<8>() {
        let word = u64::from_le_bytes(*chunk);
        const HIGH: u64 = 0x8080_8080_8080_8080;
        const ONES: u64 = 0x0101_0101_0101_0101;
        let stop = (word | word.wrapping_sub(ONES)) & HIGH;
        return stop.trailing_zeros() as usize / 8;
    }
    1
}

// Probe once at each transition into a wide run, including after a log
// prefix. The vector reader checks both lead and continuation for U+4E00.
#[inline]
fn simple_wide_span(text: &str, remaining: usize, in_wide: bool) -> Option<usize> {
    #[cfg(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2"),
    ))]
    if !in_wide && remaining >= 2 * wide::LANES {
        let bytes = wide::measure_prefix(text, remaining);
        if bytes != 0 {
            return Some(bytes / 3);
        }
    }
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2"),
    )))]
    let _ = (remaining, in_wide);
    is_simple_wide_lead(text.as_bytes()[0]).then_some(1)
}

/// Measure the longest independent prefix fitting this row. The first
/// rejected scalar remains in the caller's suffix for normal terminal input.
#[inline]
pub(crate) fn measure_utf8_prefix(
    line: &str,
    columns: usize,
    grapheme_cluster: bool,
) -> MeasuredLine<'_> {
    let bytes = line.as_bytes();
    let mut boundaries = grapheme_cluster.then(|| grapheme::SpanBoundaries::new(line));
    let mut i = 0;
    let mut wide_count = 0;
    let mut cols = 0;
    let mut spans = [(0, 0); WIDE_RANGES];
    let mut covered_wide = 0;
    let mut count = 0;
    let mut in_wide = false;
    let mut triples = true;
    while i < bytes.len() {
        let start = i;
        let before = wide_count;
        let byte = bytes[i];
        if byte < 0x80 {
            if byte == 0 { break; }
            // Skip full words of non-NUL ASCII in log prefixes and suffixes.
            // Stop at the margin, even when the next byte would still be valid.
            let n = ascii_chunk(&bytes[i..], columns - cols);
            cols += n;
            i += n;
        } else if byte == 0xc3 {
            // U+00C0..=U+00FF: Latin-1 Supplement letters, all width 1.
            cols += 1;
            i += 2;
        } else if let Some(n) = simple_wide_span(&line[i..], columns - cols, in_wide) {
            cols += 2 * n;
            wide_count += n;
            i += 3 * n;
        } else {
            let c = line[i..].chars().next().unwrap();
            let width = match char_width_fast(c) {
                Some(w @ (1 | 2)) if c != '\u{10eeee}' => w,
                _ => break,
            };
            if let Some(boundaries) = &mut boundaries
                && !grapheme::is_grapheme_fast_path_safe(c)
                && !boundaries.independent(c, i + c.len_utf8())
            {
                break;
            }
            cols += width;
            wide_count += usize::from(width == 2);
            triples &= width != 2 || c.len_utf8() == 3;
            i += c.len_utf8();
        }
        let wide = wide_count != before;
        if cols > columns {
            i = start;
            wide_count = before;
            cols -= 1 + usize::from(wide);
            break;
        }
        if wide != in_wide {
            if count < spans.len() && bytes.len() <= u16::MAX as usize {
                if wide {
                    spans[count].0 = start as u16;
                } else {
                    spans[count].1 = start as u16;
                    count += 1;
                }
            } else if wide && covered_wide == 0 && count != 0 {
                // Each indexed wide char consumes at least three bytes, so
                // its count fits whenever the byte offsets fit.
                covered_wide = before as u16;
            }
            in_wide = wide;
        }
    }
    if in_wide && count < spans.len() && bytes.len() <= u16::MAX as usize {
        spans[count].1 = i as u16;
    }
    MeasuredLine { text: &line[..i], cols, wide_count, spans, covered_wide, triples }
}
