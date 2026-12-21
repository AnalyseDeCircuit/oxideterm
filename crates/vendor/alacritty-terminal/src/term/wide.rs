//! Scan independent CJK runs and transcode measured double-column text.
//! Terminal state, grapheme boundaries and cell ownership stay in Term.

pub(super) const LANES: usize = 8;
const INPUT: usize = 3 * LANES;
const OUTPUT: usize = 4 * LANES;

#[inline]
fn blocks<const CJK_ONLY: bool>(text: &str, columns: usize, consume: impl FnMut(Block)) -> usize {
    let count = (columns / (2 * LANES)).min(text.len() / INPUT);
    if count == 0 {
        return 0;
    }
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("ssse3") {
        // SAFETY: select the specialized loop once per run, never per glyph.
        return unsafe { shuffled_blocks::<CJK_ONLY>(text, count, consume) };
    }
    scan::<CJK_ONLY>(text, count, Block::read, consume)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn shuffled_blocks<const CJK_ONLY: bool>(
    text: &str, count: usize, consume: impl FnMut(Block),
) -> usize {
    // SAFETY: this entire loop is compiled for SSSE3.
    scan::<CJK_ONLY>(text, count, |bytes| unsafe { Block::shuffle(bytes) }, consume)
}

// Start on a UTF-8 boundary and require a three-byte lead in every lane.
// In a valid str this also proves the next block starts on a boundary.
#[inline(always)]
fn scan<const CJK_ONLY: bool>(
    text: &str, count: usize, read: impl Fn(&[u8; INPUT]) -> Block,
    mut consume: impl FnMut(Block),
) -> usize {
    for (i, bytes) in text.as_bytes().chunks_exact(INPUT).take(count).enumerate() {
        let block = read(bytes.try_into().unwrap());
        // The CJK ranges also prove the triple framing. Do not reduce the
        // same vector twice when measuring or writing a mixed line.
        let valid = if CJK_ONLY { block.is_cjk() } else { block.is_triples() };
        if !valid {
            return i * INPUT;
        }
        consume(block);
    }
    count * INPUT
}

#[inline]
pub(super) fn measure_prefix(text: &str, columns: usize) -> usize {
    if text.len() < INPUT || !matches!(text.as_bytes()[0], 0xe4..=0xe9 | 0xeb..=0xec)
        || !matches!(text.as_bytes()[3], 0xe4..=0xe9 | 0xeb..=0xec)
    {
        return 0;
    }
    blocks::<true>(text, columns, |_| {})
}

// A measured row has only width-one and width-two scalars. Their minimum
// byte lengths are one and three respectively. Equality proves that every
// narrow character is ASCII and every non-ASCII character is a wide triple.
#[inline]
pub(super) fn simple_runs(text: &str, cols: usize, wide_count: usize) -> bool {
    wide_count >= LANES && text.len() == cols + wide_count
}

#[inline]
pub(super) fn runs(mut text: &str, mut emit: impl FnMut(&str, bool)) {
    while !text.is_empty() {
        let bytes = text.as_bytes();
        let ascii = bytes[0].is_ascii();
        let stride = if ascii { 1 } else { 3 };
        let mut end = stride;
        while end < bytes.len() && bytes[end].is_ascii() == ascii {
            end += stride;
        }
        let (run, rest) = text.split_at(end);
        emit(run, ascii);
        text = rest;
    }
}

#[inline]
fn append_prefix<const CJK_ONLY: bool>(
    out: &mut String, text: &str, columns: usize,
) -> usize {
    blocks::<CJK_ONLY>(text, columns, |block| {
        let bytes = block.packed();
        // SAFETY: packed only inserts a NUL after each complete UTF-8 triple.
        out.push_str(unsafe { std::str::from_utf8_unchecked(&bytes) });
    })
}

#[inline]
pub(super) fn append_history(out: &mut String, text: &str, columns: usize) {
    let used = append_prefix::<false>(out, text, columns);
    for c in text[used..].chars() {
        out.push(c);
        out.push('\0');
    }
}

#[inline]
pub(super) fn decode(text: &str, columns: usize, mut emit: impl FnMut(char)) {
    let used = blocks::<false>(text, columns, |block| {
        for scalar in block.scalars() {
            // SAFETY: each scalar is decoded from a complete triple in a str,
            // which excludes surrogate encodings.
            emit(unsafe { char::from_u32_unchecked(scalar) });
        }
    });
    text[used..].chars().for_each(emit);
}

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
use std::arch::aarch64::*;

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
struct Block(uint8x8x3_t);

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
impl Block {
    #[inline]
    fn is_cjk(&self) -> bool {
        // SAFETY: NEON register operations only. U+4E00..U+9FFF and
        // U+B000..U+CFFF are both wide and grapheme-independent.
        let uint8x8x3_t(a, b, _) = self.0;
        unsafe {
            let head = vorrq_u16(vshlq_n_u16::<8>(vmovl_u8(a)), vmovl_u8(b));
            let range = |lo: u16, hi: u16| {
                vcleq_u16(vsubq_u16(head, vdupq_n_u16(lo)), vdupq_n_u16(hi - lo))
            };
            vminvq_u16(vorrq_u16(range(0xe4b8, 0xe9bf), range(0xeb80, 0xecbf))) != 0
        }
    }

    #[inline]
    fn read(bytes: &[u8; INPUT]) -> Self {
        // SAFETY: NEON is a compile-time requirement. LD3 reads exactly
        // three eight-byte vectors and permits unaligned byte addresses.
        unsafe { Self(vld3_u8(bytes.as_ptr())) }
    }

    #[inline]
    fn is_triples(&self) -> bool {
        // SAFETY: NEON register operations only.
        let uint8x8x3_t(lead, _, _) = self.0;
        unsafe { vmaxv_u8(veor_u8(lead, vdup_n_u8(0xe0))) < 16 }
    }

    #[inline]
    fn packed(self) -> [u8; OUTPUT] {
        let mut out = [0; OUTPUT];
        let uint8x8x3_t(a, b, c) = self.0;
        // SAFETY: ST4 writes exactly 32 bytes into the output array.
        unsafe { vst4_u8(out.as_mut_ptr(), uint8x8x4_t(a, b, c, vdup_n_u8(0))) };
        out
    }

    #[inline]
    fn scalars(self) -> [u32; LANES] {
        let uint8x8x3_t(a, b, c) = self.0;
        // SAFETY: all operations use NEON registers; the store fits eight u16s.
        unsafe {
            let hi = vshlq_n_u16::<12>(vmovl_u8(a));
            let mid = vshll_n_u8::<6>(vand_u8(b, vdup_n_u8(63)));
            let lo = vmovl_u8(vand_u8(c, vdup_n_u8(63)));
            let mut out = [0; LANES];
            vst1q_u16(out.as_mut_ptr(), vorrq_u16(hi, vorrq_u16(mid, lo)));
            out.map(u32::from)
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use std::arch::x86_64::*;

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
struct Block(__m128i, __m128i);

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
impl Block {
    #[inline]
    fn is_cjk(&self) -> bool {
        // SAFETY: SSE2 only. Sign-extend before packing so saturation never
        // changes a byte, then compare all eight big-endian pairs together.
        unsafe {
            let low = |v| _mm_srai_epi32::<16>(_mm_slli_epi32::<16>(v));
            let pairs = _mm_packs_epi32(low(self.0), low(self.1));
            let head = _mm_or_si128(_mm_slli_epi16::<8>(pairs), _mm_srli_epi16::<8>(pairs));
            let range = |lo: u16, hi: u16| _mm_and_si128(
                _mm_cmpgt_epi16(head, _mm_set1_epi16(lo as i16 - 1)),
                _mm_cmpgt_epi16(_mm_set1_epi16(hi as i16 + 1), head),
            );
            let valid = _mm_or_si128(range(0xe4b8, 0xe9bf), range(0xeb80, 0xecbf));
            _mm_movemask_epi8(valid) == 0xffff
        }
    }

    #[inline]
    #[target_feature(enable = "ssse3")]
    unsafe fn shuffle(bytes: &[u8; INPUT]) -> Self {
        // SAFETY: the two unaligned loads cover bytes 0..16 and 8..24.
        unsafe {
            let lo = _mm_loadu_si128(bytes.as_ptr().cast());
            let hi = _mm_loadu_si128(bytes.as_ptr().add(8).cast());
            let left = _mm_setr_epi8(0, 1, 2, -1, 3, 4, 5, -1, 6, 7, 8, -1, 9, 10, 11, -1);
            let right = _mm_add_epi8(left, _mm_set1_epi32(0x0004_0404));
            Self(_mm_shuffle_epi8(lo, left), _mm_shuffle_epi8(hi, right))
        }
    }

    #[inline]
    fn read(bytes: &[u8; INPUT]) -> Self {
        // The last lane reads one byte earlier so no load crosses the slice.
        let group = |s: &[u8]| {
            let word = |i: usize| i32::from_le_bytes(s[i..i + 4].try_into().unwrap());
            // SAFETY: SSE2 is enabled for this target; no pointer loads.
            unsafe {
                let lanes = _mm_setr_epi32(word(0), word(3), word(6), word(8) >> 8);
                _mm_and_si128(lanes, _mm_set1_epi32(0x00ff_ffff))
            }
        };
        Self(group(&bytes[..12]), group(&bytes[12..]))
    }

    #[inline]
    fn is_triples(&self) -> bool {
        // SAFETY: only register operations on SSE2 targets.
        unsafe {
            let mask = _mm_set1_epi32(0xf0);
            let triple = |v| _mm_cmpeq_epi32(_mm_and_si128(v, mask), _mm_set1_epi32(0xe0));
            _mm_movemask_epi8(_mm_and_si128(triple(self.0), triple(self.1))) == 0xffff
        }
    }

    #[inline]
    fn packed(self) -> [u8; OUTPUT] {
        // SAFETY: two fully initialized SSE vectors have the same layout
        // in memory as their 32 bytes, with a zero in every fourth byte.
        unsafe { std::mem::transmute::<[__m128i; 2], [u8; OUTPUT]>([self.0, self.1]) }
    }

    #[inline]
    fn scalars(self) -> [u32; LANES] {
        // SAFETY: SSE2 register operations yield eight initialized u32 lanes.
        unsafe {
            let decode = |v| {
                let hi = _mm_slli_epi32::<12>(_mm_and_si128(v, _mm_set1_epi32(15)));
                let mid = _mm_and_si128(_mm_srli_epi32::<2>(v), _mm_set1_epi32(0xfc0));
                let lo = _mm_and_si128(_mm_srli_epi32::<16>(v), _mm_set1_epi32(63));
                _mm_or_si128(hi, _mm_or_si128(mid, lo))
            };
            std::mem::transmute::<[__m128i; 2], [u32; LANES]>([decode(self.0), decode(self.1)])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_prefix_preserves_unicode_and_spacers_across_tail_and_alignment() {
        // Exercise each lane with a four-byte scalar and each unaligned load
        // offset. The source ends at the slice boundary, even for short tails.
        for len in 0..=2 * LANES + 1 {
            for split in 0..=len {
                let mut source = String::from("!");
                let mut expected = String::new();
                for (i, c) in "甲乙丙丁中文한국かな全角，。世界語".chars().take(len).enumerate() {
                    let c = if i == split { '🚀' } else { c };
                    source.push(c);
                    expected.push(c);
                    expected.push('\0');
                }
                let text = &source[1..];
                let mut history = String::from("prefix:");
                append_history(&mut history, text, len * 2);
                assert_eq!(&history["prefix:".len()..], expected);
                let mut visible = String::new();
                decode(text, len * 2, |c| visible.push(c));
                assert_eq!(visible, text);
            }
        }
        let text = "一二三四五六七八九十".repeat(4);
        for offset in 0..16 {
            let tail = &text[3 * offset..];
            let mut history = String::new();
            append_history(&mut history, tail, 2 * (40 - offset));
            let expected: String = tail.chars().flat_map(|c| [c, '\0']).collect();
            assert_eq!(history, expected);
        }

        // Exercise the baseline reader even if this CPU selects SSSE3.
        let edge = "\u{4e00}\u{9fff}\u{b000}\u{cfff}历史文字";
        let mut scalars = Vec::new();
        let used = scan::<true>(edge, 1, Block::read, |block| scalars.extend(block.scalars()));
        assert_eq!(used, 24);
        assert_eq!(scalars, edge.chars().map(u32::from).collect::<Vec<_>>());
        assert_eq!(measure_prefix(edge, 15), 0);
        assert_eq!(measure_prefix(edge, 16), 24);
        let mixed = format!("A{edge}:中文");
        assert!(simple_runs(&mixed, 22, 10));
        assert!(!simple_runs(&format!("é{edge}:中文"), 22, 10));
        let mut output = String::new();
        runs(&mixed, |run, ascii| {
            if ascii {
                output.push_str(run);
            } else {
                append_history(&mut output, run, run.len() / 3 * 2);
            }
        });
        assert_eq!(output, "A一\0鿿\0\u{b000}\0\u{cfff}\0历\0史\0文\0字\0:中\0文\0");
        for exception in ['\u{4dff}', '\u{a000}', '\u{afff}', '\u{d000}', 'A', '€', '🚀'] {
            for lane in 0..LANES {
                let mut input = edge.repeat(2);
                input.insert(INPUT + lane * 3, exception);
                assert_eq!(measure_prefix(&input, 40), 24, "lane {lane}, {exception:?}");
                assert_eq!(scan::<true>(&input, 2, Block::read, |_| {}), 24);
                let mut history = String::new();
                assert_eq!(append_prefix::<true>(&mut history, &input, 40), 24);
                assert_eq!(history, edge.chars().flat_map(|c| [c, '\0']).collect::<String>());
            }
        }
    }
}
