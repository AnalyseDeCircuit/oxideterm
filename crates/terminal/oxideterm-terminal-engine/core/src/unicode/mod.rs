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

// Spacing characters with two-byte UTF-8 encodings, independent after an
// ordinary base. Keep the scalar, mixed and record paths on one classification.
// A lead byte selects a mask and the continuation selects a bit. Only
// independent spacing letters are admitted; marks and prepend characters
// must remain with the grapheme cursor.
const NARROW_PAIRS: [u64; 32] = {
    let mut masks = [0; 32];
    let mut code = 0;
    while code < 0x800 {
        if matches!(code, 0x00c0..=0x024f | 0x0391..=0x03a1 | 0x03a3..=0x03ce
            | 0x0400..=0x045f | 0x05d0..=0x05ea | 0x0621..=0x063a | 0x0641..=0x064a)
        {
            masks[code >> 6] |= 1u64 << (code & 63);
        }
        code += 1;
    }
    masks
};

#[inline]
fn simple_narrow(code: u32) -> bool {
    code < 0x800 && NARROW_PAIRS[(code >> 6) as usize] & (1u64 << (code & 63)) != 0
}

#[inline(always)]
pub(crate) fn char_width_fast(c: char) -> Option<usize> {
    let code = c as u32;
    if (0x20..=0x7e).contains(&code) || simple_narrow(code) {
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

#[inline]
pub(crate) fn simple_wide_triple(lead: u8, second: u8) -> bool {
    is_simple_wide_lead(lead)
        || matches!((lead, second), (0xe4, 0xb8..) | (0xea, 0xb0..) | (0xed, ..=0x9d))
}

// Short records fit both byte offsets in one word. Longer records use two
// words per span, without increasing the scratch space for either layout.
const RANGE_WORDS: usize = if usize::BITS >= 64 { 6 } else { 4 };

// Keep the bounded record batch the same size when carrying the final width.
bitflags::bitflags! {
    #[derive(Clone, Copy)]
    struct LineHints: u8 {
        const COMPACT_SPANS = 1;
        const WIDE_TRIPLES = 2;
        const ENDS_WIDE = 4;
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MeasuredLine<'a> {
    text: &'a str,
    pub(crate) cols: usize,
    pub(crate) wide_count: usize,
    spans: [u16; RANGE_WORDS],
    // Number of wide scalars before an unindexed suffix. Zero for complete maps.
    covered_wide: u16,
    tail: TailWidths,
    hints: LineHints,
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
        let used = if self.text.len() >= 3 * wide::LANES {
            wide::decode_blocks(self, &mut emit)
        } else { 0 };
        #[cfg(not(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        )))]
        let used = 0;
        self.text[used..].chars().for_each(emit);
    }

    #[inline]
    pub fn append(self, out: &mut String) {
        #[cfg(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        ))]
        let used = if self.text.len() >= 3 * wide::LANES {
            wide::append_blocks(self, out)
        } else { 0 };
        #[cfg(not(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        )))]
        let used = 0;
        // Reuse the original UTF-8 bytes instead of decoding and re-encoding
        // short runs. A width-two scalar needs at least three bytes.
        let mut rest = &self.text[used..];
        while let Some(&lead) = rest.as_bytes().first() {
            let n = if self.triples || lead < 0xf0 { 3 } else { 4 };
            let (glyph, suffix) = rest.split_at(n);
            out.push_str(glyph);
            out.push('\0');
            rest = suffix;
        }
    }
}

pub(crate) enum Run<'a> {
    Narrow(&'a str),
    Wide(WideRun<'a>),
    Fragmented(&'a str, usize, TailWidths),
}

// Only ambiguous scalars beyond the inline span index need a bit. ASCII,
// two-byte text and proven CJK runs never consume space in this cursor.
#[derive(Clone, Copy, Default)]
pub(crate) struct TailWidths(u64);

impl TailWidths {
    #[inline]
    fn needs_bit(bytes: &[u8]) -> bool {
        bytes[0] >= 0xe1 && !simple_wide_triple(bytes[0], bytes[1])
    }

    #[inline]
    pub fn next_width(&mut self, bytes: &[u8]) -> usize {
        if bytes[0] < 0xe1 { return 1; }
        if !Self::needs_bit(bytes) { return 2; }
        let width = 1 + (self.0 & 1) as usize;
        self.0 >>= 1;
        width
    }
}

impl<'a> MeasuredLine<'a> {
    pub fn text(self) -> &'a str { self.text }

    // Only the screen path needs the anchor. History trimming happens
    // after the original display width has been consumed.
    #[inline]
    pub fn final_width(self) -> usize {
        1 + usize::from(self.hints.contains(LineHints::ENDS_WIDE))
    }

    pub fn trim_spaces(mut self) -> Self {
        let trimmed = self.text.trim_end_matches(' ');
        self.cols -= self.text.len() - trimmed.len();
        self.text = trimmed;
        self
    }

    #[inline]
    pub fn runs(self, mut emit: impl FnMut(Run<'a>)) {
        let short = self.hints.contains(LineHints::COMPACT_SPANS);
        let wide = |text| Run::Wide(WideRun { text, triples: self.hints.contains(LineHints::WIDE_TRIPLES) });
        if self.wide_count == 0 {
            return emit(Run::Narrow(self.text));
        }
        if self.cols == self.wide_count * 2 {
            return emit(wide(self.text));
        }
        let mut offset = 0;
        for words in self.spans.chunks_exact(if short { 1 } else { 2 }) {
            let (start, end) = if short {
                (words[0] & 0xff, words[0] >> 8)
            } else {
                (words[0], words[1])
            };
            if end == 0 { break; }
            let (start, end) = (usize::from(start), usize::from(end));
            if start > offset { emit(Run::Narrow(&self.text[offset..start])); }
            emit(wide(&self.text[start..end]));
            offset = end;
        }
        if self.covered_wide != 0 || offset == 0 {
            emit(Run::Fragmented(&self.text[offset..], self.wide_count - usize::from(self.covered_wide), self.tail));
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
            Run::Fragmented(text, _, mut widths) => {
                if simple {
                    for c in text.chars() {
                        emit(c, if c.is_ascii() { 1 } else { 2 });
                    }
                } else {
                    for (at, c) in text.char_indices() {
                        emit(c, widths.next_width(&text.as_bytes()[at..]));
                    }
                }
            },
        });
    }
}

/// Resume homogeneous stores inside an alternating span. Probe only when
/// the first two glyphs could belong to a run; leave short tails in the
/// one-pass writer. The caller has already excluded pending graphemes.
#[inline]
pub(crate) fn uniform_prefix(text: &str, columns: usize) -> Option<(Run<'_>, usize)> {
    let bytes = text.as_bytes();
    if columns < 8 || bytes.len() < 8 { return None; }
    if bytes[0].is_ascii() && bytes[1].is_ascii() && bytes[0] != 0 {
        let len = ascii_chunk(bytes, columns);
        if len >= 8 { return Some((Run::Narrow(&text[..len]), len)); }
    }
    if bytes.len() >= 24 && columns >= 16
        && matches!(bytes[0], 0xe4..=0xed) && matches!(bytes[3], 0xe4..=0xed)
        && let Some(n) = simple_wide_span(text, columns)
        && n >= 8
    {
        let len = n * 3;
        return Some((Run::Wide(WideRun { text: &text[..len], triples: true }), len));
    }
    None
}

// The first byte is known to be non-NUL ASCII. Little-endian order
// keeps any borrow from a NUL above the first stopping byte.
#[inline]
fn ascii_chunk(bytes: &[u8], remaining: usize) -> usize {
    let bytes = &bytes[..bytes.len().min(remaining)];
    let mut consumed = 0;
    for chunk in bytes.chunks_exact(8) {
        let word = u64::from_le_bytes(chunk.try_into().unwrap());
        const HIGH: u64 = 0x8080_8080_8080_8080;
        const ONES: u64 = 0x0101_0101_0101_0101;
        let stop = (word | word.wrapping_sub(ONES)) & HIGH;
        if stop != 0 {
            return consumed + stop.trailing_zeros() as usize / 8;
        }
        consumed += 8;
    }
    consumed + bytes[consumed..].iter().take_while(|&&b| b != 0 && b.is_ascii()).count()
}

#[inline]
fn narrow_pairs(bytes: &[u8], remaining: usize) -> Option<usize> {
    let mut count = 0;
    for pair in bytes.chunks_exact(2).take(remaining) {
        if !(0xc3..=0xd9).contains(&pair[0]) { break; }
        let mask = NARROW_PAIRS[usize::from(pair[0] & 31)];
        if mask & (1u64 << (pair[1] & 63)) == 0 { break; }
        count += 1;
    }
    (count != 0).then_some(count)
}

// Valid UTF-8 lets us accept complete ideographs and precomposed Hangul
// without decoding each scalar. Boundary syllables use normal width lookup.
#[inline]
fn simple_wide_span(text: &str, remaining: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if !matches!(bytes[0], 0xe4..=0xed) || remaining < 2 {
        return None;
    }
    let mut n = 0;
    #[cfg(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2"),
    ))]
    if remaining >= 2 * wide::LANES && bytes.len() >= 3 * wide::LANES
        && matches!(bytes[3 * (wide::LANES - 1)], 0xe4..=0xed)
    {
        n = wide::measure_prefix(text, remaining) / 3;
    }
    while n < remaining / 2 {
        let Some(&[lead, second, _]) = bytes[n * 3..].first_chunk::<3>() else { break };
        if !simple_wide_triple(lead, second) {
            break;
        }
        n += 1;
    }
    (n != 0).then_some(n)
}

/// Measure the independent prefix fitting this row and its bounded descriptor.
/// The first rejected scalar remains in the caller's suffix for normal input.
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
    let short = bytes.len() <= u8::MAX as usize;
    let mut spans = [0; RANGE_WORDS];
    let mut wide_start = 0;
    let mut covered_wide = 0;
    let mut tail = TailWidths::default();
    let mut bits = 0;
    let mut count = 0;
    let mut in_wide = false;
    let mut triples = true;
    while i < bytes.len() && cols < columns {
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
        } else if byte <= 0xd9 && let Some(n) = narrow_pairs(&bytes[i..], columns - cols) {
            cols += n;
            i += 2 * n;
        } else if let Some(n) = simple_wide_span(&line[i..], columns - cols) {
            cols += 2 * n;
            wide_count += n;
            i += 3 * n;
        } else {
            // Once the last span closes, even its first following narrow
            // scalar belongs to the tail. Stop before classifying a scalar
            // that cannot fit; the ordinary writer owns the untouched suffix.
            let last_span = in_wide && count + (if short { 1 } else { 2 }) == spans.len();
            let save = (count == spans.len() || last_span || bytes.len() > u16::MAX as usize)
                && TailWidths::needs_bit(&bytes[i..]);
            if save && bits == u64::BITS { break; }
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
            if save && (!last_span || width == 1) {
                tail.0 |= u64::from(width == 2) << bits;
                bits += 1;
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
            if wide {
                wide_start = start;
                if count == spans.len() && covered_wide == 0 {
                    covered_wide = before as u16;
                }
            } else if count < spans.len() && bytes.len() <= u16::MAX as usize {
                if short {
                    spans[count] = wide_start as u16 | (start as u16) << 8;
                    count += 1;
                } else {
                    spans[count] = wide_start as u16;
                    spans[count + 1] = start as u16;
                    count += 2;
                }
            }
            in_wide = wide;
        }
    }
    if in_wide && count < spans.len() && bytes.len() <= u16::MAX as usize {
        if short {
            spans[count] = wide_start as u16 | (i as u16) << 8;
        } else {
            spans[count] = wide_start as u16;
            spans[count + 1] = i as u16;
        }
    }
    let mut hints = LineHints::empty();
    hints.set(LineHints::COMPACT_SPANS, short);
    hints.set(LineHints::WIDE_TRIPLES, triples);
    hints.set(LineHints::ENDS_WIDE, in_wide);
    MeasuredLine { text: &line[..i], cols, wide_count, spans, covered_wide, tail, hints }
}
