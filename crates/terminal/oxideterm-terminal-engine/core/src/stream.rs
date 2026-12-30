//! Streaming observers for consumers that do not own a screen.

use crate::parser::{ByteParser, EventSink};

/// Zero means a boundary. Retain the lead byte until its restricted second
/// byte is checked; other states are counts of unrestricted continuations.
#[inline]
pub fn utf8_tail_pending(bytes: &[u8], pending: u8) -> u8 {
    if bytes.last().is_some_and(u8::is_ascii) {
        return 0;
    }
    let start = bytes.len().saturating_sub(4);
    let mut left = if start == 0 { pending } else { 0 };
    for &byte in &bytes[start..] {
        left = match byte {
            0x80..=0xbf if utf8_continues(left, byte) => match left {
                0xe0 | 0xed => 1,
                0xf0 | 0xf4 => 2,
                _ => left - 1,
            },
            0xc2..=0xdf => 1,
            0xe0 | 0xed | 0xf0 | 0xf4 => byte,
            0xe1..=0xec | 0xee..=0xef => 2,
            0xf1..=0xf3 => 3,
            _ => 0,
        };
    }
    left
}

/// A C1 byte is data only when it extends a legal UTF-8 prefix (RFC 3629).
#[inline]
pub fn utf8_continues(pending: u8, byte: u8) -> bool {
    match pending {
        1..=3 => matches!(byte, 0x80..=0xbf),
        0xe0 => matches!(byte, 0xa0..=0xbf),
        0xed => matches!(byte, 0x80..=0x9f),
        0xf0 => matches!(byte, 0x90..=0xbf),
        0xf4 => matches!(byte, 0x80..=0x8f),
        _ => false,
    }
}

pub fn raw_st(bytes: &[u8], pending: u8) -> Option<usize> {
    memchr::memchr_iter(0x9c, bytes)
        .find(|&i| !utf8_continues(utf8_tail_pending(&bytes[..i], pending), 0x9c))
}

/// Only committed display input reaches this sink. Borrowed spans never
/// include OSC, APC, DCS, escape parameters or screen-generated replies.
pub trait TextObserver {
    fn enabled(&self) -> bool { true }

    fn text(&mut self, text: &str, ascii: bool);
    fn control(&mut self, byte: u8);
    /// A committed ASCII record. Observers can reject a complete line
    /// before materializing its styled fragments.
    fn styled_line(&mut self, spans: &[(&str, crate::screen::cell::Cell)]) {
        for (text, _) in spans { self.text(text, true); }
        self.control(b'\r');
        self.control(b'\n');
    }

    fn lines(&mut self, text: &str, ends: &[usize], ascii: bool) {
        let mut start = 0;
        for &end in ends {
            self.text(&text[start..end - 2], ascii);
            self.control(b'\r');
            self.control(b'\n');
            start = end;
        }
    }
}

impl TextObserver for () {
    fn enabled(&self) -> bool { false }

    #[inline]
    fn text(&mut self, _: &str, _: bool) {}
    #[inline]
    fn control(&mut self, _: u8) {}
    #[inline]
    fn lines(&mut self, _: &str, _: &[usize], _: bool) {}
}

/// Shared, strict padded standard alphabet for terminal protocols. Detect
/// AVX2 or NEON once per process, not once per Kitty continuation packet.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
pub static BASE64: std::sync::LazyLock<base64::engine::simd::Simd> =
    std::sync::LazyLock::new(|| base64::engine::simd::Simd::standard(base64::engine::general_purpose::PAD));

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub use base64::engine::general_purpose::STANDARD as BASE64;

/// The exact input inspected by ingress. A decoder or newline transform
/// cannot carry this proof to a different buffer.
#[derive(Clone, Copy)]
pub struct Verbatim<'a> {
    bytes: &'a [u8],
    osc: bool,
    pub(crate) ascii: bool,
    pub(crate) escape: bool,
}

impl<'a> Verbatim<'a> {
    /// The transport has verified the entire UTF-8 slice. Only non-private,
    /// non-trailing CSI introductions are allowed to bypass the ingress scan.
    pub fn prescanned(text: &'a str, ascii: bool, escape: bool) -> Self {
        let bytes = text.as_bytes();
        debug_assert!(!ascii || text.is_ascii());
        debug_assert!(memchr::memchr_iter(0x1b, bytes).all(|i| escape
            && bytes.get(i + 1) == Some(&b'[')
            && bytes.get(i + 2).is_some_and(|b| *b != b'?')));
        Self { bytes, osc: false, ascii, escape }
    }

    /// The shell owns OSC and incomplete ESC. The caller additionally rejects
    /// graphics and synchronization introducers, including raw C1 DCS.
    pub fn scan(bytes: &'a [u8], mut reserved: impl FnMut(usize) -> bool) -> Option<Self> {
        let mut escape = false;
        for i in memchr::memchr3_iter(0x1b, 0x90, 0x9f, bytes) {
            escape |= bytes[i] == 0x1b;
            if bytes[i] == 0x1b && matches!(bytes.get(i + 1), None | Some(b']')) {
                return None;
            }
            if reserved(i) {
                return None;
            }
        }
        Some(Self { bytes, osc: false, ascii: false, escape })
    }

    /// Borrow exactly one complete OSC. Embedded ESC and partial terminators
    /// stay with the stateful parser; neither may certify the following bytes.
    pub fn scan_osc(bytes: &'a [u8]) -> Option<Self> {
        let body = bytes.strip_prefix(b"\x1b]")?;
        let end = memchr::memchr2(7, 0x1b, body)?;
        if memchr::memchr2(0x18, 0x1a, &body[..end]).is_some() { return None; }
        if let Some(i) = raw_st(&body[..end], 0)
            && std::str::from_utf8(&body[..i]).is_ok() { return None; }
        let len = match body[end] {
            7 => end + 3,
            _ if body.get(end + 1) == Some(&b'\\') => end + 4,
            _ => return None,
        };
        Some(Self { bytes: &bytes[..len], osc: true, ascii: false, escape: true })
    }

    pub fn osc_payload(self) -> Option<&'a [u8]> {
        self.osc.then(|| {
            let suffix = if self.bytes.ends_with(b"\x07") { 1 } else { 2 };
            &self.bytes[2..self.bytes.len() - suffix]
        })
    }

    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

/// C1 controls can be decoded scalars as well as raw bytes. The display
/// keeps its existing C1 behavior; no observer may see the enclosed data.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Visibility {
    #[default]
    Text,
    Csi,
    Osc,
    String,
}

pub(crate) struct Visible<'a> {
    pub(crate) state: &'a mut Visibility,
    pub(crate) sink: &'a mut dyn TextObserver,
}

impl TextObserver for Visible<'_> {
    fn enabled(&self) -> bool { self.sink.enabled() }

    fn styled_line(&mut self, spans: &[(&str, crate::screen::cell::Cell)]) {
        match *self.state {
            Visibility::Text => self.sink.styled_line(spans),
            Visibility::Csi => {
                // A C1 introducer can straddle records. Only expose the
                // printable suffix after its final byte, as on scalar input.
                for (text, _) in spans { self.text(text, true); }
                self.control(b'\r');
                self.control(b'\n');
            }
            Visibility::Osc | Visibility::String => (),
        }
    }

    #[inline]
    fn text(&mut self, mut text: &str, ascii: bool) {
        match *self.state {
            Visibility::Text => (),
            Visibility::Csi => {
                let Some(i) = text.bytes().position(|b| (0x40..=0x7e).contains(&b)) else { return };
                *self.state = Visibility::Text;
                text = &text[i + 1..];
            },
            _ => return,
        }
        if !text.is_empty() {
            self.sink.text(text, ascii);
        }
    }

    #[inline]
    fn control(&mut self, byte: u8) {
        match (*self.state, byte) {
            (_, 0x18 | 0x1a | 0x9c) | (Visibility::Osc, 7) => *self.state = Visibility::Text,
            (Visibility::Text, 0x9b) => *self.state = Visibility::Csi,
            (Visibility::Text, 0x9d) => *self.state = Visibility::Osc,
            (Visibility::Text, 0x90 | 0x98 | 0x9e | 0x9f) => *self.state = Visibility::String,
            (Visibility::Text, _) => self.sink.control(byte),
            _ => (),
        }
    }

    #[inline]
    fn lines(&mut self, text: &str, ends: &[usize], ascii: bool) {
        match *self.state {
            Visibility::Text => self.sink.lines(text, ends, ascii),
            Visibility::Csi => {
                let mut start = 0;
                for &end in ends {
                    self.text(&text[start..end - 2], ascii);
                    self.control(b'\r');
                    self.control(b'\n');
                    start = end;
                }
            },
            _ => (),
        }
    }
}

/// For standalone wire consumers only. Live sessions attach directly to
/// ANSI dispatch and never allocate a parallel byte scanner.
#[derive(Default)]
pub struct TextStream {
    parser: ByteParser,
    visibility: Visibility,
}

impl TextStream {
    pub fn advance(&mut self, bytes: &[u8], sink: &mut dyn TextObserver) {
        self.parser.advance(&mut Visible { state: &mut self.visibility, sink }, bytes);
    }

    pub fn advance_validated(&mut self, text: &str, sink: &mut dyn TextObserver) {
        let used = self.parser.advance_utf8_until_terminated(
            &mut Visible { state: &mut self.visibility, sink }, text,
        );
        debug_assert_eq!(used, text.len());
    }
}

impl EventSink for Visible<'_> {
    const CAPTURE_OSC: bool = false;
    const DISPLAY_STRINGS: bool = true;

    fn c1_controls(&self) -> bool { true }

    fn print(&mut self, c: char) {
        self.text(c.encode_utf8(&mut [0; 4]), c.is_ascii());
    }

    fn print_text(&mut self, text: &str) {
        self.text(text, false);
    }

    fn print_ascii(&mut self, text: &str) {
        self.text(text, true);
    }

    fn print_indexed_lines(&mut self, text: &str, ends: &[usize], max: Option<usize>) {
        self.lines(text, ends, max.is_some());
    }

    fn execute(&mut self, byte: u8) {
        self.control(byte);
    }

    fn esc_dispatch(&mut self, inter: &[u8], _: bool, byte: u8) {
        if inter.is_empty() && byte == b'\\' {
            self.control(0x9c);
        }
    }
}

#[derive(Default)]
pub struct PrintableTextFilter(TextStream);

impl PrintableTextFilter {
    pub fn filter(&mut self, bytes: &[u8]) -> String {
        let mut output = String::new();
        self.0.advance(bytes, &mut output);
        output
    }
}

impl TextObserver for String {
    fn text(&mut self, text: &str, _: bool) {
        self.push_str(text);
    }

    fn lines(&mut self, text: &str, _: &[usize], _: bool) {
        self.push_str(text);
    }

    fn control(&mut self, byte: u8) {
        if matches!(byte, b'\n' | b'\r' | b'\t') {
            self.push(byte as char);
        }
    }
}

#[cfg(feature = "bench")]
mod benchmark;
#[cfg(feature = "bench")]
pub use benchmark::ParserCounter;
