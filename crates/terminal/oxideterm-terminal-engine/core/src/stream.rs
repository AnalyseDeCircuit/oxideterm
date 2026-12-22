//! Streaming observers for consumers that do not own a screen.

use crate::parser::{ByteParser, EventSink};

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
}

impl<'a> Verbatim<'a> {
    /// The shell owns OSC and incomplete ESC. The caller additionally rejects
    /// graphics and synchronization introducers, including raw C1 DCS.
    pub fn scan(bytes: &'a [u8], mut reserved: impl FnMut(usize) -> bool) -> Option<Self> {
        for i in memchr::memchr2_iter(0x1b, 0x90, bytes) {
            if bytes[i] == 0x1b && matches!(bytes.get(i + 1), None | Some(b']')) {
                return None;
            }
            if reserved(i) {
                return None;
            }
        }
        Some(Self { bytes, osc: false })
    }

    /// Borrow exactly one complete OSC. Embedded ESC and partial terminators
    /// stay with the stateful parser; neither may certify the following bytes.
    pub fn scan_osc(bytes: &'a [u8]) -> Option<Self> {
        let body = bytes.strip_prefix(b"\x1b]")?;
        let end = memchr::memchr2(7, 0x1b, body)?;
        let len = match body[end] {
            7 => end + 3,
            _ if body.get(end + 1) == Some(&b'\\') => end + 4,
            _ => return None,
        };
        Some(Self { bytes: &bytes[..len], osc: true })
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

/// Tracks incomplete controls and UTF-8 across transport fragments without
/// injecting sentinel bytes into the stream or retaining any screen cells.
#[derive(Default)]
pub struct StreamBoundary(ByteParser);

impl StreamBoundary {
    pub fn advance(&mut self, bytes: &[u8]) {
        struct Ignore;
        impl EventSink for Ignore {
            const CAPTURE_OSC: bool = false;

            fn print(&mut self, _: char) {}
            fn print_text(&mut self, _: &str) {}
            fn print_indexed_lines(&mut self, _: &str, _: &[usize], _: Option<usize>) {}
        }
        self.0.advance(&mut Ignore, bytes);
    }

    pub fn is_complete(&self) -> bool {
        self.0.at_boundary()
    }
}

#[derive(Default)]
pub struct PrintableTextFilter {
    parser: ByteParser,
    output: String,
}

impl PrintableTextFilter {
    pub fn filter(&mut self, bytes: &[u8]) -> String {
        let mut performer = PrintableTextCollector {
            output: &mut self.output,
        };
        self.parser.advance(&mut performer, bytes);
        std::mem::take(&mut self.output)
    }
}

struct PrintableTextCollector<'a> {
    output: &'a mut String,
}

impl EventSink for PrintableTextCollector<'_> {
    const CAPTURE_OSC: bool = false;

    fn print(&mut self, character: char) {
        self.output.push(character);
    }

    fn print_text(&mut self, text: &str) {
        self.output.push_str(text);
    }

    fn print_indexed_lines(&mut self, text: &str, _: &[usize], _: Option<usize>) {
        // Every byte in this batch, including both CR and LF, survives filtering.
        self.output.push_str(text);
    }

    fn execute(&mut self, byte: u8) {
        if matches!(byte, b'\n' | b'\r' | b'\t') {
            self.output.push(byte as char);
        }
    }
}


#[cfg(feature = "bench")]
mod benchmark;
#[cfg(feature = "bench")]
pub use benchmark::ParserCounter;
